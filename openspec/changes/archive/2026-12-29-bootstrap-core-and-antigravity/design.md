# Design

## Context

`token-trace` is a greenfield repository containing `README.md` (defining the 25-harness product roadmap and pure-Rust + `cpui` stack) and OpenSpec configuration (`See proposal.md - Why`). Verification on the target Windows host confirms:

- Toolchain: `rustc 1.101.0` (`stable-x86_64-pc-windows-msvc`), supporting Rust `edition = "2024"` and `rust-version = "1.89"`.
- UI framework: `cpui = "0.4.3"` and `cpui-test = "0.4.3"` (pure-CPU immediate-mode native UI with built-in virtualized `ui.table`, right-side `ui.sheet`, custom `ui.canvas`, integrated Win11 titlebar, CJK font fallback, and offscreen headless snapshot rendering).
- Target corpus characteristics: A typical power-user Google Antigravity installation spans hundreds of per-conversation SQLite databases (`~225` `.db` files, `~1 GB` total) plus active `.db-wal` journals, summary Protobuf blobs (`agyhub_summaries_proto.pb`), `conversation_summaries.db`, `annotations/*.pbtxt`, and `brain/<uuid>/.system_generated/logs/transcript.jsonl` files that are actively held open and written by running Antigravity processes.

The architecture must satisfy two strict invariants simultaneously: **zero intrusion** (never writing or locking a single byte inside watched AI Harness directories) and **instant responsiveness** (`< 300ms` warm startup and `< 2ms` interactive cross-filtering across `50,000+` requests).

## Goals / Non-Goals

**Goals:**
- Enforce a strict unidirectional dependency DAG across four workspace crates (`token-trace-core` → `token-trace-providers` → `token-trace-engine` → `token-trace`) so adding any of the remaining 24 harnesses in v0.2+ requires implementing a single provider module without refactoring core analytics or UI widgets.
- Guarantee zero sidecar creation (`-wal`, `-shm`, `-journal`) and zero sharing violations on Windows when reading cold or actively written SQLite databases and Protobuf/JSONL files.
- Achieve `O(dirty_files)` startup and live refresh latency via a fingerprinted persistent disk index cache under `%LOCALAPPDATA%\token-trace\` and `rayon` parallel parsing.
- Keep `cpui` frame times consistently smooth (`60+ FPS` even in `cargo run` dev builds) by isolating state mutations to `App::update` / event edges, optimizing dependency crates at `opt-level = 2`, and pre-computing per-request derived metrics inside immutable `Arc<AnalyticsSnapshot>` values.
- Enable deterministic automated verification across unit tests, real local Antigravity dataset validation, and headless `cpui-test` UI frame rendering.

**Non-Goals:**
- Introducing an async network runtime (`tokio`) or heavy ORM (`diesel` / `sqlx`), as all workloads are local filesystem I/O, CPU-bound binary decoding, and desktop UI rendering.
- Depending on external `protoc` compilation or fragile generated Protobuf schemas that break on unknown wire tags.
- Implementing active directory scanners or parsers for the 24 `Planned` catalog harnesses in v0.1 beyond their canonical catalog descriptors and capability flags.
- Running a persistent background system tray daemon when the application window is closed.

## Decisions

### 1. Four-Crate Cargo Workspace & Build Profile

**Decision:** Organize the repository as a 4-crate Cargo workspace (`edition = "2024"`, `rust-version = "1.89"`):
- `crates/token-trace-core`: Pure data types, 25-harness catalog descriptors, pricing table, token/cache/speed/routing analytics math, local-timezone bucketing, filter predicates, CSV/JSON serializers, and cache schema types. Zero filesystem I/O and zero UI dependencies.
- `crates/token-trace-providers`: `HarnessProvider` trait, `ProviderRegistry`, shared zero-intrusion readers (`safe_fs`, `safe_sqlite`, `proto_wire`, `jsonl`), and `antigravity` provider implementation. Depends only on `token-trace-core` and lightweight parsing/SQLite crates (`rusqlite` with `bundled`).
- `crates/token-trace-engine`: Incremental disk cache manager (`%LOCALAPPDATA%\token-trace\`), `rayon` parallel scan coordinator, hybrid `notify` + active-WAL `stat()` watcher thread, and `mpsc` snapshot publisher via a generic wakeup callback (`Fn() + Send + Sync`).
- `crates/token-trace`: Native `cpui 0.4.3` desktop application (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`), optional CLI verification flags (e.g., `--verify-local` / `--headless-check` for automated inspection), and `cpui-test = "0.4.3"` headless UI integration tests.

