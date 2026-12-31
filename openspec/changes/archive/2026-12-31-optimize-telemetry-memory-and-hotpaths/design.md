# Design

## Context

See `proposal.md` for user-facing motivation and `specs/` for behavioral requirements. Four technical constraints in the current workspace (`v0.5.0`, Rust `edition = "2024"`, `bincode = "1.3"`, `rusqlite = "0.34"`, `cpui = "0.4.3"`) shape this implementation:

1. **Zero external crate additions in Change 1**:
   - `Cargo.lock` already resolves `serde 1.0.230` and `serde_core 1.0.230`; enabling `serde = { version = "1", features = ["derive", "rc"] }` in workspace `Cargo.toml` unlocks `Serialize`/`Deserialize` on `Arc<T>` and `Box<str>` with zero new external crates.
   - Global allocator replacement (`mimalloc` on Unix) is strictly deferred to Change 2 (`adopt-unix-mimalloc-allocator`).
2. **Byte-level backward compatibility with `index-v1.bin` (`CACHE_SCHEMA_VERSION = 1`)**:
   - `DiskIndexCache` (`crates/token-trace-engine/src/cache.rs`) writes `b"TTRC"` + `1u32.to_le_bytes()` followed by `bincode::serialize_into(&mut writer, &self.entries)`.
   - `bincode::serialize_into` and `bincode::deserialize_from` in `bincode 1.3` use `bincode::DefaultOptions::new().with_fixint_encoding().allow_trailing_bytes()` (not `bincode::options()`, which defaults to varint encoding). Under `bincode 1.3` fixint encoding, `String`, `Box<str>`, and `Arc<str>` all encode identically as `u64` little-endian byte length + UTF-8 bytes, and `RawRequestRecord` and `Arc<RawRequestRecord>` encode identically via `T`'s field sequence. Existing `index-v1.bin` caches therefore remain 100% readable and writable without bumping `CACHE_SCHEMA_VERSION`.
