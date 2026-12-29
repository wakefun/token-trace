use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags};

use crate::safe_fs::{
    canonical_path_clean, copy_file_chunked_shared, file_size_and_mtime_ns,
    path_to_sqlite_file_uri, read_prefix_bytes,
};

/// WAL files at or below 32 bytes contain only an empty header (zero uncommitted frames).
pub const WAL_COLD_THRESHOLD_BYTES: u64 = 32;
/// Maximum size per staged active-WAL SQLite database (64 MiB).
pub const MAX_STAGED_DB_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum total concurrent staging bytes per scan (128 MiB).
pub const MAX_SCAN_STAGING_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum SQLite BLOB column size fetched into memory (16 MiB).
pub const MAX_SQL_BLOB_BYTES: i64 = 16 * 1024 * 1024;

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Shared staging byte budget enforced across parallel scan workers.
#[derive(Debug)]
pub struct StagingBudget {
    used: AtomicU64,
    cap: u64,
}

impl StagingBudget {
    pub fn new(cap_bytes: u64) -> Self {
        Self {
            used: AtomicU64::new(0),
            cap: cap_bytes,
        }
    }

    pub fn default_scan_budget() -> Self {
        Self::new(MAX_SCAN_STAGING_BUDGET_BYTES)
    }

    pub fn try_reserve(&self, bytes: u64) -> Option<StagingBudgetGuard<'_>> {
        let mut current = self.used.load(Ordering::Relaxed);
        loop {
            let next = current.saturating_add(bytes);
            if next > self.cap {
                return None;
            }
            match self.used.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    return Some(StagingBudgetGuard {
                        budget: self,
                        bytes,
                    });
                }
                Err(actual) => current = actual,
            }
        }
    }

    pub fn used_bytes(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}

/// RAII guard returning reserved staging bytes when the staged copy is dropped.
pub struct StagingBudgetGuard<'a> {
    budget: &'a StagingBudget,
    bytes: u64,
}

impl Drop for StagingBudgetGuard<'_> {
    fn drop(&mut self) {
        self.budget.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

/// RAII temporary staging directory under `%TEMP%\token-trace-ro\<pid>-<seq>\`.
/// Automatically deletes itself and all staged DB/WAL/SHM files when dropped.
pub struct StagedSqliteDir {
    dir: PathBuf,
}

impl StagedSqliteDir {
    pub fn create() -> std::io::Result<Self> {
        let base = staging_root_dir();
        std::fs::create_dir_all(&base)?;
        let pid = std::process::id();
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{pid}-{seq}"));
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for StagedSqliteDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Root staging folder `%TEMP%\token-trace-ro`.
pub fn staging_root_dir() -> PathBuf {
    std::env::temp_dir().join("token-trace-ro")
}

/// Removes orphaned staging directories from previous runs (never touching directories from this PID).
pub fn sweep_stale_staging_dirs() {
    let root = staging_root_dir();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    let my_pid_prefix = format!("{}-", std::process::id());
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(600))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&my_pid_prefix) {
            continue;
        }
        // Only sweep directories older than 10 minutes or clearly belonging to a prior PID
        let old_enough = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .is_some_and(|mtime| mtime < cutoff);
        if old_enough {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Lightweight fingerprint of a SQLite database and its WAL/header state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SqliteStateProbe {
    pub db_size: u64,
    pub db_mtime_ns: i64,
    pub wal_size: u64,
    pub wal_mtime_ns: i64,
    pub journal_exists: bool,
    pub change_counter: u32,
    pub version_valid_for: u32,
    pub has_sqlite_magic: bool,
}

impl SqliteStateProbe {
    pub fn is_cold(&self) -> bool {
        !self.journal_exists && self.wal_size <= WAL_COLD_THRESHOLD_BYTES
    }

    pub fn metadata_matches(&self, other: &Self) -> bool {
        self.db_size == other.db_size
            && self.db_mtime_ns == other.db_mtime_ns
            && self.wal_size == other.wal_size
            && self.wal_mtime_ns == other.wal_mtime_ns
            && self.journal_exists == other.journal_exists
    }
}

/// Computes companion `-wal` and `-journal` paths for a SQLite database path.
pub fn sqlite_sidecar_paths(db_path: &Path) -> (PathBuf, PathBuf) {
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    let mut journal = db_path.as_os_str().to_os_string();
    journal.push("-journal");
    (PathBuf::from(wal), PathBuf::from(journal))
}

/// Probes a SQLite database's size, mtime, WAL/journal presence, and 100-byte header counters
/// using shared read handles without creating any sidecar files.
pub fn probe_sqlite_state(db_path: &Path) -> std::io::Result<SqliteStateProbe> {
    let (db_size, db_mtime_ns) = file_size_and_mtime_ns(db_path).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("sqlite database not found: {}", db_path.display()),
        )
    })?;
    let (wal_path, journal_path) = sqlite_sidecar_paths(db_path);
    let (wal_size, wal_mtime_ns) = file_size_and_mtime_ns(&wal_path).unwrap_or((0, 0));
    let journal_exists = journal_path.exists();

    let (change_counter, version_valid_for, has_sqlite_magic) =
        match read_prefix_bytes(db_path, 100) {
            Ok(hdr) if hdr.len() >= 96 => {
                let magic = &hdr[0..16] == b"SQLite format 3\0";
                let cc = u32::from_be_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]);
                let vvf = u32::from_be_bytes([hdr[92], hdr[93], hdr[94], hdr[95]]);
                (cc, vvf, magic)
            }
            _ => (0, 0, false),
        };

    Ok(SqliteStateProbe {
        db_size,
        db_mtime_ns,
        wal_size,
        wal_mtime_ns,
        journal_exists,
        change_counter,
        version_valid_for,
        has_sqlite_magic,
    })
}

