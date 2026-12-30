# Design

## Context

See `proposal.md` for user-facing motivation and `specs/` for behavioral requirements. Three technical constraints in the current workspace (`v0.3.0`, Rust `edition = "2024"`, `cpui = "0.4.3"`, `notify = "8"`) shape this implementation:

1. **Four compounding causes of live-watch status pill flicker and layout jitter**:
   - **Unfiltered `notify` events and over-broad `.pb` matching**: `run_engine_loop` in `crates/token-trace-engine/src/watcher.rs` currently checks `is_relevant_watch_path` without inspecting `notify::EventKind` (allowing non-mutating `EventKind::Access(_)` and `EventKind::Other` events to trigger scans) and matches `lower.ends_with(".pb")` even though `discover_antigravity_sources` in `crates/token-trace-providers/src/antigravity/discovery.rs` only ever indexes `agyhub_summaries_proto.pb` and `jetbox_summaries_proto.pb`.
   - **Leading-edge `250ms` throttle instead of trailing burst coalescing**: `dirty_since.get_or_insert_with(Instant::now)` fires `250ms` after the *first* event in a multi-file streaming burst rather than waiting for burst activity to settle, splitting one logical turn update into repeated overlapping scans.
   - **Unconditional no-op snapshot reconstruction**: `ScanCoordinator::run_incremental_scan` (`crates/token-trace-engine/src/coordinator.rs`) re-runs provider deduplication and `build_snapshot` even when discovered roots are unchanged, `dirty_sources.is_empty()`, and zero removed entries were pruned.
   - **Unconditional background `EngineEvent::Progress` UI wakes**: Every background scan emits `Discovering` -> `HydratingCache` -> `Parsing` -> `Finalizing` -> `Ready` and invokes `waker()` on each phase. `TokenTraceApp::update` (`crates/token-trace/src/app.rs`) writes every `EngineEvent::Progress` into `self.indexing_progress`, causing `is_refreshing()` (`crates/token-trace/src/state.rs`) and `render_title_bar` (`crates/token-trace/src/topbar.rs`) to flip the status pill between green `实时监听中` (`palette.success`) and variable-width amber `索引中...` / `索引中 X/Y` (`palette.warning`), shifting adjacent titlebar controls across `ui.spacer()`.
2. **Strict `< 2s` live-update SLA including Windows open-handle WAL polling**: `hybrid_watcher_publishes_fresh_snapshot_within_2s_on_active_wal_append` requires active `.db-wal` appends—including Windows open-handle writes detected by the `1.5s` `ACTIVE_WAL_POLL_INTERVAL` `stat()` probe when directory metadata notifications are deferred—to publish a fresh `Arc<AnalyticsSnapshot>` within `2.0s`.
3. **Strict workspace & 7-package npm SemVer parity**: `scripts/verify-npm-packages.mjs` and `.github/workflows/release.yml` require `[workspace.package].version` in `Cargo.toml`, all seven `npm/*/package.json` manifests, `@token-trace/app`'s six exact `optionalDependencies`, and the `v*` release tag to match (`0.3.1` / `v0.3.1`).

## Goals / Non-Goals

**Goals:**
- Preserve `ScanCoordinator::run_incremental_scan` API compatibility while introducing a change-aware `run_incremental_scan_if_changed` path that short-circuits no-op background scans in `O(sources)` fingerprint-check time without rebuilding snapshots or waking the UI.
- Filter non-mutating `notify::EventKind` variants and arbitrary non-summary `*.pb` paths, and coalesce streaming write bursts with a trailing `250ms` settle window capped at `800ms` max wait so live updates always publish in `< 2s`.
- Enforce quiet background snapshot publishing in `token-trace-engine` and defense-in-depth foreground-progress gating in `TokenTraceApp` so the green `实时监听中` / `监听中` pill never flashes amber or shifts horizontally after the initial snapshot arrives, except during explicit `ResetCacheAndRefresh`.
- Synchronize Rust workspace manifests, `Cargo.lock`, all seven `@token-trace/*` npm manifests, `README.md`, and `scripts/__tests__/packaging.test.mjs` to `0.3.1`.

**Non-Goals:**
- Adding external Cargo crates or npm dependencies, or altering the `DiskIndexCache` (`index-v1.bin`) serialization format.
- Executing `git commit`, `git tag v0.3.1`, `git push`, or `npm publish` during implementation (release commit, tag, and push happen strictly after OpenSpec archive).

## Decisions

### Decision 1: Change-Aware Incremental Scan Short-Circuiting (`ScanCoordinator`)