Root `Cargo.toml` sets `[profile.dev.package."*"] opt-level = 2` so `cpui`'s CPU rasterizer and `rusqlite` run 10x–30x faster during development builds.

**Alternatives considered:**
- *Single monolithic crate*: Faster initial boilerplate, but allows UI state and provider SQLite quirks to leak into core math and forces full recompilation of UI code when tuning parser wire offsets.
- *Async `tokio` pipeline*: Unnecessary complexity and dependency weight for local file reads and CPU-bound decoding; `rayon` + one dedicated watcher/coordinator thread + `std::sync::mpsc` integrates directly with `cpui::Waker`.

### 2. Zero-Intrusion Filesystem & Dual-Path Zero-Sidecar SQLite Strategy

**Decision:** Route every read of watched harness directories through `safe_fs` and `safe_sqlite`:
1. **Windows Shared File Handles (`safe_fs`)**: All direct file opens (`.pb`, `.pbtxt`, `.jsonl`, header probes, and staged copies) use `OpenOptionsExt::share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)` (`0x07`) on Windows so running harnesses can concurrently write, flush, rename, or unlink files without `ERROR_SHARING_VIOLATION`.
2. **Cold SQLite Fast Path (`-wal` absent or `<= 32` bytes and no `-journal`)**:
   - Record pre-read `(db_len, db_mtime, wal_len)` and SQLite 100-byte header change counter (bytes `24..28` and `92..96`).
   - Open via URI `file:<percent_encoded_path>?mode=ro&immutable=1` with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_URI | SQLITE_OPEN_NO_MUTEX`, followed by `PRAGMA query_only = ON; PRAGMA temp_store = MEMORY;`.
   - `immutable=1` instructs SQLite not to create or probe `-wal` or `-shm` files in the source directory.
   - Re-stat `(db_len, db_mtime, wal_len)` immediately after query completion; if any value changed (the conversation became active mid-read), discard the result and retry via the staged path.
3. **Active-WAL Staged Path (`-wal > 32` bytes or `-journal` present)**:
   - Allocate a scoped RAII directory `%TEMP%\token-trace-ro\<pid>-<counter>\` (`StagedSqliteDb`, unlinked automatically in `Drop`; stale folders from dead PIDs are swept at engine startup).
   - Enforce a `64 MiB` per-database cap and a `128 MiB` per-scan staging budget. Copy `<uuid>.db` and `<uuid>.db-wal` in `64 KiB` shared-handle chunks, verifying `(db_mtime, wal_len, wal_mtime)` stability before and after copying (up to 2 brief retries on concurrent flush).
   - Open the staged copy in `%TEMP%\token-trace-ro\...` with `PRAGMA query_only = ON; PRAGMA temp_store = MEMORY;` so SQLite merges WAL frames purely inside `%TEMP%`, leaving zero trace in `~/.gemini/antigravity`.
   - Guard all SQLite blob projections with `WHERE length(blob_col) <= 16777216` (`16 MiB`) to prevent pathological memory spikes.

**Alternatives considered:**
- *Plain `mode=ro` without `immutable=1` in source directory*: SQLite still creates `-shm` / `-wal` files on disk when opening WAL-mode databases, violating zero-intrusion and risking lock contention with Antigravity.
- *`immutable=1` unconditionally on active WAL files*: Ignores uncommitted `.db-wal` frames (missing live in-progress turns) and risks `SQLITE_CORRUPT` if frames reference pages updated in WAL.

### 3. Bounded Zero-Dependency Protobuf Wire Walker & Antigravity Ingestion Pipeline

**Decision:** Implement a bounded, zero-copy wire reader `proto_wire` (`&[u8]`, max message size `16 MiB`, max nesting depth `16`) supporting wire types `0` (varint), `1` (64-bit), `2` (length-delimited bytes/submessage/packed varints), and `5` (32-bit), rather than static `.proto` code generation.

**Antigravity Extraction & Reconciliation Rules:**
- **Root Discovery**: Probe `~/.gemini/antigravity` (`Desktop`), `~/.gemini/antigravity-cli` (`CLI`), `~/.gemini/antigravity-ide` + `insiders` (`IDE`), `ANTIGRAVITY_HOME` / `GEMINI_CLI_HOME`, static `~/.t3` and `%APPDATA%\orca` ACP roots, and user-configured custom paths; canonicalize paths to prevent duplicate scanning of symlinked/aliased roots.
- **Primary Source (`conversations/<uuid>.db`)**:
  - `gen_metadata` table (`data` blob): extract `.1.3` `modelEnum`; `.1.4` `ModelUsage` (`.2` uncached input, `.3` output inclusive of thinking, `.4` optional cache write, `.5` cache read, `.6` API provider, `.7/.11/.12` provider request/response IDs, `.9` thinking, `.10` response, `.13` service tier; `effective_output = max(.3, .9 + .10)`); `.1.9.10` context window (`used`, `max`, category breakdowns); `.1.11` `ttft` (`Protobuf Duration` seconds + nanos → `ms`); `.1.12` `streaming` (`Duration` → `ms`); `.1.14` `retries`; `.1.17[].3` `retryErrors`; `.1.19` `responseModel`, `.1.21` `modelName`, `.1.22` `responseModelFull`; `.1.20[]` KV pairs (`request_id`, `cascade_id`, `root_cascade_id`, `parent_cascade_id`, `subagent_type`, `fork_source_cascade_id`); `.2` `stepIndices` (accepting BOTH repeated tag-`2` varints AND packed wire-type-`2` varint arrays); `.4` `executionId`; `.5` `error`.
  - `steps` table: build step timestamp lookup (`steps.metadata.1` `createdMs`) to assign each request the earliest valid timestamp across its `stepIndices` (fallback chain: `gen_metadata.1.9.4` → `trajectory_metadata_blob.2` → file `mtime`; reject `< 2020-01-01T00:00:00Z` or `> now + 24h`). Also scan `step_type == 23` (`CHECKPOINT` / compaction calls) extracting usage from `steps.metadata.9` / `.28.2`, classifying compaction via `step_payload.30.5` or `status == 5`, and deduplicating against `gen_metadata` step/request linkage.
  - `trajectory_metadata_blob`: extract workspace folder URI (percent-decoded and normalized to native path), git root, disambiguated `parent/repo` project display label, and git branch.
- **Metadata Enrichment**: Read `agyhub_summaries_proto.pb`, `conversation_summaries.db` (via `safe_sqlite`), and `annotations/*.pbtxt` for human-readable titles, including `/btw` side-question titles resolved by joining `conversation_parents` with the parent conversation's `raw_summary.#15.#18`.
- **Strict Fallback (`transcript.jsonl`)**: Read `brain/<uuid>/.system_generated/logs/transcript.jsonl` ONLY if `<uuid>` has no readable `conversations/<uuid>.db` (or solely to extract the first `USER_INPUT` title when summary stores lack one). Never read or aggregate `transcript_full.jsonl`.
- **Deduplication & Normalization**: Deduplicate intra-DB and cross-root by non-empty `request_id` / provider `response_id` (fallback `conv_id:exec_id:gen_idx`), suppress archived parent conversation records whose non-empty provider response IDs form a subset of a live fork's response IDs, and canonicalize `"Gemini 4 <Codename> (<Effort>)"` ↔ `"Gemini <Codename> (<Effort>)"` alongside `KNOWN_MODEL_ENUMS` (`1556` → `Gemini Helium (High)`, `1559`/`1562` → `Gemini Helium (XHigh)`, `1535` → `Gemini Neon (XHigh)`, `1427` → `Gemini Carbon (High)`, etc.).

**Alternatives considered:**
- *Generated `prost` structs*: Requires reverse-engineering strict types for every nested undocumented field; any wire-type variation (such as packed vs unpacked `stepIndices`) causes deserialization failure of the entire row.

### 4. Persistent Incremental Disk Cache & Hybrid Live Watcher

**Decision:**
- **Disk Cache (`%LOCALAPPDATA%\token-trace\index-v1.bin`)**: Serialize a versioned binary/compact cache (`magic = b"TTRC"`, `schema_version = 1`) mapping each canonical source artifact path to `{ SourceFingerprint, Vec<RawProviderRequest>, RawSessionMeta }`, written atomically via `index-v1.bin.tmp` rename. On startup, the engine stats discovered files in parallel; unchanged fingerprints reuse cached records directly while only new/modified files enter the `rayon` SQLite/Protobuf parse pool.
- **Hybrid Watcher**: Spawn `notify::RecommendedWatcher` on discovered roots (filtering out `*-shm`, `*.tmp`, `transcript_full.jsonl`, and `0`-byte `*-wal`) plus a `1.5s` timer polling `fs::metadata` on active `*-wal` files seen within the last `30 minutes` (since Windows NTFS frequently defers directory change notifications while SQLite holds an open WAL handle). Coalesce dirty paths over a `250ms` debounce window, re-parse dirty sources, re-run global fork/cross-copy deduplication and per-conversation analytics enrichment, persist updated cache entries in the background, and publish `Arc<AnalyticsSnapshot>` over `mpsc` + UI waker callback.

**Alternatives considered:**
- *SQLite-backed local cache*: Adds write-transaction overhead on startup compared to sequential memory-mapped/buffered deserialization of a single compact snapshot file (`< 50ms` for 50k records).
- *Pure `notify` watcher without WAL polling*: Misses live Antigravity turns on Windows until checkpoint or file close.

### 5. Pre-Computed Per-Request Enrichments & Fast Filter-Slice Aggregations

**Decision:** Split analytics into two tiers inside `token-trace-core`:
1. **Snapshot-Build Tier (runs once on background thread when data changes)**:
   - Sort conversations and requests chronologically; assign stable `u32` dense IDs and interned model/project IDs.
   - Compute per-request invariants once:
     - `total_input = uncached_input + cache_read + cache_write`, `total_tokens = total_input + effective_output` (never double-counting `thinking_tokens`).
     - `cache_hit_rate: Option<f64>` (gated on cache eligibility & `total_input > 0`).
     - Chronological `CacheAnomaly` (`Cleared` / `Dropped` / `Missed`) per conversation across consecutive same-`(model_family, effort)` turns (`dt <= 180s`, `total_input >= 4000`, `total_input >= 0.6 * prev_input`), resetting state on `Compaction` and skipping checkpoints.
     - `buffered_tail` detection (`duration_ms > 0 && streaming_ms < 1500 && (streaming_ms as f64 / duration_ms as f64) < 0.06 && output_tokens >= 500`) and `SpeedMode` (`Stream` when `streaming_ms >= 500 && output_tokens >= 20 && !buffered_tail`, else `Whole`).
     - `RoutingStatus` (`Matched`, `Variant`, `Mismatch`) + consecutive conversation `model_switched` (`⇄`).
     - Offline API-equivalent USD `estimated_cost` and `estimated_cache_savings` (`Option<f64>`).
     - Pre-computed local calendar `NaiveDate` and epoch-millisecond timestamp using `chrono::Local` so wall-clock day comparisons are integer operations.
2. **Filter-Slice Tier (runs in `App::update` when filter/sort changes)**:
   - Single linear pass over `snapshot.requests` producing `filtered_indices: Vec<u32>` + `OverviewAggregates` (KPIs, 32-bucket sparklines, token composition segments, trend series, 371-day local wall-clock heatmap, 32-slice model health matrix, model/project cards with 28-bucket project micro-heatmaps, expandable model-variant breakdown rows, Tukey IQR-fenced duration-weighted `Avg TPS` / `P50 TPS` / `Peak TPS`, and `Avg`/`P50`/`P90` TTFT).

**Alternatives considered:**
- *Re-running anomaly/routing/timezone conversion during every UI render frame*: Wastes CPU cycles and violates `cpui`'s immediate-mode frame budget.

### 6. `cpui 0.4.3` Immediate-Mode UI State & Rendering Architecture

**Decision:** Structure `TokenTraceApp` around `cpui 0.4.3`'s exact lifecycle guarantees:
- **`App::update(&mut self, app: &mut AppControl<'_>)`**:
  1. First line: `if app.windows().is_empty() { app.quit(); return; }` to guarantee clean process exit on window close.
  2. Drain `engine_rx.try_iter()` for indexing progress and `Arc<AnalyticsSnapshot>`.
  3. If `snapshot_dirty || filter_dirty || sort_dirty`: rebuild `CachedViewSlice` (`filtered_indices`, sorted table mapping, `OverviewAggregates`) and restore `selected_row: Option<usize>` by looking up `selected_event_id` in the new sorted view so live updates never jump selection.
- **`App::ui(&mut self, ui: &mut Ui<'_>)` (Pure & Double-Pass Safe)**:
  - Never drain channels or rebuild heavy aggregations unconditionally inside `App::ui` (which `cpui` can run twice per frame for layout settlement); mutate `FilterState` / `SortState` / `UiPrefs` only inside discrete interaction branches (`.clicked()`, `.changed()`, `.sort_changed()`), setting `filter_dirty = true` (or updating the view slice once on that exact interaction edge).
  - **Window & Typography**: Configure `integrated_title_bar(true)`, pad custom top bar with `ui.title_bar_insets()` and `.drag_window()`, load `FontSet` with `cjk_language = Some("zh-CN")` and `Locale::zh_cn()`, and apply `.tabular_nums(true)` across every KPI number, badge counter, and table column.
  - **Canvas Widgets**: Use `ui.canvas(w, h).track_pointer().paint(|p| ...)` for all sparklines, stacked composition bar, trend chart, 371-cell heatmap, 32-slice health timeline, and 28-bucket project strips—always guarding `let (w, h) = p.size(); if w <= 1.0 || h <= 1.0 { return; }` on frame 0.
  - **Virtualized Trace Table & Right-Side Sheet**: Render Tab 2 (`请求追踪`) with `ui.table(&columns, view.rows.len())` (enforcing exact 10-column parity between `TableColumn` definitions and `TableRow` cells) and render the Request Detail Inspector with `ui.sheet("request-detail").side(Side::Right).size(520)` (`ui.drawer` is bottom-only in `cpui 0.4.3`).
  - **Headless Snapshot Testing**: Drive `TokenTraceApp` under `cpui-test = "0.4.3"` across deterministic fixtures (populated multi-model/subagent/anomaly dataset + all 4 empty/loading states) to verify widget layout, state transitions, and offscreen frame rendering without requiring an interactive desktop session.

## Risks / Trade-offs

- **[Concurrent WAL checkpoint during staging copy]** → Mitigated by opening with `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`, checking pre/post `(db_mtime, wal_len, wal_mtime)` stability across up to 2 fast retries, and failing gracefully to the last cached entry for that single DB until the next `1.5s` watcher tick.
- **[Undocumented Antigravity Protobuf schema drift across versions]** → Mitigated by the fault-tolerant `proto_wire` reader (ignoring unknown tags, supporting both packed and unpacked `stepIndices`, falling back across 4 timestamp sources, and isolating any malformed row without failing the DB).
- **[Windows delayed NTFS `notify` events on open `.db-wal` handles]** → Mitigated by the hybrid `1.5s` `stat()` poller targeting recently active `.db-wal` files while ignoring `0`-byte `-wal` and `-shm` churn.
- **[`cpui` two-pass layout execution causing duplicate work or missed clicks]** → Mitigated by draining `mpsc` channels and running slice rebuilds strictly in `App::update` / explicit widget event edges, keeping `App::ui` read-only over `CachedViewSlice`.
- **[API-equivalent USD pricing misunderstandings on subscription plans]** → Mitigated by explicitly labeling costs in the UI as `预估等效费用` / `缓存节省` (offline API-equivalent reference rates) and returning `None` (`—`) rather than `$0.00` for unmapped models.

## Migration Plan

1. **Greenfield Deployment**: `v0.1` introduces the initial workspace and binary; no legacy user state exists to migrate.
2. **Forward-Compatible Local Cache**: Store the index cache and UI preferences in `%LOCALAPPDATA%\token-trace\` with an explicit `schema_version` header (`index-v1.bin`). Future releases that add new fields or providers simply increment `schema_version`, causing automatic atomic cache invalidation and clean re-indexing from the untouched source harness files.
3. **Rollback / Uninstall**: Because Token Trace performs zero writes to `~/.gemini/antigravity` or any other harness folder, rolling back or removing the app requires only deleting the executable and `%LOCALAPPDATA%\token-trace\` (plus any automatic `%TEMP%\token-trace-ro\` folder).