#[derive(Debug)]
pub enum SafeSqliteError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    OversizedDatabase { bytes: u64, cap: u64 },
    StagingBudgetExceeded { requested: u64, cap: u64 },
    UnstableDuringStaging,
}

impl fmt::Display for SafeSqliteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SafeSqliteError::Io(e) => write!(f, "I/O error: {e}"),
            SafeSqliteError::Sqlite(e) => write!(f, "SQLite error: {e}"),
            SafeSqliteError::OversizedDatabase { bytes, cap } => {
                write!(
                    f,
                    "active-WAL database exceeds staging cap ({bytes} > {cap} bytes)"
                )
            }
            SafeSqliteError::StagingBudgetExceeded { requested, cap } => {
                write!(
                    f,
                    "per-scan staging budget exceeded (requested {requested}, cap {cap} bytes)"
                )
            }
            SafeSqliteError::UnstableDuringStaging => {
                write!(
                    f,
                    "database mutated continuously during staged copy retries"
                )
            }
        }
    }
}

impl std::error::Error for SafeSqliteError {}

impl From<std::io::Error> for SafeSqliteError {
    fn from(value: std::io::Error) -> Self {
        SafeSqliteError::Io(value)
    }
}

impl From<rusqlite::Error> for SafeSqliteError {
    fn from(value: rusqlite::Error) -> Self {
        SafeSqliteError::Sqlite(value)
    }
}

/// Output returned from a safe zero-intrusion SQLite query.
#[derive(Debug)]
pub struct SafeSqliteOutput<T> {
    pub value: T,
    pub was_staged: bool,
}