3. **Zero-intrusion SQLite and live-watch SLAs**:
   - `open_and_query` (`crates/token-trace-providers/src/safe_sqlite.rs`) opens cold databases with `immutable=1` (`query_only=ON`, `temp_store=MEMORY`) and validates `pre.metadata_matches(&post) && post.is_cold()` after `query_fn` completes, discarding and retrying via `%TEMP%\token-trace-ro\` active-WAL staging if the database mutated mid-read. Streaming row decoding inside `query_fn` must preserve this exact stability check and `16 MiB` `MAX_SQL_BLOB_BYTES` guard.
   - Warm startup hydration must remain `< 300ms`, and active-WAL appends must continue publishing in-memory `Arc<AnalyticsSnapshot>` updates within `< 2s`.
4. **Exact statistical, deduplication, export, and UI parity**:
   - Every metric in `--verify-local --json` (request counts, token totals, cache hit rates, Tukey-fenced throughput, TTFT quantiles, routing statuses, cache anomalies, and USD cost/savings estimates), CSV/JSON export columns, and all `headless_ui` visual/interaction invariants (including omitting zero-token `ContextCategoryUsage` items constructed directly in UI tests) must remain bit-for-bit and behaviorally identical.

## Goals / Non-Goals

**Goals:**
- Shrink `size_of::<RequestRecord>()` from ~`972 B` to `<= 256 B` (~`200 B`) and share `Arc<RawRequestRecord>` + `Arc<str>` across `DiskIndexCache` and `AnalyticsSnapshot` with zero foreground/background deep copies.
- Prevent unbounded string-pool growth over multi-day desktop uptime via reference-counted `StringPool::prune_unreferenced()` (`Arc::strong_count(s) > 1`) while keeping high-cardinality UUIDs and error blobs out of the global pool.
- Eliminate multi-megabyte SQLite `step_payload` reads, intermediate `Vec<Vec<u8>>` DB buffers, 95% zero-token `ContextCategoryUsage` leaves, unpooled cache-load allocation spikes, `1.5s` `12.45 MB` disk-cache rewrite storms, 600k+ snapshot model-parsing allocations, 130k+ per-keypress ASCII search lowercase allocations, and per-frame UI clones.

**Non-Goals:**
- Introducing `mimalloc` or any third-party crate dependency.
- Changing `CACHE_SCHEMA_VERSION`, `settings.json` schema, default `1540×920` window geometry, UI layout/copy/shortcuts, analytics formulas, or workspace/npm package versions (`0.5.0`).

## Decisions

### Decision 1: Three-Tier String Representation & Reference-Counted `StringPool` (`token-trace-core`)

Inserting high-cardinality unique UUIDs (`event_id`, `provider_response_id`) or arbitrary error stack traces into a global `HashSet<Arc<str>>` would waste hash-table buckets, add `16 B` `Arc` reference-count headers to single-owner strings, and increase memory pressure. Instead, we partition all string fields into three explicit tiers backed by a `StringPool` in `crates/token-trace-core/src/string_pool.rs` (re-exported from `token-trace-core`):

| Tier | Rust Type | Pooled in `StringPool`? | Target Fields | Memory & CPU Rationale |
| :--- | :--- | :---: | :--- | :--- |
| **Layer A** (Low/medium cardinality, high repetition) | `Arc<str>` / `Option<Arc<str>>` | **Yes** | `RawRequestRecord`: `source_path`, `conversation_id`, `cascade_id`, `root_cascade_id`, `parent_cascade_id`, `fork_source_cascade_id`, `execution_id` (86.4% repeat rate), `requested_model`, `response_model`, `response_model_full`, `api_provider`, `service_tier`, `subagent_type`<br>`ContextCategoryUsage`: `label`<br>`SessionMetadata`: `conversation_id`, `title`, `workspace_path`, `git_root`, `repo_name`, `project_label`, `git_branch`, `parent_conversation_id`, `root_conversation_id`, `fork_source_conversation_id`, `subagent_type`, `source_path`<br>`RequestRecord`: `session_title`, `workspace_path`, `project_label`, `git_branch`, `model_family`, `model_effort`, `previous_model`<br>`DiskIndexCache`: `entries` map key (`Arc<str>`) & `AnalyticsSnapshot`/`ProviderFinalizeResult`: `sessions` map key (`Arc<str>`) | `16 B` fat pointer (saving `8 B` stack inline vs `24 B` `String`), zero-allocation `HashSet::get(&str)` lookup via `Borrow<str>`, and O(1) `Arc::clone` across cache, deduplication, and snapshots |
| **Layer B** (High cardinality, intra-record overlap) | `Arc<str>` / `Option<Arc<str>>` | **No** | `RawRequestRecord`: `event_id`, `provider_request_id` | Never touches `StringPool`; when `provider_request_id.as_deref() == Some(event_id.as_ref())`, `provider_request_id = Some(Arc::clone(&event_id))` eliminates ~14,300 duplicate UUID allocations in O(1) |
| **Layer C** (High cardinality unshared or sparse long text) | `Option<Box<str>>` / `Vec<Box<str>>` | **No** | `RawRequestRecord`: `provider_response_id`, `error`, `retry_errors` | `16 B` fat pointer without `String`'s `8 B` capacity word and without `Arc`'s `16 B` atomic refcount header |

`StringPool` API and lifecycle:
- `intern(&mut self, s: &str) -> Arc<str>`: checks `self.set.get(s)`; on hit returns `Arc::clone(existing)` with zero allocation; on miss allocates `Arc::<str>::from(s)`, inserts a clone, and returns it.
- `intern_arc(&mut self, slot: &mut Arc<str>)` and `intern_opt_arc(&mut self, slot: &mut Option<Arc<str>>)`: replaces `*slot` in place with the canonical pooled `Arc<str>` (skipping work when `Arc::ptr_eq` already matches).
- `prune_unreferenced(&mut self) -> usize`: removes entries where `Arc::strong_count(s) <= 1` (i.e. held solely by the pool itself after all `CachedSourceEntry` records referencing a deleted conversation were dropped).
- Provide a canonical compaction helper `compact_raw_request_in_place(raw: &mut RawRequestRecord, pool: &mut StringPool)` (and `intern_session_metadata_in_place`) used identically during `parse_source` merge and `DiskIndexCache` hydration to intern Layer A fields, share `cascade_id` with `conversation_id` when equal, coalesce `provider_request_id` with `event_id` when equal, recursively prune zero-token empty `ContextCategoryUsage` leaves and intern remaining `label`s, clear `raw.step_indices = Vec::new()`, and pre-canonicalize `raw.requested_model`.

*Alternatives considered*: Global `OnceLock<Mutex<HashSet<&'static str>>>` string leaking or third-party `lasso`/`smol_str`/`ustr` crates. Rejected because `Box::leak` leaks deleted-session titles/paths permanently, third-party crates violate Change 1's zero-new-dependency constraint, and `HashSet<Arc<str>>` owned by `ScanCoordinator` provides lock-free single-owner pooling plus deterministic reference-counted GC.

