# Proposal

## Why

Token Trace currently misclassifies official Antigravity backend model aliases and omitted effort suffixes (such as `Gemini Helium (XHigh)` returning `gemini-4-helium` or `Orchestrator (Argon)` returning `gemini-pro-orchestrator-g1-pro`) as routing anomalies, always resets to `数据概览` on launch instead of remembering the user's active tab, forces every `请求追踪` row into a tall uniform two-line layout regardless of routing state, and clutters the Request Detail Inspector (`请求详情检查器`) with zero-value (`0`, `0.0`, `0ms`) metrics while hiding `项目` whenever `工作区路径` is present. Aligning model routing classification with `agy-powertools`, persisting the last active top-level tab, redesigning `请求追踪` into a dense variable-height virtualized list (single-line for ordinary requests, two-line strictly on routing variants/mismatches) with purple thinking-token cues, omitting zero-value fields in Request Detail, and bumping workspace and all seven `@token-trace/*` npm manifests to `0.3.0` delivers a sharper, noise-free `v0.3.0` release.

## What Changes

- **Align model identity, enum mappings, and routing variant classification with `agy-powertools`**:
  - Extend codename normalization and model family/pricing parsing in `token-trace-core` to include `Argon` alongside `Neon`, `Carbon`, `Helium`, and `Hydrogen`, plus `Orchestrator` codename variants (`Orchestrator (Carbon)`, `Orchestrator (Neon)`, `Orchestrator (Argon)`) and Claude 5.x dot/hyphen versions.
  - Expand `KNOWN_MODEL_ENUMS` (`resolve_model_enum`) with verified Antigravity 2.31.0 descriptor mappings (`342`, `1016`, `1026`, `1035`, `1071`, `1132`, `1298`, `1318–1320`, `1401–1402`, `1417–1419`, `1427`, `1437`, `1525–1528`, `1530–1533`, `1535`, `1537`, `1667–1669`) while preserving existing required mappings (`1556` -> `Gemini Helium (High)`, `1559`/`1562` -> `Gemini Helium (XHigh)`, `1535` -> `Gemini Neon (XHigh)`, `1427` -> `Gemini Carbon (High)`).
  - Replace naive slug equality in `classify_routing` (and add enum-aware `classify_routing_with_enum` wired into `snapshot.rs`) with `agy-powertools`-aligned `modelIdentity`, `canonicalModelToken` (stripping `models/` and normalizing `(\d+)\.(\d+)` -> `$1-$2`), and `KNOWN_RESPONSE_MODEL_ALIASES`: official backend aliases with or without effort suffix (e.g., `Gemini Helium (XHigh)` -> `gemini-4-helium` or `gemini-helium`, `Orchestrator (Argon)` -> `gemini-pro-orchestrator-g1-pro`, `Gemini Hydrogen (Orchestrator)` or `modelEnum == 1669` -> `gemini-flash-worker-agy`) classify as `RoutingStatus::Matched`; longest-first `{base}-*` suffixes (e.g., `gemini-4-neon-control`, `gemini-helium-tiered-xhigh`, `claude-opus-5-5-low` on `(Medium)`) classify as `RoutingStatus::Variant`; unresolved placeholders (`Model #...`, `Unknown Model`) safely fall back to `RoutingStatus::Variant`; and cross-family substitutions classify as `RoutingStatus::Mismatch`. Because `routing_status` is dynamically computed during `AnalyticsSnapshot` construction rather than persisted in `DiskIndexCache`, cached historical records re-evaluate automatically on startup without bumping the disk cache schema.
- **Persist and restore the user's last active top-level tab (`数据概览` vs `请求追踪`)**:
  - Persist `last_active_tab` in `AppSettings` (`settings.json`) with `#[serde(default)]` backward compatibility defaulting to `数据概览` (`Overview`).
  - Restore `active_tab` from `AppSettings.last_active_tab` on startup and persist changes whenever the user switches tabs in the titlebar or drills down from `数据概览` / Request Detail into `请求追踪`.
- **Redesign `请求追踪` into a compact variable-height virtualized list with purple thinking cues**:
  - Replace `cpui::Table` (which enforces uniform `row_height` and plain `&str` headers) with a sticky custom sortable/resizable 10-column header row paired with `cpui::List` (`ui.list(row_count).estimated_row_height(...)` + `scrollbar_gutter()` + `row_key(...)` + `ui.scroll_to_row(...)`), preserving `50,000+`-row virtualization, column sorting, drag column width resizing, `event_id`-anchored live selection, and `↑`/`↓`/`Enter`/`Esc` keyboard navigation.
  - Rename `会话 / 项目` to `会话` (rendering a single-line session title plus optional inline `子代理:<type>` / `压缩` scope badge, removing project/branch text from list rows) and ensure `会话与工作区溯源` in Request Detail always displays `项目` whenever `project_label` is non-empty, even alongside `工作区路径`.
  - Render the `输出(含思考)` header with `含思考` styled in purple (`palette.thinking`), and render cell values on a single line as `<output>/<thinking>` with `<thinking>` in purple (`palette.thinking`) when `thinking_tokens > 0` or `<output>` alone when `thinking_tokens == 0` (removing the second line and `思` prefix).
  - Render `速度 / TTFT` on a single line (speed with `[尾]` when `buffered_tail`, plus inline muted TTFT when `ttft_ms > 0`) and `缓存命中率` on a single line (hit rate plus inline `缓存清空`/`缓存骤降`/`缓存未命中` anomaly badge when present) so cache anomalies never expand row height.
  - Render `模型` on a single line when `RoutingStatus::Matched`, expanding the row to two lines (`↳ <responseModel>` or `异族返回` + `↳ <responseModel>`) strictly when `RoutingStatus::Variant` or `RoutingStatus::Mismatch`.
