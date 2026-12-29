use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use token_trace_core::AnalyticsSnapshot;
use token_trace_providers::{
    DiscoveredSource, SourceKind, file_size_and_mtime_ns, sqlite_sidecar_paths,
};

use crate::coordinator::{EngineProgress, ScanConfig, ScanCoordinator};

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(250);
const ACTIVE_WAL_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const ACTIVE_WAL_RECENT_WINDOW_SECS: u64 = 30 * 60;
const LOOP_TICK: Duration = Duration::from_millis(80);

/// Messages emitted by the background engine thread to the UI.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Progress(EngineProgress),
    Snapshot(std::sync::Arc<AnalyticsSnapshot>),
    WatchStatus {
        watching: bool,
        root_count: usize,
        message: String,
    },
    Error(String),
}

/// Commands sent from the UI to the background engine thread.
#[derive(Debug, Clone)]
pub enum EngineCommand {
    RefreshNow,
    ResetCacheAndRefresh,
    UpdateCustomPaths(Vec<PathBuf>),
    Shutdown,
}

/// Handle owning the background indexing & hybrid file-watching worker thread.
pub struct EngineHandle {
    cmd_tx: Sender<EngineCommand>,
    event_rx: Receiver<EngineEvent>,
    worker: Option<JoinHandle<()>>,
}

impl EngineHandle {
    /// Spawns the background scan & hybrid live-watch engine thread.
    ///
    /// `waker` is invoked whenever a new `EngineEvent` is pushed so `cpui::Waker` can wake the UI immediately.
    pub fn spawn<W>(config: ScanConfig, waker: W) -> Self
    where
        W: Fn() + Send + Sync + 'static,
    {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();

        let worker = thread::Builder::new()
            .name("token-trace-engine".to_string())
            .spawn(move || {
                run_engine_loop(config, cmd_rx, event_tx, waker);
            })
            .expect("failed to spawn token-trace-engine thread");

        Self {
            cmd_tx,
            event_rx,
            worker: Some(worker),
        }
    }

    pub fn receiver(&self) -> &Receiver<EngineEvent> {
        &self.event_rx
    }

    pub fn try_recv(&self) -> Result<EngineEvent, mpsc::TryRecvError> {
        self.event_rx.try_recv()
    }

    pub fn refresh_now(&self) {
        let _ = self.cmd_tx.send(EngineCommand::RefreshNow);
    }

    pub fn reset_cache_and_refresh(&self) {
        let _ = self.cmd_tx.send(EngineCommand::ResetCacheAndRefresh);
    }

    pub fn update_custom_paths(&self, paths: Vec<PathBuf>) {
        let _ = self.cmd_tx.send(EngineCommand::UpdateCustomPaths(paths));
    }

    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(EngineCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Filters noisy filesystem watcher events (`*-shm`, `*.tmp`, `transcript_full.jsonl`, `0`-byte `*-wal`).
pub fn is_relevant_watch_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();

    if lower.ends_with("-shm")
        || lower.ends_with(".tmp")
        || lower.contains(".tmp.")
        || lower == "transcript_full.jsonl"
    {
        return false;
    }

    if lower.ends_with("-wal") {
        // Ignore 0-byte WAL churn
        if let Ok(meta) = std::fs::metadata(path)
            && meta.len() == 0
        {
            return false;
        }
        return true;
    }

    lower.ends_with(".db")
        || lower.ends_with(".db-journal")
        || lower.ends_with(".pb")
        || lower.ends_with(".pbtxt")
        || lower == "transcript.jsonl"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WatchedDbState {
    db_size: u64,
    db_mtime_ns: i64,
    wal_size: u64,
    wal_mtime_ns: i64,
}

fn build_active_wal_probe_map(sources: &[DiscoveredSource]) -> HashMap<PathBuf, WatchedDbState> {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    let cutoff_ns = now_ns.saturating_sub((ACTIVE_WAL_RECENT_WINDOW_SECS as i64) * 1_000_000_000);

    let mut tracked = HashMap::new();
    for src in sources {
        if !matches!(
            src.kind,
            SourceKind::ConversationDb | SourceKind::SummariesDb
        ) {
            continue;
        }
        let recent = src.fingerprint.mtime_ns >= cutoff_ns
            || src.fingerprint.wal_mtime_ns >= cutoff_ns
            || src.fingerprint.wal_size > 0;
        if recent {
            tracked.insert(
                src.path.clone(),
                WatchedDbState {
                    db_size: src.fingerprint.size,
                    db_mtime_ns: src.fingerprint.mtime_ns,
                    wal_size: src.fingerprint.wal_size,
                    wal_mtime_ns: src.fingerprint.wal_mtime_ns,
                },
            );
        }
    }
    tracked
}

fn poll_active_wal_changes(tracked: &mut HashMap<PathBuf, WatchedDbState>) -> bool {
    let mut changed = false;
    for (db_path, state) in tracked.iter_mut() {
        let (db_size, db_mtime_ns) = file_size_and_mtime_ns(db_path).unwrap_or((0, 0));
        let (wal_path, _) = sqlite_sidecar_paths(db_path);
        let (wal_size, wal_mtime_ns) = file_size_and_mtime_ns(&wal_path).unwrap_or((0, 0));
        let next = WatchedDbState {
            db_size,
            db_mtime_ns,
            wal_size,
            wal_mtime_ns,
        };
        if next != *state {
            *state = next;
            changed = true;
        }
    }
    changed
}

fn setup_watcher(
    roots: &[PathBuf],
    notify_tx: &Sender<notify::Result<Event>>,
) -> Option<RecommendedWatcher> {
    if roots.is_empty() {
        return None;
    }
    let tx = notify_tx.clone();
    let mut watcher = notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    })
    .ok()?;