### Decision 2: Zero-Copy `Arc<RawRequestRecord>` & `Arc<OverviewAggregates>` Sharing with Copy-on-Write Model Fallback

```mermaid
flowchart LR
    Cache["DiskIndexCache.entries (CachedSourceEntry)"] -->|"Vec of Arc RawRequestRecord"| Dedup["finalize_antigravity_outputs (8-byte Arc::clone)"]
    Dedup -->|"Zero record copy when canonical"| Snap["AnalyticsSnapshot.requests (RequestRecord.raw: Arc RawRequestRecord)"]
    Snap -->|"Single-pass slice evaluation"| View["ViewSlice (overview: Arc OverviewAggregates)"]
    View -->|"8-byte Arc::clone per frame"| UI["cpui Render Pass (Overview / Requests / Detail)"]
```

- `SourceParseOutput::requests` and `ProviderFinalizeResult::requests` change from `Vec<RawRequestRecord>` to `Vec<Arc<RawRequestRecord>>`.
- `RequestRecord::raw` changes from `RawRequestRecord` to `Arc<RawRequestRecord>`. `build_snapshot` and `build_snapshot_with_tz` accept `Vec<Arc<RawRequestRecord>>` (preserving unambiguous type inference for empty `vec![]` callers).
- **Copy-on-write model normalization compatibility**:
  - Both `parse_source` and `DiskIndexCache::load_with_pool` pre-canonicalize `requested_model` (including resolving `"Model #<enum>"` via `resolve_model_enum` and folding `"Gemini 4 <Codename>"` / `"(Extra High)"` via `canonicalize_model_string`).
  - In `build_snapshot_with_tz`, we compute/lookup the canonical `Arc<str>` for `(raw.requested_model, raw.model_enum)` and compare `raw.requested_model.as_ref() != canonical.as_ref()` **before** mutating. Only when they differ (e.g. unit tests constructing unnormalized `RawRequestRecord`s directly or a binary upgrade adding new `KNOWN_MODEL_ENUMS` entries against an existing cache) do we call `Arc::make_mut(&mut raw).requested_model = Arc::clone(&canonical)`. Thus 99.99%+ of runtime records remain 100% shared (`Arc::ptr_eq` between `DiskIndexCache` and `AnalyticsSnapshot`), while existing tests asserting `snap.requests[i].raw.requested_model` pass verbatim.
- `ViewSlice::overview` changes from `OverviewAggregates` to `Arc<OverviewAggregates>`.

*Alternatives considered*: Storing `canonical_requested_model: Arc<str>` separately on `RequestRecord` without ever mutating `raw.requested_model`. Rejected because `snapshot.rs`, `export.rs`, `filter.rs`, `requests.rs`, `detail_sheet.rs`, and `verify_local.rs` read `req.raw.requested_model` directly (including existing unit tests asserting `snap.requests[0].raw.requested_model == "Gemini Hydrogen (Orchestrator)"`), whereas conditional `Arc::make_mut` preserves every caller and test invariant while achieving zero-copy sharing for all pre-normalized records.

### Decision 3: Conditional SQLite `step_payload` Projection, Streaming Cursor Decoding, Zero-Leaf Pruning & Borrowed Deduplication (`token-trace-providers`)

1. **Conditional `steps.step_payload` SQL projection (`crates/token-trace-providers/src/antigravity/sqlite_parse.rs`)**:
   - Ordinary tool/assistant steps store full file reads and command outputs in `steps.step_payload` (`25–34 MB` per conversation DB) while their `createdMs` timestamp already resides in the tiny `steps.metadata` column. `step_payload` is only needed when:
     1. `step_type == 23` (checkpoint/compaction step inspecting `.30.5` compaction marker or `.5` fallback metadata), OR
     2. `metadata IS NULL OR length(metadata) = 0` (fallback timestamp/usage extraction from `step_payload.#5`).
   - When `payload_col` exists:
     - If `cols.contains("metadata") && type_expr != "NULL"`, project:
       `CASE WHEN ({type_expr} = 23 OR metadata IS NULL OR length(metadata) = 0) AND length({col}) <= {MAX_SQL_BLOB_BYTES} THEN {col} ELSE NULL END`
     - Otherwise (partial/legacy schemas lacking `metadata` or `step_type`/`type`), fall back to `bounded_blob_sql(col)` (`CASE WHEN length({col}) <= {MAX_SQL_BLOB_BYTES} THEN {col} ELSE NULL END`).
