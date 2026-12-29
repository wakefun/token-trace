# Proposal

## Why

Developers running local AI Harnesses (CLI coding agents, AI IDEs, and editor extensions) currently lack a fast, zero-intrusion native desktop tool to inspect per-request token consumption, prompt-cache hit rates, cache-drop regressions, streaming generation speed (`Tokens/s`), TTFT latency, subagent/compaction overhead, and model routing variants without installing invasive HTTPS proxies, custom certificates, or IDE hooks. Bootstrapping **Token Trace v0.1** on pure Rust and `cpui` establishes a scalable multi-harness architecture across all 25 planned harnesses in `README.md` while delivering complete, forensic-grade local analytics and request tracing for **Google Antigravity** out of the box.

## What Changes

- **Bootstrap Modular Multi-Harness Rust Workspace**: Create a Cargo workspace (`edition = "2024"`, `rust-version = "1.89"`) cleanly separating canonical domain & analytics logic (`core`), pluggable zero-intrusion data ingestion (`providers`), incremental caching & live file-watching coordination (`engine`), and the native desktop interface (`ui` / `token-trace` binary).
- **Register 25-Harness Architecture & Catalog**: Define canonical `HarnessId`, `HarnessCategory` (`Cli`, `IdeDesktop`, `IdeExtension`), `HarnessDescriptor`, `ProviderCapabilities`, and `HarnessProvider` traits covering all 25 `README.md` harnesses (1 active `GoogleAntigravity` provider in v0.1 + 24 declarative catalog descriptors ready for single-module activation in v0.2+).
- **Deliver Zero-Intrusion Google Antigravity Provider**: Discover and parse local Antigravity `Desktop`, `CLI`, `IDE`, and custom/ACP roots directly from SQLite and Protobuf artifacts (`conversations/<uuid>.db`, `agyhub_summaries_proto.pb`, `conversation_summaries.db`, `annotations/*.pbtxt`) with strict zero-sidecar WAL-safe read-only/staged access and non-double-counted `transcript.jsonl` fallback only when `.db` files are absent or unreadable.
- **Implement Precision Token, Cache, Throughput & Routing Analytics Engine**: Compute exact non-double-counted token totals (`thinking` included inside `output`), local wall-clock time-window buckets, gated cache hit rates, chronological cache-drop anomalies (`Cleared` / `Dropped` / `Missed`), buffered-tail-guarded `Tokens/s` with Tukey IQR outlier fencing, `TTFT` quantiles (`Avg` / `P50` / `P90`), model routing classifications (`Matched` / `Variant` / `Mismatch` / `Switched`), and offline API-equivalent USD cost and cache-savings estimates.
- **Build Incremental Disk Index Cache & Hybrid Live Watcher**: Persist per-file parse results under the OS local cache directory (`%LOCALAPPDATA%\token-trace\`) for `< 300ms` warm startups across hundreds of databases, paired with a hybrid `notify` watcher and active-WAL metadata probe publishing immutable `Arc<AnalyticsSnapshot>` updates to the UI.
- **Deliver Native `cpui 0.4.3` Desktop UI & Headless Verification**: Ship a Chinese-first, Win11-integrated desktop interface featuring Dark/Light themes, `K/M` vs `万/亿` unit formatting, global cross-filtering, **Tab 1 — `数据概览` (Statistics Overview)** with custom `ui.canvas` charts and expandable routing-variant tables, **Tab 2 — `请求追踪` (Virtualized Request Trace List)** for 50k+ rows, a **Slide-Over Request Detail Inspector**, CSV/JSON export, four distinct empty/loading states, and automated verification via `cpui-test` plus real local Antigravity dataset validation.
- **Explicit Out-of-Scope Boundaries**: No active parsers for the remaining 24 cataloged harnesses in v0.1, and strictly zero network proxying, HTTPS certificate installation, IDE hook/CDP injection, or cloud OAuth quota polling.

## Capabilities

### New Capabilities
- `multi-harness-core`: Canonical multi-harness domain model (25 cataloged harnesses, normalized request/session/token/timing types), `HarnessProvider` trait and `ProviderRegistry`, shared zero-intrusion filesystem/SQLite/Protobuf/JSONL primitives, persistent incremental disk index cache, and hybrid file-watcher snapshot engine.
- `antigravity-provider`: Zero-intrusion Google Antigravity root discovery, zero-sidecar cold/active-WAL SQLite and Protobuf extraction (`gen_metadata`, `steps` including `step_type == 23` compactions, `trajectory_metadata_blob`, summaries, annotations), fallback-only `transcript.jsonl` parsing, cross-copy/fork deduplication, subagent attribution, and model normalization.
- `analytics-engine`: Exact token accounting invariants, local-timezone window bucketing, gated cache hit rate math, chronological cache-drop anomaly detection, buffered-tail-guarded `Tokens/s` and Tukey IQR-fenced aggregate throughput, `TTFT` quantiles, routing variant classification, and offline API-equivalent cost/cache-savings estimation.
- `desktop-ui`: Native `cpui 0.4.3` application shell, multi-harness sidebar and 25-harness catalog modal, global filter bar and cross-filter chips, `数据概览` Statistics Overview dashboard and canvas visualizations, virtualized `请求追踪` Request Trace table, slide-over Request Detail Inspector, CSV/JSON export, theme/unit settings, empty states, and headless `cpui-test` snapshot verification.

### Modified Capabilities
<!-- None: greenfield repository with no existing specifications under openspec/specs/. -->

## Impact

- **Repository Structure & Build**: Introduces root `Cargo.toml` workspace (`edition = "2024"`, `rust-version = "1.89"`, `[profile.dev.package."*"] opt-level = 2`), `.gitignore` updates for `/target`, and modular crates (`crates/token-trace-core`, `crates/token-trace-providers`, `crates/token-trace-engine`, and `crates/token-trace` UI/CLI binary + integration/headless tests).
- **Key Dependencies**: `cpui = "0.4.3"`, `cpui-test = "0.4.3"` (dev), `rusqlite` (bundled), `rayon`, `notify`, `chrono`, `serde` / `serde_json`, persistent binary/JSON cache serialization, and Windows `OpenOptionsExt::share_mode` (`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`).
- **Local System Footprint**: Read-only zero-byte-modification guarantee on all watched AI Harness directories (e.g., `~/.gemini/antigravity`); writes strictly confined to `%LOCALAPPDATA%\token-trace\` (incremental index cache & UI preferences), `%TEMP%\token-trace-ro\` (ephemeral RAII staged active-WAL copies cleaned on `Drop`), and user-initiated CSV/JSON export paths.