We will retain `ScanCoordinator::run_incremental_scan<F>(&mut self, on_progress: F) -> Arc<AnalyticsSnapshot>` unchanged for callers that require an unconditional snapshot (initial startup, `RefreshNow`, `UpdateCustomPaths`, `ResetCacheAndRefresh`, CLI `--verify-local`, and existing tests), and add `ScanCoordinator::run_incremental_scan_if_changed<F>(&mut self, on_progress: F) -> Option<Arc<AnalyticsSnapshot>>` backed by a shared internal helper `scan_internal(&mut self, short_circuit_if_unchanged: bool, on_progress: F) -> Option<Arc<AnalyticsSnapshot>>`.

```mermaid
flowchart TD
    Start["scan_internal(short_circuit_if_unchanged, on_progress)"] --> Discover["Discover active roots & source fingerprints"]
    Discover --> Partition["Compare fingerprints against DiskIndexCache -> dirty_sources, active_keys"]
    Partition --> CheckGate{"short_circuit_if_unchanged && has_published_snapshot?"}
    CheckGate -- "No" --> Parse["Parse dirty_sources via rayon, prune stale keys, save cache if mutated"]
    CheckGate -- "Yes" --> Unchanged{"roots == last_roots && dirty_sources.is_empty() && no stale cache keys?"}
    Unchanged -- "Yes" --> ShortCircuit["Update last_sources, emit IndexPhase::Ready, return None"]
    Unchanged -- "No" --> Parse
    Parse --> Build["Finalize & deduplicate per provider -> build_snapshot -> has_published_snapshot = true"]
    Build --> ReturnSome["Emit IndexPhase::Ready, return Some(Arc<AnalyticsSnapshot>)"]
```

Key invariants:
- `ScanCoordinator` tracks `has_published_snapshot: bool` (initialized `false`, set `true` whenever a snapshot is constructed, and reset to `false` in `reset_cache()`). Consequently, neither the very first scan nor the scan immediately following `reset_cache()` can ever short-circuit to `None`, even on an empty corpus.
- Comparing `all_roots == self.last_roots` before overwriting `self.last_roots` ensures that adding or removing even an empty harness directory (changing `detected_harnesses`) still builds and publishes an updated snapshot.
- Checking `no_stale_keys = self.cache.entries.keys().all(|k| active_keys.contains(k))` before mutating `self.cache.entries` ensures deleted source files (`pruned == true`) never short-circuit.

*Alternatives considered*: Comparing `Arc<AnalyticsSnapshot>` equality after `build_snapshot` to decide whether to wake the UI. Rejected because running `finalize_and_deduplicate` and `build_snapshot` across hundreds of cached conversations still burns CPU on the worker thread for every spurious directory event, whereas short-circuiting after fingerprint comparison skips deduplication, snapshot construction, and UI wakes altogether.

### Decision 2: Mutating `EventKind` Filter, Summary-Only `.pb` Filter, and Bounded Trailing Burst Debouncer

In `crates/token-trace-engine/src/watcher.rs`:

1. **Mutating `EventKind` predicate (`pub fn is_mutating_watch_event_kind(kind: &notify::EventKind) -> bool`)**:
   - Returns `false` for `EventKind::Access(_)` and `EventKind::Other` (ignoring file-open/read/close access notifications from other readers or antivirus scanners).
   - Returns `true` for `EventKind::Create(_)`, `EventKind::Modify(_)`, `EventKind::Remove(_)`, and `EventKind::Any` (explicitly preserving `Modify(ModifyKind::Metadata(_))` and `Any` emitted by macOS FSEvents).
   - Combine into `is_relevant_notify_event(event: &Event) -> bool` requiring `is_mutating_watch_event_kind(&event.kind) && event.paths.iter().any(|p| is_relevant_watch_path(p))`.
2. **Summary-only `.pb` path matching in `is_relevant_watch_path(path: &Path) -> bool`**:
   - Replace `lower.ends_with(".pb")` with `lower == "agyhub_summaries_proto.pb" || lower == "jetbox_summaries_proto.pb"`.
   - Keep all existing inclusions (`.db`, `.db-journal`, non-zero `-wal`, `.pbtxt`, `transcript.jsonl`) and exclusions (`-shm`, `.tmp`, `.tmp.`, `transcript_full.jsonl`, `0`-byte `-wal`) intact.
