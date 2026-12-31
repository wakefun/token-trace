# multi-harness-core Spec Delta

## MODIFIED Requirements

### Requirement: Persistent incremental disk index cache
The system SHALL persist per-file normalized parse artifacts in the OS local cache directory (`%LOCALAPPDATA%\token-trace\`) keyed by schema version and file fingerprint (canonical path, byte size, modification time, and SQLite header/WAL change counters), streaming compatible cache entries into a shared string pool, reclaiming unreferenced strings when stale sources are pruned or reset, and re-parsing only new or dirty files on startup.

#### Scenario: Warm startup meets sub-300ms target on large corpus
- **WHEN** Token Trace starts against an already-indexed corpus of ~225 databases (~1 GB) with no modified files
- **THEN** the system hydrates the cached index and publishes the initial analytics snapshot in under `300ms` without re-opening unchanged source databases

#### Scenario: Cache reset or schema version bump triggers clean rebuild
- **WHEN** the persisted cache schema version differs from the binary's version or the user triggers a cache reset
- **THEN** the system invalidates the local cache file in `%LOCALAPPDATA%\token-trace\` and performs a clean full re-index of discovered roots

#### Scenario: Streaming hydration deduplicates repeated strings and preserves schema-v1 cache compatibility
- **WHEN** the system loads an existing schema-compatible disk index cache containing repeated source paths, conversation identifiers, model names, workspace paths, or context category labels
- **THEN** the cache hydrates incrementally entry-by-entry without failing deserialization, shares identical low-cardinality strings across cached records and built snapshots, and produces identical request and token totals

#### Scenario: Pruning removed telemetry sources reclaims unreferenced interned strings
- **WHEN** previously indexed telemetry files are deleted or excluded from watched roots and subsequent incremental scans or cache resets prune their cached entries
- **THEN** interned strings referenced exclusively by the pruned entries are released from the shared string pool so long-running sessions do not accumulate stale string memory

### Requirement: Hybrid live filesystem watcher and debounced snapshot publishing
The system SHALL watch discovered harness roots via mutating OS file notifications (ignoring access/other events, `-shm` / `0`-byte `-wal` noise, and non-summary `.pb` files) plus a `1.5s` active-WAL `stat()` probe, coalescing write bursts within `< 2s`, short-circuiting unchanged background scans, publishing quiet background snapshots, and throttling background disk-cache rewrites while flushing synchronously on startup, explicit commands, idle/age bounds, and shutdown.

#### Scenario: Active Windows WAL append is detected despite deferred directory notifications
- **WHEN** a running AI Harness flushes new request metadata to an open `.db-wal` file on Windows without closing its file handle
- **THEN** the periodic active-WAL metadata probe or OS watcher marks the database dirty within `1.5s`, re-parses only that changed source, and delivers a fresh immutable snapshot to wake the UI

#### Scenario: Non-mutating OS events and non-summary protobuf files are ignored by the watcher
- **WHEN** the OS watcher emits non-mutating `Access` or `Other` notifications on watched files, or mutating events on `-shm`, `0`-byte `-wal`, `.tmp`, `transcript_full.jsonl`, or arbitrary `*.pb` files other than `agyhub_summaries_proto.pb` and `jetbox_summaries_proto.pb`
- **THEN** the watcher filters out those events without scheduling a background incremental scan

#### Scenario: Multi-file write bursts coalesce within bounded debounce without exceeding 2s latency
- **WHEN** an active AI Harness emits rapid consecutive mutating writes across watched `.db-wal`, summary `.pb`, `.pbtxt`, or `transcript.jsonl` sources
- **THEN** the watcher coalesces trailing burst events during a quiet settle window bounded by a maximum wait cap so a fresh snapshot publishes within `< 2s` of the initial write

#### Scenario: No-op background scan short-circuits without rebuilding snapshots or waking the UI
- **WHEN** a post-startup background scan runs and discovered roots are unchanged, zero watched sources have dirty fingerprints, and zero cached entries were pruned
- **THEN** the coordinator short-circuits without rewriting the disk index cache, re-running deduplication, rebuilding an analytics snapshot, or waking the UI

#### Scenario: Quiet background live updates suppress foreground indexing progress phases
- **WHEN** a post-startup background live-watch scan detects a modified telemetry source and publishes a new snapshot (whereas initial startup or an explicit cache reset runs a foreground rebuild)
- **THEN** the background live-watch scan emits the updated snapshot without emitting intermediate foreground indexing-phase events, while initial startup and explicit cache resets emit full foreground indexing progress phases

#### Scenario: Frequent background WAL ticks publish snapshots within 2s while coalescing disk cache writes
- **WHEN** an active conversation emits repeated post-startup live-watch updates within the disk-write throttle window
- **THEN** each update publishes a fresh in-memory analytics snapshot to the UI within `< 2s` without rewriting the full disk index cache on every incremental tick, and persists the dirty cache once the idle settle window or maximum dirty-cache age elapses

#### Scenario: Explicit user commands and engine shutdown flush pending dirty cache immediately
- **WHEN** the in-memory index cache has unwritten dirty updates from throttled background live-watch scans and the user triggers a manual refresh, custom-path update, cache reset, or clean engine shutdown
- **THEN** the engine synchronously flushes (or resets and rebuilds) the disk index cache before completing the command or terminating the background worker
