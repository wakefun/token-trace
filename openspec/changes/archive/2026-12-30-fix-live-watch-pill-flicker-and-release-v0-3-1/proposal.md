# Proposal

## Why

During active AI coding sessions, the titlebar live watch status pill (`● 实时监听中`) continuously strobes between green `实时监听中` and amber `索引中...` / `索引中 X/Y` with horizontal layout jitter because noisy non-mutating filesystem events and non-summary `*.pb` writes trigger redundant background rescans, every rescan rebuilds a full snapshot even when zero telemetry sources changed, and every background scan emits foreground `EngineProgress` phases that wake and repaint the titlebar multiple times per second. Hardening the filesystem watcher and incremental scan pipeline to coalesce bursts, skip no-op rescans, and keep background live updates quiet—while bumping the workspace and all seven `@token-trace/*` npm manifests to `0.3.1`—delivers a steady, distraction-free `v0.3.1` patch release.

## What Changes

- **Harden live filesystem watcher filtering and burst-coalescing debounce (`token-trace-engine`)**:
  - Ignore non-mutating `notify::EventKind` variants (`EventKind::Access(_)` and `EventKind::Other`) while accepting `Create(_)`, `Modify(_)`, `Remove(_)`, and `Any` (preserving macOS FSEvents metadata-modify events).
  - Tighten `.pb` path matching in `is_relevant_watch_path` so only `agyhub_summaries_proto.pb` and `jetbox_summaries_proto.pb` qualify as watched `.pb` targets rather than arbitrary `*.pb` files, while preserving existing rules for `.db`, `.db-journal`, non-zero `-wal`, `.pbtxt`, `transcript.jsonl`, and `-shm` / `.tmp` / `transcript_full.jsonl` / `0`-byte `-wal` rejection.
  - Replace the `250ms` leading-edge watcher throttle with a trailing-edge burst-coalescing debounce (`250ms` quiet settle window) bounded by an `800ms` maximum wait cap so multi-file streaming bursts coalesce cleanly while remaining well within the `< 2s` live-update SLA (including `1.5s` active-WAL `stat()` polling on Windows open handles).
- **Short-circuit no-op background rescans and suppress background progress churn (`token-trace-engine`)**:
  - Preserve `ScanCoordinator::run_incremental_scan` backward compatibility while adding a change-aware entrypoint (`ScanCoordinator::run_incremental_scan_if_changed`) that returns `None`—skipping redundant disk-cache writes, provider deduplication, `AnalyticsSnapshot` reconstruction, and UI wakes—when an initial snapshot has already been published, discovered roots are unchanged, `dirty_sources.is_empty()`, and no stale cache entries were pruned.
  - Suppress `EngineEvent::Progress` phase emissions (`Discovering` -> `HydratingCache` -> `Parsing` -> `Finalizing` -> `Ready`) on automatic background live-watch updates and routine post-startup incremental `RefreshNow` / `UpdateCustomPaths` scans, while continuing to emit full foreground `EngineEvent::Progress` during initial startup indexing (before first snapshot) and explicit `ResetCacheAndRefresh` cache rebuilds.
- **Keep the titlebar live watch status pill steady across background updates (`token-trace`)**:
  - Gate foreground indexing UI feedback in `TokenTraceApp` (`state.rs`, `app.rs`, `topbar.rs`) so once `has_received_snapshot` is `true`, incoming background live-watch updates keep the titlebar status pill steady green (`palette.success`, `● 实时监听中` / `● 监听中`) with zero amber `索引中...` / `索引中 X/Y` flash and zero horizontal width or position jitter, updating `app.snapshot`, `app.view`, and hover tooltip `scan_stats` seamlessly in place.
  - Preserve Empty State 1 (`正在索引本地遥测数据`) and the amber `索引中` titlebar pill during initial startup before the first snapshot arrives, and explicitly enter foreground `索引中` progress feedback when the user triggers `清空并重建缓存` (`ResetCacheAndRefresh`), returning cleanly to steady green `● 实时监听中` once the rebuilt snapshot arrives.
- **Prepare synchronized `0.3.1` workspace and 7-package npm manifests**:
  - Bump `[workspace.package].version` in `Cargo.toml` from `"0.3.0"` to `"0.3.1"` (refreshing `Cargo.lock`), synchronize `"version": "0.3.1"` across all seven `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` manifests and all six exact `"optionalDependencies"` in `npm/app/package.json`, and update release tag examples in `README.md` (`v0.3.1` / `v0.3.1-rc.1`) plus active version assertions in `scripts/__tests__/packaging.test.mjs` (`'0.3.1'` / `'v0.3.1'`).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `multi-harness-core`: Refine `Hybrid live filesystem watcher and debounced snapshot publishing` to require non-mutating `Access`/`Other` event filtering, summary-only `.pb` watch-path matching (`agyhub_summaries_proto.pb` and `jetbox_summaries_proto.pb`), trailing burst-coalescing debounce with a `< 2s` bounded maximum wait, no-op background scan short-circuiting when roots and source fingerprints are unchanged, and quiet background snapshot publishing without foreground indexing-phase churn.
- `desktop-ui`: Refine `Global filter bar, live watcher status, and removable cross-filter chips` to specify steady green `实时监听中` / `监听中` titlebar pill behavior (zero amber `索引中` flash and zero horizontal layout jitter) during post-startup background live-watch updates versus foreground `索引中` progress feedback during initial startup and explicit cache reset (`ResetCacheAndRefresh`).
- `npm-distribution`: Update `Scoped 1+6 npm package topology, provenance metadata, and payload layout` and `Hermetic offline Node testability and synced npm release documentation` synced release version expectations from `0.3.0` / `v0.3.0` to `0.3.1` / `v0.3.1`.

## Impact

- **`crates/token-trace-engine`**: Updates `src/coordinator.rs`, `src/watcher.rs`, and `src/lib.rs` (if exporting event-kind filter helpers) with `run_incremental_scan_if_changed`, `EventKind` filtering, summary-only `.pb` path filtering, trailing `250ms` / `800ms`-capped burst debounce, quiet vs. foreground scan execution, and unit/integration tests.
- **`crates/token-trace`**: Updates `src/state.rs`, `src/app.rs`, `src/topbar.rs`, and `tests/headless_ui.rs` with foreground-indexing state gating, explicit `ResetCacheAndRefresh` progress re-entry, steady green status pill rendering across live updates, and deterministic headless UI regression tests.
- **Release & Packaging (`Cargo.toml`, `Cargo.lock`, `npm/*/package.json`, `README.md`, `scripts/__tests__/packaging.test.mjs`)**: Synchronizes all Rust workspace and `@token-trace/*` npm package versions to `0.3.1` with zero new Cargo or npm dependencies and zero disk-cache schema changes.