3. **Trailing-edge burst-coalescing debouncer with max-wait cap (`BurstDebouncer`)**:
   - Encapsulate debounce timing in a deterministic, clock-injectable struct `BurstDebouncer` with `QUIET_DEBOUNCE_WINDOW = Duration::from_millis(250)` and `MAX_DEBOUNCE_WAIT = Duration::from_millis(800)`:
     - `record_event(&mut self, now: Instant)` sets `self.first_dirty_at.get_or_insert(now)` and `self.last_dirty_at = Some(now)`.
     - `is_pending(&self) -> bool` returns `self.first_dirty_at.is_some()`.
     - `is_ready(&self, now: Instant) -> bool` returns `true` when `(first_dirty_at, last_dirty_at)` is `Some((first, last))` and either `now.saturating_duration_since(last) >= QUIET_DEBOUNCE_WINDOW` (quiet settle reached) or `now.saturating_duration_since(first) >= MAX_DEBOUNCE_WAIT` (continuous streaming cap reached).
     - `reset(&mut self)` clears both timestamps to `None`.
   - **Interaction with `1.5s` `ACTIVE_WAL_POLL_INTERVAL` `stat()` probe**:
     - When `poll_active_wal_changes(&mut active_wal_map)` detects a WAL size/mtime change and `!debouncer.is_pending()` (meaning OS `notify` deferred open-handle directory notifications, as on Windows), trigger the background scan immediately on that loop tick (`wal_poll_ready = true`) rather than tacking an extra `250ms` quiet wait onto a `1.5s` poll interval. Total worst-case open-handle WAL latency stays `<= 1500ms + 80ms = 1580ms < 2000ms`.
     - When `debouncer.is_pending()` is already `true` (an OS `notify` burst is actively coalescing), let the active `BurstDebouncer` govern scan readiness so a coincidental `1.5s` poll tick neither cuts short the `250ms` quiet window nor pushes latency past `800ms`.

*Alternatives considered*: Pure trailing debounce without `MAX_DEBOUNCE_WAIT`. Rejected because an LLM streaming turn writing `transcript.jsonl` or `.db-wal` chunks every `100ms` for `15s` would starve live updates for the entire turn and violate the `< 2s` live-update SLA.

### Decision 3: Priority-Ordered Scan Modes & Quiet Background Publishing

In `run_engine_loop` (`crates/token-trace-engine/src/watcher.rs`), multiple triggers can arrive within the same `80ms` tick. We resolve them via an explicit priority lattice:

| Scan Mode (ascending priority) | Trigger | Coordinator Call | Emits `EngineEvent::Progress`? | Emits `EngineEvent::Snapshot`? |
| :--- | :--- | :--- | :--- | :--- |
| `BackgroundIfChanged` | `debouncer.is_ready(now)` or idle `wal_poll_ready` | `run_incremental_scan_if_changed(\|_\| {})` | **No** (0 progress wakes) | Only when `Some(snap)` returned |
| `QuietForced` | `EngineCommand::RefreshNow` or `EngineCommand::UpdateCustomPaths` | `run_incremental_scan(\|_\| {})` | **No** (0 progress wakes) | **Always** (`Some(snap)`) |
| `ForegroundRebuild` | Initial startup scan or `EngineCommand::ResetCacheAndRefresh` | `run_incremental_scan(\|p\| send Progress(p))` | **Yes** (`Discovering` .. `Ready`) | **Always** (`Some(snap)`) |

Whenever any scan mode executes, `debouncer.reset()` clears pending watcher timestamps so the just-completed scan is not immediately repeated on the next tick, `active_wal_map` refreshes from `coordinator.last_sources()`, and `WatchStatus` re-emits only if `roots_changed || new_roots != watched_roots`.

### Decision 4: Defense-in-Depth Foreground Indexing State Machine in `TokenTraceApp`

Even with quiet background scans in `token-trace-engine`, `TokenTraceApp` (`crates/token-trace/src/state.rs`, `app.rs`, `topbar.rs`) will enforce an explicit UI state invariant so background updates can never flicker the status pill:

```mermaid
stateDiagram-v2
    [*] --> InitialIndexing: new_desktop() / new_indexing_headless()\nhas_received_snapshot = false
    InitialIndexing --> SteadyWatching: apply_snapshot(snap)\nhas_received_snapshot = true\nforeground_rebuild_in_flight = false
    SteadyWatching --> SteadyWatching: Background Snapshot / RefreshNow\n(pill stays green 实时监听中, 0 width jitter,\ntooltip scan_stats updates in place)
    SteadyWatching --> ForegroundRebuild: trigger_reset_cache() (with live engine)\nforeground_rebuild_in_flight = true
    ForegroundRebuild --> ForegroundRebuild: EngineEvent::Progress(p)\n(pill renders amber 索引中... / 索引中 X/Y)
    ForegroundRebuild --> SteadyWatching: apply_snapshot(snap)\nforeground_rebuild_in_flight = false
```

Concrete UI mechanics:
- Add `pub foreground_rebuild_in_flight: bool` (initialized `false`) to `TokenTraceApp`.
- Define `TokenTraceApp::is_refreshing(&self) -> bool` as:
  `(!self.has_received_snapshot || self.foreground_rebuild_in_flight) && self.indexing_progress.is_some_and(|p| p.phase != IndexPhase::Ready)`.