/// Opens a SQLite database with strict zero-intrusion guarantees and executes `query_fn`:
///
/// 1. **Cold path** (`-wal` absent or `<= 32` bytes and no `-journal`):
///    Opens via `file:<uri>?mode=ro&immutable=1` (`query_only = ON`, `temp_store = MEMORY`),
///    never creating `-wal`/`-shm`/`-journal` sidecars in the watched directory.
///    Verifies `(size, mtime, wal_size)` stability before and after querying; if mutated mid-read,
///    discards the result and transparently retries via the Active-WAL Staged path.
/// 2. **Active-WAL Staged path** (`-wal > 32` bytes or `-journal` present):
///    Copies `.db` + `.db-wal` (and `.db-journal` if present) in `64 KiB` shared-handle chunks into
///    an isolated RAII `%TEMP%\token-trace-ro\<pid>-<seq>\` directory (capped at `64 MiB` per DB and
///    `128 MiB` per scan), verifies stability before/after copy (up to 2 retries), opens with
///    `query_only = ON; temp_store = MEMORY;`, and removes the temp folder immediately on `Drop`.
pub fn open_and_query<T, F>(
    db_path: &Path,
    budget: Option<&StagingBudget>,
    query_fn: F,
) -> Result<SafeSqliteOutput<T>, SafeSqliteError>
where
    F: Fn(&Connection) -> Result<T, rusqlite::Error>,
{
    let clean_path = canonical_path_clean(db_path);
    let pre = probe_sqlite_state(&clean_path)?;

    if pre.is_cold() {
        match run_cold_immutable(&clean_path, &pre, &query_fn) {
            Ok(ColdAttempt::Clean(value)) => {
                return Ok(SafeSqliteOutput {
                    value,
                    was_staged: false,
                });
            }
            Ok(ColdAttempt::MutatedMidRead) => {
                // Fall through to staged path to safely read active WAL state
            }
            Err(e) => {
                // If DB became active or corrupt due to concurrent write, check if WAL appeared
                if let Ok(post) = probe_sqlite_state(&clean_path)
                    && !post.is_cold()
                {
                    // Retry via staged path
                } else {
                    return Err(e);
                }
            }
        }
    }

    let value = run_active_wal_staged(&clean_path, budget, &query_fn)?;
    Ok(SafeSqliteOutput {
        value,
        was_staged: true,
    })
}

enum ColdAttempt<T> {
    Clean(T),
    MutatedMidRead,
}

fn run_cold_immutable<T, F>(
    clean_path: &Path,
    pre: &SqliteStateProbe,
    query_fn: &F,
) -> Result<ColdAttempt<T>, SafeSqliteError>
where
    F: Fn(&Connection) -> Result<T, rusqlite::Error>,
{
    let uri = path_to_sqlite_file_uri(clean_path, true);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(&uri, flags)?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA temp_store = MEMORY;")?;
    let query_res = query_fn(&conn);
    drop(conn);

    let post = probe_sqlite_state(clean_path)?;
    if !pre.metadata_matches(&post) || !post.is_cold() {
        return Ok(ColdAttempt::MutatedMidRead);
    }

    let value = query_res?;
    Ok(ColdAttempt::Clean(value))
}

fn run_active_wal_staged<T, F>(
    clean_path: &Path,
    budget: Option<&StagingBudget>,
    query_fn: &F,
) -> Result<T, SafeSqliteError>
where
    F: Fn(&Connection) -> Result<T, rusqlite::Error>,
{
    let (wal_path, journal_path) = sqlite_sidecar_paths(clean_path);
    let pre = probe_sqlite_state(clean_path)?;
    let journal_size = file_size_and_mtime_ns(&journal_path)
        .map(|(s, _)| s)
        .unwrap_or(0);
    let total_bytes = pre
        .db_size
        .saturating_add(pre.wal_size)
        .saturating_add(journal_size);

    if total_bytes > MAX_STAGED_DB_BYTES {
        return Err(SafeSqliteError::OversizedDatabase {
            bytes: total_bytes,
            cap: MAX_STAGED_DB_BYTES,
        });
    }

    let _budget_guard = if let Some(b) = budget {
        match b.try_reserve(total_bytes) {
            Some(g) => Some(g),
            None => {
                return Err(SafeSqliteError::StagingBudgetExceeded {
                    requested: total_bytes,
                    cap: b.cap,
                });
            }
        }
    } else {
        None
    };

    let staged_dir = StagedSqliteDir::create()?;
    let staged_db = staged_dir.path().join("staged.db");
    let staged_wal = staged_dir.path().join("staged.db-wal");
    let staged_journal = staged_dir.path().join("staged.db-journal");

    let mut stabilized = false;
    for attempt in 0..3 {
        let before = probe_sqlite_state(clean_path)?;
        let _ = std::fs::remove_file(&staged_db);
        let _ = std::fs::remove_file(&staged_wal);
        let _ = std::fs::remove_file(&staged_journal);

        copy_file_chunked_shared(clean_path, &staged_db, MAX_STAGED_DB_BYTES)?;
        if before.wal_size > 0 && wal_path.exists() {
            copy_file_chunked_shared(&wal_path, &staged_wal, MAX_STAGED_DB_BYTES)?;
        }
        if before.journal_exists && journal_path.exists() {
            copy_file_chunked_shared(&journal_path, &staged_journal, MAX_STAGED_DB_BYTES)?;
        }

        let after = probe_sqlite_state(clean_path)?;
        if before.metadata_matches(&after) {
            stabilized = true;
            break;
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    if !stabilized {
        return Err(SafeSqliteError::UnstableDuringStaging);
    }

    // Open staged copy strictly inside %TEMP%\token-trace-ro\ so SQLite can merge WAL frames
    // via a temp -shm without touching a single byte of the watched source directory.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(&staged_db, flags)?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA temp_store = MEMORY;")?;
    let result = query_fn(&conn)?;
    drop(conn);
    // `staged_dir` drops here and removes the entire temp staging directory
    Ok(result)
}

/// Dynamic SQLite schema check: returns true if a table with `name` exists.
pub fn table_exists(conn: &Connection, table_name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
        [table_name],
        |_| Ok(()),
    )
    .is_ok()
}

/// Dynamic SQLite schema check: returns the lowercase column names of `table_name`.
pub fn table_columns(conn: &Connection, table_name: &str) -> HashSet<String> {
    let mut cols = HashSet::new();
    let escaped = table_name.replace('"', "\"\"");
    let sql = format!("PRAGMA table_info(\"{escaped}\")");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return cols;
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return cols;
    };
    for name in rows.flatten() {
        cols.insert(name.to_ascii_lowercase());
    }
    cols
}