2. **Streaming zero-copy cursor decoding inside `open_and_query`**:
   - Eliminate `RawDbExtraction` (`gen_blobs: Vec<(u32, Vec<u8>)>`, `steps: Vec<RawStepRow>` with owned `Vec<u8>` fields).
   - Inside `extract_db_rows(conn, now_ms)` (executed within `open_and_query`), borrow SQLite cursor slices directly via `row.get_ref(idx)?.as_blob_or_null()?` (`Option<&[u8]>`) and immediately decode into compact structs (`DecodedGenMetadata`, `step_created_ms: HashMap<u32, i64>`, `checkpoint_candidates`, `DecodedTrajectoryMetadata`).
   - Because `extract_db_rows` still runs synchronously inside `run_cold_immutable` prior to the post-read `probe_sqlite_state` check, any mid-read cold mutation still discards the decoded result and retries via `run_active_wal_staged`.
   - Keep `DecodedGenMetadata.step_indices: Vec<u32>` during `parse_conversation_db` to populate `covered_step_indices`, `resolve_request_timestamp`, and `step_to_model`, then emit `step_indices: Vec::new()` on every constructed `RawRequestRecord` (including compaction records).
3. **Decoding-time pruning of zero-token `ContextCategoryUsage` leaves (`crates/token-trace-providers/src/antigravity/proto_parse.rs`)**:
   - In `decode_context_category`, after recursively decoding child categories (which are pruned bottom-up), return `None` whenever `tokens == 0 && children.is_empty()` (in addition to `label.is_empty() && tokens == 0 && children.is_empty()`).
   - A parent category with `tokens == 0` that owns at least one positive-token descendant has `!children.is_empty()`, so its hierarchy is preserved. `ContextCategoryUsage` itself continues to allow `tokens: 0` when directly instantiated in `headless_ui.rs` zero-omission tests.
4. **Zero-allocation deduplication (`crates/token-trace-providers/src/antigravity/dedup.rs`)**:
   - Replace `fn canonical_dedup_key(req: &RawRequestRecord) -> String` (`format!("req:{rid}")`) with a `Copy` borrowed enum:
     `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] enum DedupKey<'a> { Req(&'a str), Resp(&'a str), Ev(&'a str) }`.
   - Replace `HashSet<String>` in `find_suppressed_archived_parent_convs` and `convs_with_db_requests` with `HashSet<&str>` / `HashSet<Arc<str>>`, cloning only `Arc<RawRequestRecord>` pointers.

*Alternatives considered*: Dropping `step_indices` from `RawRequestRecord` entirely. Rejected because removing a serialized struct field changes the `bincode` positional layout of `RawRequestRecord` and would break `CACHE_SCHEMA_VERSION = 1` backward compatibility with existing `index-v1.bin` files; serializing an empty `Vec::new()` writes a single `0u64` length tag (valid `bincode` v1 `Vec<u32>`) and occupies zero heap capacity in RAM.

### Decision 4: Streaming Pooled `DiskIndexCache` Hydration & Throttled Live-Watch Cache Persistence (`token-trace-engine`)

```mermaid
flowchart TD
    Tick["Post-startup BackgroundIfChanged scan mutates cache"] --> Mark["Set cache_dirty = true, record first_dirty_at & last_mutation_at"]
    Mark --> AgeCheck{"now - last_flush_at >= 30s?"}
    AgeCheck -- "Yes" --> FlushNow["save_atomic(index-v1.bin) + prune_unreferenced() + clear cache_dirty"]
    AgeCheck -- "No" --> PublishOnly["Skip disk rewrite; publish Arc AnalyticsSnapshot in < 2s"]
    PublishOnly --> Loop["Watcher 80ms loop tick"]
    Loop --> IdleOrCap{"cache_dirty && (idle >= 5s || dirty_age >= 30s)?"}
    IdleOrCap -- "Yes" --> FlushNow
    Loop --> ExplicitCmd{"RefreshNow / UpdateCustomPaths / ResetCache / Shutdown?"}
    ExplicitCmd -- "Yes" --> FlushNow
```