- Keep `TokenTraceApp::is_initial_indexing(&self) -> bool` gated on `!self.has_received_snapshot`, so Empty State 1 (`正在索引本地遥测数据`) appears strictly before the first snapshot arrives, while a post-startup `ResetCacheAndRefresh` keeps current views visible and displays progress in the titlebar pill.
- Extract channel event handling into `pub fn handle_engine_event(&mut self, ev: EngineEvent)` (or `apply_engine_event` called inside `App::update` while coalescing queued `Snapshot` events to the latest snapshot per frame):
  - On `EngineEvent::Progress(p)`: update `self.indexing_progress = Some(p)` **only** when `!self.has_received_snapshot || self.foreground_rebuild_in_flight`; if `p.phase == IndexPhase::Ready`, set `self.foreground_rebuild_in_flight = false`. Ignore stray `Progress` events when `self.has_received_snapshot && !self.foreground_rebuild_in_flight`.
  - On `apply_snapshot(&mut self, snapshot)`: set `self.has_received_snapshot = true`, `self.foreground_rebuild_in_flight = false`, and if `self.indexing_progress.is_some_and(|p| p.phase != IndexPhase::Ready)`, clear `self.indexing_progress = None`.
  - In `trigger_reset_cache(&mut self)`: when `self.engine.is_some()`, call a helper `self.begin_foreground_rebuild()` (which sets `self.foreground_rebuild_in_flight = true` and `self.indexing_progress = Some(EngineProgress { phase: IndexPhase::Discovering, total_sources: 0, processed_sources: 0, cached_sources: 0, parsed_sources: 0 })`) before `engine.reset_cache_and_refresh()`. When `self.engine.is_none()` (offline fixture without a worker thread), leave `foreground_rebuild_in_flight = false` after removing the disk cache file so synchronous headless tests never stall in an unresolved rebuild state, while headless tests can test both `begin_foreground_rebuild()` + `handle_engine_event(...)` and real `EngineHandle::spawn` live updates.

*Alternatives considered*: Fixing pill width with a hardcoded pixel `w(...)` while keeping amber `索引中` transitions on background scans. Rejected because fixing width alone only hides horizontal jitter while still flashing an attention-grabbing amber warning dot/badge on every incoming AI turn; suppressing background `索引中` transitions eliminates both color strobing and text-width jitter simultaneously.

### Decision 5: Synchronized `0.3.1` Version Bump

Update SemVer `"0.3.0"` -> `"0.3.1"` in lockstep across:
- `Cargo.toml` (`[workspace.package].version = "0.3.1"`) and `Cargo.lock`
- `npm/app/package.json` (`"version": "0.3.1"` and all six `@token-trace/<os>-<arch>` `"optionalDependencies": "0.3.1"`)
- `npm/{win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` (`"version": "0.3.1"`)
- `README.md` release tag push examples (`v0.3.1` / `v0.3.1-rc.1`)
- `scripts/__tests__/packaging.test.mjs` (`assert.equal(ACTIVE_VERSION, '0.3.1')` and `assert.equal(ACTIVE_TAG, 'v0.3.1')`)

## Risks / Trade-offs

- **[Risk] Trailing `250ms` debounce + `1.5s` Windows active-WAL poll could approach the `2.0s` live-update test deadline on slow runners** → **Mitigation**: `MAX_DEBOUNCE_WAIT` is bounded at `800ms` for OS `notify` bursts (`800ms + 80ms << 2000ms`), and idle `1.5s` active-WAL `stat()` hits (`!debouncer.is_pending()`) execute immediately without waiting an extra `250ms`, keeping worst-case open-handle WAL detection around `~1.58s`.
- **[Risk] Filtering `*.pb` to summary filenames could miss a newly introduced Antigravity `.pb` artifact** → **Mitigation**: Verified directly against `crates/token-trace-providers/src/antigravity/discovery.rs` (`discover_antigravity_sources`), which exclusively enumerates `agyhub_summaries_proto.pb` and `jetbox_summaries_proto.pb` for `SourceKind::SummariesProto` alongside `*.db`, `annotations/*.pbtxt`, and `transcript.jsonl`.
- **[Risk] Explicit `ResetCacheAndRefresh` followed closely by a watcher event in the same `80ms` tick could downgrade foreground progress** → **Mitigation**: Using the `PendingScanMode` priority lattice (`ForegroundRebuild > QuietForced > BackgroundIfChanged`) guarantees `ResetCacheAndRefresh` always executes as a foreground rebuild with progress events.