/// Returns a SQL projection expression guarding BLOB reads to `<= MAX_SQL_BLOB_BYTES` (`16 MiB`).
pub fn bounded_blob_sql(col: &str) -> String {
    format!("CASE WHEN length({col}) <= {MAX_SQL_BLOB_BYTES} THEN {col} ELSE NULL END")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_wal_mode_database_creates_zero_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cold.db");

        // Create a WAL-mode database, checkpoint/truncate, and close cleanly so no -wal/-shm remains
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE items (id INTEGER PRIMARY KEY, payload BLOB);
                 INSERT INTO items VALUES (1, X'010203');",
            )
            .unwrap();
        }
        // Remove sidecars if any remained after close
        let (wal, journal) = sqlite_sidecar_paths(&db_path);
        let shm = PathBuf::from(format!("{}-shm", db_path.display()));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&shm);
        let _ = std::fs::remove_file(&journal);

        let before_files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(before_files.len(), 1);

        let res = open_and_query(&db_path, None, |conn| {
            assert!(table_exists(conn, "items"));
            assert!(!table_exists(conn, "missing_table"));
            let cols = table_columns(conn, "items");
            assert!(cols.contains("payload"));
            let sql = format!(
                "SELECT {} FROM items WHERE id = 1",
                bounded_blob_sql("payload")
            );
            conn.query_row(&sql, [], |r| r.get::<_, Option<Vec<u8>>>(0))
        })
        .unwrap();

        assert!(!res.was_staged);
        assert_eq!(res.value, Some(vec![1, 2, 3]));

        // Strictly zero sidecar files created in source directory!
        let after_files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(after_files, before_files);
    }

    #[test]
    fn active_wal_database_stages_reads_uncommitted_frames_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("active.db");

        // Keep an open writer connection with WAL frames (> 32 bytes) not yet checkpointed
        let writer = Connection::open(&db_path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE events (id INTEGER PRIMARY KEY, note TEXT);
                 INSERT INTO events VALUES (1, 'initial');
                 INSERT INTO events VALUES (2, 'uncommitted_in_wal');",
            )
            .unwrap();

        let (wal_path, _) = sqlite_sidecar_paths(&db_path);
        assert!(std::fs::metadata(&wal_path).unwrap().len() > WAL_COLD_THRESHOLD_BYTES);

        let budget = StagingBudget::default_scan_budget();
        let res = open_and_query(&db_path, Some(&budget), |conn| {
            conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
        })
        .unwrap();

        assert!(res.was_staged);
        assert_eq!(res.value, 2);
        // Budget released on drop!
        assert_eq!(budget.used_bytes(), 0);

        // No staged dirs left behind for current PID
        let my_prefix = format!("{}-", std::process::id());
        if let Ok(entries) = std::fs::read_dir(staging_root_dir()) {
            for e in entries.flatten() {
                assert!(
                    !e.file_name().to_string_lossy().starts_with(&my_prefix),
                    "staged temp dir was not cleaned up on drop"
                );
            }
        }
        drop(writer);
    }
}