1. **Streaming `MapAccess` deserialization with `DeserializeSeed` (`crates/token-trace-engine/src/cache.rs`)**:
   - Update `DiskIndexCache::entries` to `HashMap<Arc<str>, CachedSourceEntry>`.
   - Implement `DiskIndexCache::load_with_pool(path: &Path, pool: &mut StringPool) -> Self` (with `DiskIndexCache::load(path: &Path)` delegating via a local `StringPool::new()`).
   - Use `bincode::DefaultOptions::new().with_fixint_encoding().allow_trailing_bytes().deserialize_from_seed(PooledEntriesSeed { pool }, reader)` (matching `bincode::serialize_into` / `bincode::deserialize_from` wire options bit-for-bit).
   - Inside `Visitor::visit_map`, pull one `(String, CachedSourceEntry)` (or `(Arc<str>, CachedSourceEntry)`) at a time from `MapAccess`: immediately intern the map key, compact every `Arc<RawRequestRecord>` (via `Arc::make_mut` while refcount is `1` during load) and `SessionMetadata` against `self.pool`, prune legacy zero-token empty context leaves, clear legacy non-empty `step_indices` vectors (`Vec::new()` dropping excess capacity), and insert into the pre-sized `HashMap`. Peak startup heap drops from 240k+ unpooled duplicate strings to a single entry's transient scratch space.
2. **`ScanCoordinator` pool lifecycle & controllable persistence policy (`crates/token-trace-engine/src/coordinator.rs`, `watcher.rs`)**:
   - `ScanCoordinator` owns `string_pool: StringPool`, `cache_dirty: bool`, `first_cache_dirty_at: Option<Instant>`, and `last_cache_dirty_at: Option<Instant>` (plus `last_cache_flush_at: Option<Instant>`).
   - During `dirty_sources.par_iter()`, `rayon` workers parse dirty files independently without lock contention; when the coordinator merges `parsed_entries` into `self.cache.entries` on the engine thread, it interns each new entry's strings into `self.string_pool`.
   - When stale entries are pruned (`pruned == true`), `reset_cache()` runs, or a disk flush executes after pruning, the coordinator invokes `self.string_pool.prune_unreferenced()`.
   - **Backward-compatible persistence defaults**:
     - `ScanCoordinator::run_incremental_scan` and `ScanCoordinator::run_incremental_scan_if_changed` continue to flush dirty cache state synchronously to disk immediately, preserving 100% compatibility with all existing unit tests and `--verify-local`.
     - Add `ScanCoordinator::run_incremental_scan_if_changed_with_persist<F>(&mut self, persist_immediately: bool, on_progress: F) -> Option<Arc<AnalyticsSnapshot>>`, `pub fn has_dirty_cache(&self) -> bool`, and `pub fn flush_cache_if_dirty(&mut self) -> std::io::Result<bool>`.
     - In `watcher.rs` (`run_engine_loop`), define `BACKGROUND_CACHE_IDLE_FLUSH = Duration::from_secs(5)` and `BACKGROUND_CACHE_MAX_DIRTY_AGE = Duration::from_secs(30)`:
       - Initial startup scan, `EngineCommand::RefreshNow`, `EngineCommand::UpdateCustomPaths`, and `EngineCommand::ResetCacheAndRefresh` always persist immediately (and flush any previously deferred `cache_dirty` state even if the explicit `RefreshNow` itself found zero new dirty files).
       - `PendingScanMode::BackgroundIfChanged` passes `persist_immediately = false`, flushing immediately only if `first_cache_dirty_at` has already reached `30s` (or no flush has occurred in `>= 30s` while dirty age `>= 30s`), and otherwise deferring `save_atomic` until the loop observes `now - last_cache_dirty_at >= 5s` (quiet settle) or `now - first_cache_dirty_at >= 30s` (max cap).
       - On `EngineCommand::Shutdown` or `cmd_rx` disconnection before `run_engine_loop` exits, unconditionally call `let _ = coordinator.flush_cache_if_dirty();` so zero cached parse work is lost on application close.