- **Omit zero-value fields across the slide-over Request Detail Inspector (`请求详情检查器`)**:
  - Hide `等效费用` in the Summary card when `None` or `<= 0.0`.
  - Omit any zero-token (`== 0`) breakdown rows in `Token 精确明细`, hide the `缓存命中率` header text when `None` or `<= 0.0` (unless a `cache_anomaly` is present), and omit the entire Token Breakdown card when `total_tokens() == 0`.
  - Recursively omit zero-token (`tokens == 0` with no non-zero descendants) categories in `上下文窗口占用 (Context Window)`, and omit the entire Context Window card when `used_tokens == 0` and no non-zero categories exist.
  - Omit any `None` or `<= 0` stat tiles among `首字延迟 (TTFT)`, `流式时长 (Streaming)`, `总耗时 (Total)`, `Stream tok/s`, `Whole tok/s`, and `展示速度` in `时延与吞吐量诊断`, and omit the entire Timing Forensics card when zero positive stat tiles remain and `!buffered_tail`.
- **Prepare synchronized `0.3.0` workspace and 7-package npm manifests**:
  - Bump `[workspace.package].version` in `Cargo.toml` (refreshing `Cargo.lock`), all seven `npm/*/package.json` manifests (including exact `"0.3.0"` `optionalDependencies` on `@token-trace/app`), `README.md` release examples where versioned, and `scripts/__tests__/packaging.test.mjs` version expectations to `0.3.0` / `v0.3.0`, ready for post-archive `v0.3.0` git tagging and dual-channel publication.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `analytics-engine`: Align `Model routing variant and consecutive switch classification` with `agy-powertools` canonical identity, official backend alias table, omitted effort-suffix matching, `gemini-flash-worker-agy` Hydrogen orchestrator mapping, longest-first `{base}-*` variant classification, placeholder fallback, and cross-family mismatch detection.
- `antigravity-provider`: Expand `Model codename and enum normalization` to normalize `Argon` alongside `Neon`/`Carbon`/`Helium`/`Hydrogen`, normalize `Orchestrator` codename labels, and add verified Antigravity 2.31.0 `KNOWN_MODEL_ENUMS` while preserving existing required enum mappings.
- `desktop-ui`: Add `Persistent last active tab across restarts`; update `Virtualized Request Trace List with stable selection across live updates` for variable-height rows (1-line normal vs 2-line routing variant/mismatch), `会话`-only column, purple `输出(含思考)` header and inline `<output>/<thinking>` cells, single-line `速度 / TTFT`, and inline cache-anomaly badges; update `Slide-over Request Detail Inspector token, context, and timing forensics` and `Slide-over Request Detail Inspector diagnostics, provenance, and navigation` to omit zero-value metrics/cards and always display `项目` in provenance when non-empty.
- `npm-distribution`: Update synced SemVer version expectations across `Cargo.toml`, `Cargo.lock`, all seven `npm/*/package.json` manifests, and offline packaging verification from `0.2.0` / `v0.2.0` to `0.3.0` / `v0.3.0`.

## Impact

- **`crates/token-trace-core`**: Updates `src/models_norm.rs`, `src/pricing.rs`, `src/snapshot.rs`, and `src/lib.rs` for `Argon` codename support, expanded `KNOWN_MODEL_ENUMS`, `agy-powertools`-aligned routing classification (`classify_routing` / `classify_routing_with_enum`), and unit tests.
- **`crates/token-trace-engine`**: Adds persisted `ActiveTab` (or re-exported workspace tab enum) to `AppSettings.last_active_tab` with `#[serde(default)]` backward-compatible `settings.json` serialization in `src/settings.rs`.
- **`crates/token-trace`**: Updates `src/state.rs`, `src/topbar.rs`, `src/overview.rs`, `src/requests.rs`, `src/detail_sheet.rs`, `src/lib.rs`, and `tests/headless_ui.rs` for active-tab persistence, variable-height virtualized `请求追踪` list with custom sortable/resizable header, zero-value filtering and always-shown `项目` in Request Detail, and comprehensive headless UI verification.
- **Release & Packaging (`Cargo.toml`, `Cargo.lock`, `npm/*/package.json`, `scripts/__tests__/packaging.test.mjs`, `README.md`)**: Synchronizes all Rust workspace and `@token-trace/*` npm package versions to `0.3.0` with zero new external Cargo or npm dependencies and zero disk-cache schema breaking changes.
