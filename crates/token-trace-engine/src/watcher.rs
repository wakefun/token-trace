use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use token_trace_core::AnalyticsSnapshot;
use token_trace_providers::{
    DiscoveredSource, SourceKind, file_size_and_mtime_ns, sqlite_sidecar_paths,
};

use crate::coordinator::{EngineProgress, ScanConfig, ScanCoordinator};

const QUIET_DEBOUNCE_WINDOW: Duration = Duration::from_millis(250);
const MAX_DEBOUNCE_WAIT: Duration = Duration::from_millis(800);
const ACTIVE_WAL_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const ACTIVE_WAL_RECENT_WINDOW_SECS: u64 = 30 * 60;
const LOOP_TICK: Duration = Duration::from_millis(80);
/// Idle settle window before flushing deferred background live-watch disk-cache updates.
const BACKGROUND_CACHE_IDLE_FLUSH: Duration = Duration::from_secs(5);
/// Maximum dirty-cache age cap before flushing deferred background live-watch disk-cache updates.
const BACKGROUND_CACHE_MAX_DIRTY_AGE: Duration = Duration::from_secs(30);

fn should_flush_deferred_cache(
    first_dirty_at: Instant,
    last_dirty_at: Instant,
    now: Instant,
    idle_window: Duration,
    max_dirty_age: Duration,
) -> bool {
    now.saturating_duration_since(last_dirty_at) >= idle_window
        || now.saturating_duration_since(first_dirty_at) >= max_dirty_age
}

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

/// Returns `true` only for mutating OS filesystem notifications, ignoring non-mutating
/// `Access(_)` (open/read/close) and `Other` events while preserving `Create(_)`, `Modify(_)`
/// (including macOS FSEvents metadata notifications), `Remove(_)`, and `Any`.
pub fn is_mutating_watch_event_kind(kind: &EventKind) -> bool {
    !matches!(kind, EventKind::Access(_) | EventKind::Other)
}

/// Returns `true` when an OS `notify::Event` is both mutating and touches at least one watched
/// telemetry artifact path.
pub fn is_relevant_notify_event(event: &Event) -> bool {
    is_mutating_watch_event_kind(&event.kind)
        && event.paths.iter().any(|p| is_relevant_watch_path(p))
}

/// Filters noisy filesystem watcher events (`*-shm`, `*.tmp`, `transcript_full.jsonl`, `0`-byte
/// `*-wal`, and arbitrary non-summary `*.pb` files).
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
        || lower == "agyhub_summaries_proto.pb"
        || lower == "jetbox_summaries_proto.pb"
        || lower.ends_with(".pbtxt")
        || lower == "transcript.jsonl"
}

/// Trailing-edge burst-coalescing debouncer with a bounded maximum wait cap so rapid multi-file
/// writes coalesce cleanly without starving live updates under continuous streaming.
#[derive(Debug, Clone, Copy)]
struct BurstDebouncer {
    quiet_window: Duration,
    max_wait: Duration,
    first_dirty_at: Option<Instant>,
    last_dirty_at: Option<Instant>,
}

impl BurstDebouncer {
    const fn new(quiet_window: Duration, max_wait: Duration) -> Self {
        Self {
            quiet_window,
            max_wait,
            first_dirty_at: None,
            last_dirty_at: None,
        }
    }

    fn record_event(&mut self, now: Instant) {
        self.first_dirty_at.get_or_insert(now);
        self.last_dirty_at = Some(now);
    }

    fn is_pending(&self) -> bool {
        self.first_dirty_at.is_some()
    }

    fn is_ready(&self, now: Instant) -> bool {
        let (Some(first), Some(last)) = (self.first_dirty_at, self.last_dirty_at) else {
            return false;
        };
        now.saturating_duration_since(last) >= self.quiet_window
            || now.saturating_duration_since(first) >= self.max_wait
    }