*Alternatives considered*: Flushing `index-v1.bin` via incremental append-only log segments. Rejected because append-only journals require a new on-disk cache format (`CACHE_SCHEMA_VERSION = 2`) and periodic compaction, whereas a `5s` idle / `30s` max-age write throttle preserves `index-v1.bin` v1 verbatim while cutting active-coding disk writes from 40×/minute (`~500 MB/min`) to 2×/minute (`~25 MB/min`).

### Decision 5: Snapshot Model Memoization, Single-Pass Slice Evaluation, Single-Pass Sequence Annotation & Zero-Allocation ASCII Search (`token-trace-core`)

1. **Function-local memoization in `build_snapshot_with_tz` (`snapshot.rs`, `pricing.rs`)**:
   - Add `pub fn lookup_pricing_by_family(family: &str) -> Option<ModelPricingRate>` and `pub fn estimate_cost_with_rate(rate: ModelPricingRate, tokens: &NormalizedTokenUsage) -> CostEstimate` in `pricing.rs` (having `lookup_pricing` and `estimate_cost` delegate to them so floating-point arithmetic is bit-identical).
   - Inside `build_snapshot_with_tz`, maintain:
     - A local `StringPool` for session-disambiguated `project_label`s, fallback titles, `model_family`, and `model_effort`.
     - `model_memo: HashMap<(Arc<str>, Option<u32>), MemoizedModel>` caching `{ canonical_model: Arc<str>, family: Arc<str>, effort: Option<Arc<str>>, pricing_rate: Option<ModelPricingRate> }`.
     - `routing_memo: HashMap<(Arc<str>, Option<u32>, Option<Arc<str>>), RoutingStatus>` caching `classify_routing_with_enum`.
   - With < 50 distinct `(model, enum, response_model)` combinations across 14,400+ requests, model parsing and routing allocations drop from 600,000+ to < 200.
2. **Single-pass `evaluate_view_slice_with_tz` (`snapshot.rs`)**:
   - Pre-compile `let prepared_filter = filter.prepare();` once per slice evaluation.
   - Iterate `&snapshot.requests` in a single loop: evaluate `prepared_filter.matches_without_time(req)` once; when `true`, push `req` into `heatmap_records`, then evaluate time-window membership (`time_slice` or `time_range`) to either push `req.id` into `filtered_indices` or set `has_records_outside_time_range = true`.