    let mut watched_any = false;
    for root in roots {
        if root.is_dir() && watcher.watch(root, RecursiveMode::Recursive).is_ok() {
            watched_any = true;
        }
    }

    watched_any.then_some(watcher)
}

fn run_engine_loop<W>(
    config: ScanConfig,
    cmd_rx: Receiver<EngineCommand>,
    event_tx: Sender<EngineEvent>,
    waker: W,
) where
    W: Fn() + Send + Sync + 'static,
{
    let mut coordinator = ScanCoordinator::new(config);
    let send_event = |ev: EngineEvent| {
        let _ = event_tx.send(ev);
        waker();
    };

    // 1. Initial incremental scan
    let snap = coordinator.run_incremental_scan(|p| {
        let _ = event_tx.send(EngineEvent::Progress(p));
        waker();
    });
    send_event(EngineEvent::Snapshot(snap));

    let (notify_tx, notify_rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watched_roots: Vec<PathBuf> = coordinator
        .last_roots()
        .iter()
        .map(|r| r.root_path.clone())
        .collect();
    let mut _watcher = setup_watcher(&watched_roots, &notify_tx);
    send_event(EngineEvent::WatchStatus {
        watching: _watcher.is_some(),
        root_count: watched_roots.len(),
        message: if _watcher.is_some() {
            format!("实时监控中 ({} 个目录)", watched_roots.len())
        } else {
            "未检测到监控目录".to_string()
        },
    });

    let mut active_wal_map = build_active_wal_probe_map(coordinator.last_sources());
    let mut last_wal_poll = Instant::now();
    let mut dirty_since: Option<Instant> = None;

    loop {
        // 1. Process UI commands
        let mut force_scan = false;
        let mut roots_changed = false;

        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                EngineCommand::Shutdown => return,
                EngineCommand::RefreshNow => {
                    force_scan = true;
                }
                EngineCommand::ResetCacheAndRefresh => {
                    if let Err(err) = coordinator.reset_cache() {
                        send_event(EngineEvent::Error(format!("清理本地缓存失败: {err}")));
                    }
                    force_scan = true;
                }
                EngineCommand::UpdateCustomPaths(paths) => {
                    coordinator.update_custom_paths(paths);
                    force_scan = true;
                    roots_changed = true;
                }
            }
        }

        // 2. Drain OS `notify` events (filtering out `-shm`, `.tmp`, `transcript_full.jsonl`, `0`-byte `-wal`)
        while let Ok(ev_res) = notify_rx.try_recv() {
            if let Ok(event) = ev_res
                && event.paths.iter().any(|p| is_relevant_watch_path(p))
            {
                dirty_since.get_or_insert_with(Instant::now);
            }
        }

        // 3. Periodic 1.5s metadata `stat()` probe on active `.db-wal` files (catches Windows open-handle WAL flushes)
        if last_wal_poll.elapsed() >= ACTIVE_WAL_POLL_INTERVAL {
            last_wal_poll = Instant::now();
            if poll_active_wal_changes(&mut active_wal_map) {
                dirty_since.get_or_insert_with(Instant::now);
            }
        }

        // 4. Execute debounced incremental refresh when dirty window elapses or forced
        let debounce_ready = dirty_since.is_some_and(|t| t.elapsed() >= DEBOUNCE_WINDOW);
        if force_scan || debounce_ready {
            dirty_since = None;
            let snap = coordinator.run_incremental_scan(|p| {
                let _ = event_tx.send(EngineEvent::Progress(p));
                waker();
            });
            send_event(EngineEvent::Snapshot(snap));
            active_wal_map = build_active_wal_probe_map(coordinator.last_sources());

            let new_roots: Vec<PathBuf> = coordinator
                .last_roots()
                .iter()
                .map(|r| r.root_path.clone())
                .collect();
            if roots_changed || new_roots != watched_roots {
                watched_roots = new_roots;
                _watcher = setup_watcher(&watched_roots, &notify_tx);
                send_event(EngineEvent::WatchStatus {
                    watching: _watcher.is_some(),
                    root_count: watched_roots.len(),
                    message: if _watcher.is_some() {
                        format!("实时监控中 ({} 个目录)", watched_roots.len())
                    } else {
                        "未检测到监控目录".to_string()
                    },
                });
            }
        }

        thread::sleep(LOOP_TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use token_trace_providers::proto_wire::encode;

    fn make_gen_blob(input_tokens: u64, req_id: &str) -> Vec<u8> {
        let mut usage = Vec::new();
        encode::push_varint_field(&mut usage, 2, input_tokens);
        encode::push_varint_field(&mut usage, 3, 200);
        encode::push_varint_field(&mut usage, 5, 1000);
        encode::push_string_field(&mut usage, 12, req_id);
        let mut chat = Vec::new();
        encode::push_bytes_field(&mut chat, 4, &usage);
        encode::push_string_field(&mut chat, 21, "Gemini Neon (XHigh)");
        let mut g = Vec::new();
        encode::push_bytes_field(&mut g, 1, &chat);
        g
    }

    #[test]
    fn filters_noisy_watch_paths() {
        assert!(!is_relevant_watch_path(Path::new("conv.db-shm")));
        assert!(!is_relevant_watch_path(Path::new("index.tmp")));
        assert!(!is_relevant_watch_path(Path::new("transcript_full.jsonl")));
        assert!(is_relevant_watch_path(Path::new("conv.db")));
        assert!(is_relevant_watch_path(Path::new("transcript.jsonl")));
        assert!(is_relevant_watch_path(Path::new(
            "agyhub_summaries_proto.pb"
        )));
    }

    #[test]
    fn hybrid_watcher_publishes_fresh_snapshot_within_2s_on_active_wal_append() {
        let dir = tempfile::tempdir().unwrap();
        let data_root = dir.path().join("antigravity");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();

        let db_path = data_root.join("conversations/live-conv.db");
        let writer = Connection::open(&db_path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
            )
            .unwrap();
        writer
            .execute(
                "INSERT INTO gen_metadata VALUES (0, ?1)",
                [&make_gen_blob(1000, "req-1")],
            )
            .unwrap();

        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_clone = Arc::clone(&wake_count);
        let cfg = ScanConfig {
            cache_dir,
            custom_paths: vec![data_root],
            include_default_roots: false,
        };
        let mut handle = EngineHandle::spawn(cfg, move || {
            wake_clone.fetch_add(1, Ordering::Relaxed);
        });

        // Wait for initial snapshot (1 request)
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_initial = false;
        while Instant::now() < deadline {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(100))
            {
                assert_eq!(snap.requests.len(), 1);
                got_initial = true;
                break;
            }
        }
        assert!(got_initial, "did not receive initial snapshot");

        // Append a new row while keeping writer open (writes directly into `.db-wal`!)
        let write_start = Instant::now();
        writer
            .execute(
                "INSERT INTO gen_metadata VALUES (1, ?1)",
                [&make_gen_blob(2500, "req-2")],
            )
            .unwrap();

        // Must publish fresh snapshot with 2 requests within 2 seconds!
        let mut got_live_update = false;
        while write_start.elapsed() < Duration::from_secs(2) {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(100))
                && snap.requests.len() == 2
            {
                got_live_update = true;
                break;
            }
        }
        assert!(
            got_live_update,
            "hybrid watcher did not publish updated snapshot within 2s (elapsed {:?})",
            write_start.elapsed()
        );
        assert!(wake_count.load(Ordering::Relaxed) >= 2);

        handle.shutdown();
        drop(writer);
    }
}
