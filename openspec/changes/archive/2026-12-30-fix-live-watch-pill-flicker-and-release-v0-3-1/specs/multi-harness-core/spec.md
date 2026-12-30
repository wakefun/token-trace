# multi-harness-core Spec Delta

## MODIFIED Requirements

### Requirement: Hybrid live filesystem watcher and debounced snapshot publishing
The system SHALL watch discovered harness roots using mutating OS file notifications (ignoring access/other events, `-shm` / `0`-byte `-wal` noise, and non-summary `.pb` files) plus a `1.5s` `stat()` probe on active WAL files, coalescing write bursts within a `< 2s` bounded debounce, short-circuiting no-op background scans when roots and source fingerprints are unchanged, and publishing snapshots without foreground indexing-phase churn.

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