3. **Chronological single-pass `annotate_conversation_sequences` (`analytics.rs`)**:
   - Check in `O(N)` whether `records` is already sorted chronologically by `(timestamp_ms, gen_index, event_id)` within each conversation (which always holds after `build_snapshot_with_tz`'s chronological sort).
   - **Fast path (sorted)**: iterate `records.iter_mut()` once with `HashMap<Arc<str>, ConvSeqState>` storing `(Option<CacheBaseline>, Option<Arc<str>>)` where `CacheBaseline` holds `model_family: Arc<str>` and `model_effort: Option<Arc<str>>`. Compare `model_effort` via `match (&prev.model_effort, &rec.model_effort) { (Some(a), Some(b)) => a.eq_ignore_ascii_case(b), (None, None) => true, _ => false }` (zero `.to_ascii_lowercase()` allocations) and assign `rec.previous_model = Some(Arc::clone(prev_model))`.
   - **Fallback path (unsorted direct unit-test input)**: sort a single `Vec<usize>` (`0..records.len()`) by `(timestamp_ms, gen_index, event_id)` and run the same state machine over those indices so out-of-order standalone unit tests behave identically without per-conversation `String` / `Vec<usize>` bucket allocations.
4. **Zero-allocation ASCII case-insensitive search (`filter.rs`)**:
   - Implement `contains_ascii_case_insensitive(haystack: &str, needle: &[u8]) -> bool` using sliding window `haystack.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))` (with first-byte ASCII fold fast-skip).
   - When `search_query.trim()` is pure ASCII (`is_ascii()`), scan all 8 candidate fields on `RequestRecord` with zero heap allocations. When `search_query.trim()` contains non-ASCII characters (such as Chinese titles or paths), precompute `query_lower = query.to_lowercase()` once per slice evaluation (or query check) and match Unicode-insensitively so CJK and accented characters match identically to today.

### Decision 6: Zero-Clone Per-Frame UI Rendering & Closed-Drawer Zero Allocation (`crates/token-trace`)

| UI Module | Current Per-Frame Allocation | Optimized Zero-Clone Design |
| :--- | :--- | :--- |
| `overview.rs` | `let ov = app.view.overview.clone();` deep-clones 371 heatmap cells, trend buckets, sparklines, and breakdown rows every frame | `let ov = Arc::clone(&app.view.overview);` (8-byte atomic refcount increment) |
| `detail_sheet.rs` | Clones `Option<RequestRecord>` every frame even when closed, and serializes `export_requests_json(&[req])` every frame while open | Skip record lookup when `!ui.is_dialog_open("request-detail") && !app.detail_sheet_requested`; borrow `&RequestRecord` via `let snapshot = Arc::clone(&app.snapshot);` while open; run `export_requests_json` strictly inside the `"复制 JSON"` click branch |
| `state.rs` & `topbar.rs` | Rebuilds `model_options: Vec<(String, String)>` and `project_options: Vec<(String, String)>` on every frame in `render_filter_bar` | Precompute `app.cached_model_options` and `app.cached_project_options` once inside `TokenTraceApp::apply_snapshot` (and initialize default `"全部模型"` / `"全部项目"` in `TokenTraceApp::base`), borrowing slices in `render_filter_bar` |
| `sidebar.rs` & `settings_sheet.rs` | Clones `harness_summaries` in `render_sidebar`, and constructs `detected_set`, `custom_paths`, `scan_stats`, `settings_file_display`, and `update_state` outside `.children(...)` every frame when drawers are closed | Clone `Arc::clone(&app.snapshot)` in `render_sidebar` to iterate `&snapshot.harness_summaries`; move `harness-catalog` and `settings` data preparation inside their `.children(\|ui\| { ... })` open-sheet closures |
| `requests.rs` | `RowContextAction::FilterParentSession(RequestRecord)` and `CopyFullJson(RequestRecord)` clone full `RequestRecord`s | Store lightweight `u32` request IDs (`FilterParentSession(u32)`, `CopyFullJson(u32)`) and resolve `app.snapshot.request_by_id(id)` on menu activation |

## Risks / Trade-offs

- **[Risk] Using mismatched `bincode` options in `DeserializeSeed` could fail to load existing `index-v1.bin` caches** → **Mitigation**: Explicitly use `bincode::DefaultOptions::new().with_fixint_encoding().allow_trailing_bytes().deserialize_from_seed(...)` to match `bincode::serialize_into` bit-for-bit, and add a dedicated regression test serializing a legacy `HashMap<String, LegacyCachedSourceEntry>` (with `String` fields, non-empty `step_indices`, and zero-token `ContextCategoryUsage` leaves) via `bincode::serialize_into` and loading it through `DiskIndexCache::load_with_pool`.
- **[Risk] Throttling background disk-cache writes could lose up to `30s` of newly parsed entries on an abrupt `SIGKILL` / power loss** → **Mitigation**: Bounded at `5s` idle / `30s` max dirty age; clean window close / `EngineHandle::drop` sends `EngineCommand::Shutdown` which flushes synchronously; and even after an ungraceful crash, fingerprint comparison re-parses only the 1–2 dirty WAL files on next startup in milliseconds.
- **[Risk] Conditional `steps.step_payload` SQL projection could skip fallback timestamps on unusual Antigravity schemas lacking `metadata` or `step_type` columns** → **Mitigation**: Guard the conditional `CASE WHEN` on `cols.contains("metadata") && type_expr != "NULL"` AND include `OR metadata IS NULL OR length(metadata) = 0` inside the `CASE WHEN`, automatically falling back to `bounded_blob_sql` whenever either column is absent.
- **[Risk] Shared `Arc<RawRequestRecord>` mutation via `Arc::make_mut` could trigger unexpected clones if `parse_source` and `build_snapshot_with_tz` normalize model names slightly differently** → **Mitigation**: Apply the exact same canonicalization pipeline (`resolve_model_enum` for `"Model #<enum>"` + `canonicalize_model_string`) during `parse_source` and `DiskIndexCache::load_with_pool`, and assert `Arc::ptr_eq` between cached `SourceParseOutput` records and `AnalyticsSnapshot.requests[i].raw` in integration tests.