    fn reset(&mut self) {
        self.first_dirty_at = None;
        self.last_dirty_at = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PendingScanMode {
    BackgroundIfChanged,
    QuietForced,
    ForegroundRebuild,
}

fn elevate_scan_mode(slot: &mut Option<PendingScanMode>, candidate: PendingScanMode) {
    *slot = Some(match *slot {
        Some(existing) => existing.max(candidate),
        None => candidate,
    });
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
    let mut debouncer = BurstDebouncer::new(QUIET_DEBOUNCE_WINDOW, MAX_DEBOUNCE_WAIT);

    loop {
        // 1. Process UI commands (higher-priority scan modes override lower ones within a tick)
        let mut pending_mode: Option<PendingScanMode> = None;
        let mut roots_changed = false;

        loop {
            match cmd_rx.try_recv() {
                Ok(EngineCommand::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = coordinator.flush_cache_if_dirty();
                    return;
                }
                Ok(EngineCommand::RefreshNow) => {
                    elevate_scan_mode(&mut pending_mode, PendingScanMode::QuietForced);
                }
                Ok(EngineCommand::ResetCacheAndRefresh) => {
                    if let Err(err) = coordinator.reset_cache() {
                        send_event(EngineEvent::Error(format!("清理本地缓存失败: {err}")));
                    }
                    elevate_scan_mode(&mut pending_mode, PendingScanMode::ForegroundRebuild);
                }
                Ok(EngineCommand::UpdateCustomPaths(paths)) => {
                    coordinator.update_custom_paths(paths);
                    elevate_scan_mode(&mut pending_mode, PendingScanMode::QuietForced);
                    roots_changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        // 2. Drain OS `notify` events (ignoring non-mutating Access/Other events and noisy paths)
        let now = Instant::now();
        while let Ok(ev_res) = notify_rx.try_recv() {
            if let Ok(event) = ev_res
                && is_relevant_notify_event(&event)
            {
                debouncer.record_event(now);
            }
        }

        // 3. Periodic 1.5s metadata `stat()` probe on active `.db-wal` files (catches Windows open-handle WAL flushes).
        // When no OS `notify` burst is actively coalescing, fire immediately so worst-case latency stays < 2s.
        if last_wal_poll.elapsed() >= ACTIVE_WAL_POLL_INTERVAL {
            last_wal_poll = Instant::now();
            if poll_active_wal_changes(&mut active_wal_map) && !debouncer.is_pending() {
                elevate_scan_mode(&mut pending_mode, PendingScanMode::BackgroundIfChanged);
            }
        }

        // 4. Promote ready trailing burst debounce to a quiet change-aware background scan
        if debouncer.is_ready(Instant::now()) {
            elevate_scan_mode(&mut pending_mode, PendingScanMode::BackgroundIfChanged);
        }

        // 5. Execute scheduled scan according to priority mode
        if let Some(mode) = pending_mode {
            debouncer.reset();
            let maybe_snap = match mode {
                PendingScanMode::BackgroundIfChanged => {
                    let max_age_reached = coordinator
                        .first_cache_dirty_at()
                        .is_some_and(|first| first.elapsed() >= BACKGROUND_CACHE_MAX_DIRTY_AGE);
                    coordinator
                        .run_incremental_scan_if_changed_with_persist(max_age_reached, |_| {})
                }
                PendingScanMode::QuietForced => Some(coordinator.run_incremental_scan(|_| {})),
                PendingScanMode::ForegroundRebuild => Some(coordinator.run_incremental_scan(|p| {
                    let _ = event_tx.send(EngineEvent::Progress(p));
                    waker();
                })),
            };

            if let Some(snap) = maybe_snap {
                send_event(EngineEvent::Snapshot(snap));
            }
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

        // 6. Flush deferred background disk-cache mutations after quiet settle (5s) or max dirty age (30s)
        if coordinator.has_dirty_cache()
            && let (Some(first_dirty), Some(last_dirty)) = (
                coordinator.first_cache_dirty_at(),
                coordinator.last_cache_dirty_at(),
            )
            && should_flush_deferred_cache(
                first_dirty,
                last_dirty,
                Instant::now(),
                BACKGROUND_CACHE_IDLE_FLUSH,
                BACKGROUND_CACHE_MAX_DIRTY_AGE,
            )
            && let Err(err) = coordinator.flush_cache_if_dirty()
        {
            send_event(EngineEvent::Error(format!(
                "写入本地增量索引缓存失败: {err}"
            )));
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
        let dir = tempfile::tempdir().unwrap();
        let zero_wal = dir.path().join("empty.db-wal");
        let nonzero_wal = dir.path().join("active.db-wal");
        std::fs::write(&zero_wal, []).unwrap();
        std::fs::write(&nonzero_wal, b"wal-bytes").unwrap();

        assert!(!is_relevant_watch_path(Path::new("conv.db-shm")));
        assert!(!is_relevant_watch_path(Path::new("index.tmp")));
        assert!(!is_relevant_watch_path(Path::new("index.tmp.123")));
        assert!(!is_relevant_watch_path(Path::new("transcript_full.jsonl")));
        assert!(!is_relevant_watch_path(&zero_wal));
        assert!(!is_relevant_watch_path(Path::new("random_cache.pb")));
        assert!(!is_relevant_watch_path(Path::new("state_snapshot.pb")));

        assert!(is_relevant_watch_path(Path::new("conv.db")));
        assert!(is_relevant_watch_path(Path::new("conv.db-journal")));
        assert!(is_relevant_watch_path(&nonzero_wal));
        assert!(is_relevant_watch_path(Path::new("transcript.jsonl")));
        assert!(is_relevant_watch_path(Path::new("annotation.pbtxt")));
        assert!(is_relevant_watch_path(Path::new(
            "agyhub_summaries_proto.pb"
        )));
        assert!(is_relevant_watch_path(Path::new(
            "jetbox_summaries_proto.pb"
        )));
        assert!(is_relevant_watch_path(Path::new(
            "AGYHUB_SUMMARIES_PROTO.PB"
        )));
    }

    #[test]
    fn filters_non_mutating_notify_event_kinds() {
        use notify::event::{
            AccessKind, AccessMode, CreateKind, DataChange, MetadataKind, ModifyKind, RemoveKind,
            RenameMode,
        };

        assert!(!is_mutating_watch_event_kind(&EventKind::Access(
            AccessKind::Any
        )));
        assert!(!is_mutating_watch_event_kind(&EventKind::Access(
            AccessKind::Read
        )));
        assert!(!is_mutating_watch_event_kind(&EventKind::Access(
            AccessKind::Open(AccessMode::Read)
        )));
        assert!(!is_mutating_watch_event_kind(&EventKind::Access(
            AccessKind::Close(AccessMode::Read)
        )));
        assert!(!is_mutating_watch_event_kind(&EventKind::Other));

        assert!(is_mutating_watch_event_kind(&EventKind::Create(
            CreateKind::File
        )));
        assert!(is_mutating_watch_event_kind(&EventKind::Modify(
            ModifyKind::Data(DataChange::Content)
        )));
        assert!(is_mutating_watch_event_kind(&EventKind::Modify(
            ModifyKind::Metadata(MetadataKind::WriteTime)
        )));
        assert!(is_mutating_watch_event_kind(&EventKind::Modify(
            ModifyKind::Name(RenameMode::Any)
        )));
        assert!(is_mutating_watch_event_kind(&EventKind::Remove(
            RemoveKind::File
        )));
        assert!(is_mutating_watch_event_kind(&EventKind::Any));

        let access_db =
            Event::new(EventKind::Access(AccessKind::Read)).add_path(PathBuf::from("conv.db"));
        assert!(!is_relevant_notify_event(&access_db));

        let other_db = Event::new(EventKind::Other).add_path(PathBuf::from("conv.db"));
        assert!(!is_relevant_notify_event(&other_db));

        let modify_non_summary_pb =
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                .add_path(PathBuf::from("unrelated.pb"));
        assert!(!is_relevant_notify_event(&modify_non_summary_pb));

        let modify_metadata_summary = Event::new(EventKind::Modify(ModifyKind::Metadata(
            MetadataKind::WriteTime,
        )))
        .add_path(PathBuf::from("agyhub_summaries_proto.pb"));
        assert!(is_relevant_notify_event(&modify_metadata_summary));
    }

    #[test]
    fn burst_debouncer_coalesces_trailing_burst_and_enforces_max_wait_cap() {
        let mut debouncer = BurstDebouncer::new(QUIET_DEBOUNCE_WINDOW, MAX_DEBOUNCE_WAIT);
        let t0 = Instant::now();
        assert!(!debouncer.is_pending());
        assert!(!debouncer.is_ready(t0));

        // 1. Multi-event burst coalesces until 250ms of quiet after the last event
        debouncer.record_event(t0);
        assert!(debouncer.is_pending());
        assert!(!debouncer.is_ready(t0 + Duration::from_millis(249)));

        debouncer.record_event(t0 + Duration::from_millis(150));
        // Unlike leading-edge 250ms throttle, must NOT fire at t0 + 250ms!
        assert!(!debouncer.is_ready(t0 + Duration::from_millis(250)));

        debouncer.record_event(t0 + Duration::from_millis(300));
        assert!(!debouncer.is_ready(t0 + Duration::from_millis(549)));
        assert!(debouncer.is_ready(t0 + Duration::from_millis(550)));

        debouncer.reset();
        assert!(!debouncer.is_pending());
        assert!(!debouncer.is_ready(t0 + Duration::from_millis(600)));

        // 2. Continuous stream every 100ms is capped at MAX_DEBOUNCE_WAIT (800ms)
        let stream_start = t0 + Duration::from_secs(2);
        for step in 0..=7u64 {
            let tick = stream_start + Duration::from_millis(step * 100);
            debouncer.record_event(tick);
            assert!(
                !debouncer.is_ready(tick + Duration::from_millis(50)),
                "must stay coalescing prior to 800ms max wait cap (step={step})"
            );
        }
        assert!(
            debouncer.is_ready(stream_start + MAX_DEBOUNCE_WAIT),
            "continuous stream must trigger scan at 800ms max wait cap"
        );
    }

    #[test]
    fn engine_loop_suppresses_background_and_manual_progress_but_keeps_startup_and_reset_progress()
    {
        use crate::coordinator::IndexPhase;

        let dir = tempfile::tempdir().unwrap();
        let data_root = dir.path().join("antigravity");
        let extra_root = dir.path().join("antigravity_extra");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();
        std::fs::create_dir_all(&extra_root).unwrap();

        let db_path = data_root.join("conversations/live-quiet.db");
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

        let cfg = ScanConfig {
            cache_dir,
            custom_paths: vec![data_root.clone()],
            include_default_roots: false,
        };
        let mut handle = EngineHandle::spawn(cfg, || {});

        // 1. Initial startup must emit foreground Progress phases AND initial Snapshot + WatchStatus
        let mut startup_progress = Vec::new();
        let mut got_initial_snap = false;
        let mut got_watch_status = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !(got_initial_snap && got_watch_status) {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(100)) {
                match ev {
                    EngineEvent::Progress(p) => startup_progress.push(p.phase),
                    EngineEvent::Snapshot(snap) => {
                        assert_eq!(snap.requests.len(), 1);
                        got_initial_snap = true;
                    }
                    EngineEvent::WatchStatus { .. } => got_watch_status = true,
                    EngineEvent::Error(e) => panic!("unexpected startup error: {e}"),
                }
            }
        }
        assert!(got_initial_snap, "missing initial snapshot");
        assert!(got_watch_status, "missing initial watch status");
        assert!(
            startup_progress.contains(&IndexPhase::Discovering)
                && startup_progress.contains(&IndexPhase::Ready),
            "startup must emit full foreground progress phases, got {startup_progress:?}"
        );

        // 2. Writing an arbitrary non-summary `.pb` file must NOT trigger snapshots or progress wakes
        std::fs::write(data_root.join("unrelated_state.pb"), b"noisy-pb-bytes").unwrap();
        let quiet_until = Instant::now() + Duration::from_millis(550);
        while Instant::now() < quiet_until {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(50)) {
                panic!("non-summary .pb write should not emit engine event: {ev:?}");
            }
        }

        // 3. Routine RefreshNow emits Snapshot with ZERO Progress events
        handle.refresh_now();
        let mut refresh_progress = Vec::new();
        let mut got_refresh_snap = false;
        let refresh_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < refresh_deadline {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(100)) {
                match ev {
                    EngineEvent::Progress(p) => refresh_progress.push(p),
                    EngineEvent::Snapshot(snap) => {
                        assert_eq!(snap.requests.len(), 1);
                        got_refresh_snap = true;
                        break;
                    }
                    EngineEvent::WatchStatus { .. } => {}
                    EngineEvent::Error(e) => panic!("unexpected refresh error: {e}"),
                }
            }
        }
        assert!(got_refresh_snap, "RefreshNow must emit snapshot");
        assert!(
            refresh_progress.is_empty(),
            "RefreshNow must suppress Progress events, got {refresh_progress:?}"
        );

        // 4. UpdateCustomPaths emits Snapshot + WatchStatus with ZERO Progress events
        handle.update_custom_paths(vec![data_root.clone(), extra_root.clone()]);
        let mut update_paths_progress = Vec::new();
        let mut got_paths_snap = false;
        let mut got_paths_watch = false;
        let paths_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < paths_deadline && !(got_paths_snap && got_paths_watch) {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(100)) {
                match ev {
                    EngineEvent::Progress(p) => update_paths_progress.push(p),
                    EngineEvent::Snapshot(snap) => {
                        assert_eq!(snap.requests.len(), 1);
                        got_paths_snap = true;
                    }
                    EngineEvent::WatchStatus { root_count, .. } => {
                        assert_eq!(root_count, 2);
                        got_paths_watch = true;
                    }
                    EngineEvent::Error(e) => panic!("unexpected update_custom_paths error: {e}"),
                }
            }
        }
        assert!(got_paths_snap && got_paths_watch);
        assert!(
            update_paths_progress.is_empty(),
            "UpdateCustomPaths must suppress Progress events, got {update_paths_progress:?}"
        );

        // 5. Background live-watch WAL append publishes fresh Snapshot (< 2s) with ZERO Progress events
        let live_start = Instant::now();
        writer
            .execute(
                "INSERT INTO gen_metadata VALUES (1, ?1)",
                [&make_gen_blob(2200, "req-2")],
            )
            .unwrap();
        let mut live_progress = Vec::new();
        let mut got_live_snap = false;
        while live_start.elapsed() < Duration::from_secs(2) {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(100)) {
                match ev {
                    EngineEvent::Progress(p) => live_progress.push(p),
                    EngineEvent::Snapshot(snap) if snap.requests.len() == 2 => {
                        got_live_snap = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        assert!(
            got_live_snap,
            "background live-watch update did not arrive within 2s"
        );
        assert!(
            live_progress.is_empty(),
            "background live-watch must suppress Progress events, got {live_progress:?}"
        );

        // 6. Explicit ResetCacheAndRefresh emits full foreground Progress phases AND rebuilt Snapshot
        handle.reset_cache_and_refresh();
        let mut reset_progress = Vec::new();
        let mut got_reset_snap = false;
        let reset_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < reset_deadline {
            if let Ok(ev) = handle.receiver().recv_timeout(Duration::from_millis(100)) {
                match ev {
                    EngineEvent::Progress(p) => reset_progress.push(p.phase),
                    EngineEvent::Snapshot(snap) => {
                        assert_eq!(snap.requests.len(), 2);
                        assert_eq!(snap.scan_stats.cached_sources, 0);
                        got_reset_snap = true;
                        break;
                    }
                    EngineEvent::WatchStatus { .. } => {}
                    EngineEvent::Error(e) => panic!("unexpected reset error: {e}"),
                }
            }
        }
        assert!(got_reset_snap, "ResetCacheAndRefresh must publish snapshot");
        assert!(
            reset_progress.contains(&IndexPhase::Discovering)
                && reset_progress.contains(&IndexPhase::Ready),
            "ResetCacheAndRefresh must emit foreground progress phases, got {reset_progress:?}"
        );

        handle.shutdown();
        drop(writer);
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

    #[test]
    fn deferred_cache_flush_policy_enforces_idle_window_and_max_dirty_age_cap() {
        let t0 = Instant::now();
        // Idle settle window: flushes once 5s pass after last mutation
        assert!(!should_flush_deferred_cache(
            t0,
            t0,
            t0 + Duration::from_millis(4_999),
            BACKGROUND_CACHE_IDLE_FLUSH,
            BACKGROUND_CACHE_MAX_DIRTY_AGE
        ));
        assert!(should_flush_deferred_cache(
            t0,
            t0,
            t0 + Duration::from_secs(5),
            BACKGROUND_CACHE_IDLE_FLUSH,
            BACKGROUND_CACHE_MAX_DIRTY_AGE
        ));

        // Continuous mutations every 2s never satisfy idle window, but hit 30s max dirty age cap
        assert!(!should_flush_deferred_cache(
            t0,
            t0 + Duration::from_secs(28),
            t0 + Duration::from_millis(29_999),
            BACKGROUND_CACHE_IDLE_FLUSH,
            BACKGROUND_CACHE_MAX_DIRTY_AGE
        ));
        assert!(should_flush_deferred_cache(
            t0,
            t0 + Duration::from_secs(28),
            t0 + Duration::from_secs(30),
            BACKGROUND_CACHE_IDLE_FLUSH,
            BACKGROUND_CACHE_MAX_DIRTY_AGE
        ));
    }

    #[test]
    fn background_live_watch_throttles_disk_writes_and_flushes_on_refresh_and_shutdown() {
        use crate::cache::DiskIndexCache;

        let dir = tempfile::tempdir().unwrap();
        let data_root = dir.path().join("antigravity");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();

        let db_path = data_root.join("conversations/throttle-conv.db");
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

        let cache_file = DiskIndexCache::index_file_path(&cache_dir);
        let cfg = ScanConfig {
            cache_dir: cache_dir.clone(),
            custom_paths: vec![data_root],
            include_default_roots: false,
        };
        let mut handle = EngineHandle::spawn(cfg, || {});

        // 1. Initial startup persists index-v1.bin immediately
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_initial = false;
        while Instant::now() < deadline {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(100))
                && snap.requests.len() == 1
            {
                got_initial = true;
                break;
            }
        }
        assert!(got_initial, "missing initial snapshot");
        assert!(
            cache_file.is_file(),
            "startup must persist index-v1.bin immediately"
        );

        // Remove disk cache file as a sentinel to detect whether background ticks rewrite disk
        std::fs::remove_file(&cache_file).unwrap();

        // 2. Background WAL append publishes fresh Snapshot (< 2s) WITHOUT rewriting disk cache immediately
        let t_write = Instant::now();
        writer
            .execute(
                "INSERT INTO gen_metadata VALUES (1, ?1)",
                [&make_gen_blob(2000, "req-2")],
            )
            .unwrap();
        let mut got_live_2 = false;
        while t_write.elapsed() < Duration::from_secs(2) {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(50))
                && snap.requests.len() == 2
            {
                got_live_2 = true;
                break;
            }
        }
        assert!(
            got_live_2,
            "background WAL append must deliver fresh snapshot within 2s"
        );
        assert!(
            !cache_file.exists(),
            "post-startup background live-watch tick must throttle disk rewrite instead of writing immediately"
        );

        // 3. Explicit RefreshNow flushes deferred dirty cache synchronously even with zero new changes
        handle.refresh_now();
        let refresh_deadline = Instant::now() + Duration::from_secs(3);
        let mut got_refresh = false;
        while Instant::now() < refresh_deadline {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(50))
                && snap.requests.len() == 2
            {
                got_refresh = true;
                break;
            }
        }
        assert!(got_refresh, "RefreshNow must emit snapshot");
        assert!(
            cache_file.is_file(),
            "RefreshNow must synchronously flush deferred dirty cache to disk"
        );
        let loaded_after_refresh = DiskIndexCache::load(&cache_file);
        assert_eq!(
            loaded_after_refresh
                .entries
                .values()
                .map(|e| e.output.requests.len())
                .sum::<usize>(),
            2
        );

        // 4. Another background WAL append defers disk write, and clean Shutdown flushes synchronously!
        std::fs::remove_file(&cache_file).unwrap();
        let t_write_3 = Instant::now();
        writer
            .execute(
                "INSERT INTO gen_metadata VALUES (2, ?1)",
                [&make_gen_blob(3000, "req-3")],
            )
            .unwrap();
        let mut got_live_3 = false;
        while t_write_3.elapsed() < Duration::from_secs(2) {
            if let Ok(EngineEvent::Snapshot(snap)) =
                handle.receiver().recv_timeout(Duration::from_millis(50))
                && snap.requests.len() == 3
            {
                got_live_3 = true;
                break;
            }
        }
        assert!(got_live_3, "second background WAL append must arrive < 2s");
        assert!(
            !cache_file.exists(),
            "second background live-watch tick should still defer disk write"
        );

        handle.shutdown();
        assert!(
            cache_file.is_file(),
            "clean engine shutdown must synchronously flush deferred dirty cache"
        );
        let loaded_after_shutdown = DiskIndexCache::load(&cache_file);
        assert_eq!(
            loaded_after_shutdown
                .entries
                .values()
                .map(|e| e.output.requests.len())
                .sum::<usize>(),
            3
        );
        drop(writer);
    }
}
