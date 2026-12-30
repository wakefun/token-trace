# Design

## Context

See `proposal.md` for user-facing motivation. Four technical constraints in the current workspace (`v0.2.0`, Rust `edition = "2024"`, `cpui = "0.4.3"`) shape this implementation:

1. **Routing classification & disk cache boundaries**: `RawRequestRecord` (serialized in `index-v1.bin` via `DiskIndexCache`) stores `requested_model: String`, `model_enum: Option<u32>`, and `response_model: Option<String>`, while `RequestRecord.routing_status` is computed dynamically inside `token_trace_core::snapshot::build_snapshot_with_tz`. Currently `models_norm::classify_routing` only checks `compact_slug` equality and family equality without `model_enum` or official backend alias tables, so omitted effort suffixes (`Gemini Helium (XHigh)` -> `gemini-4-helium`) and orchestrator backend slugs (`Orchestrator (Argon)` -> `gemini-pro-orchestrator-g1-pro`, `modelEnum == 1669` -> `gemini-flash-worker-agy`) misclassify as `Variant` or `Mismatch`.
2. **Workspace crate layering for `AppSettings`**: `AppSettings` lives in `token-trace-engine` (`crates/token-trace-engine/src/settings.rs`), whereas `ActiveTab` currently lives in the top-level binary/UI crate `token-trace` (`crates/token-trace/src/state.rs`). Persisting `last_active_tab` inside `AppSettings` without inverting the dependency graph (`token-trace -> token-trace-engine -> token-trace-core`) requires defining or hosting the serializable tab enum in `token-trace-engine` (or `token-trace-core`) and re-exporting it in `token-trace`.
3. **`cpui 0.4.3` table vs. variable-height virtual list constraints**: `cpui::Table` (`ui.table(&columns, row_count).row_height(44)`) hardcodes `RowHeight::Fixed(row_height)` and restricts `TableColumn::new(title: &'a str)` headers to single-color plain `&str` labels. Achieving both (a) a multi-color `输出(含思考)` header where `含思考` renders in `palette.thinking` and (b) compact 1-line rows for `RoutingStatus::Matched` versus 2-line rows strictly for `RoutingStatus::Variant | RoutingStatus::Mismatch` at `50,000+` rows requires pairing a custom sticky header row with `cpui::List` (`ui.list(row_count).estimated_row_height(...)`).
4. **Release version synchronization**: `scripts/verify-npm-packages.mjs` and `.github/workflows/release.yml` enforce exact SemVer parity across `[workspace.package].version` in `Cargo.toml`, all seven `npm/*/package.json` manifests, `@token-trace/app`'s six exact `optionalDependencies`, and the `v*` release tag.

## Goals / Non-Goals

**Goals:**
- Achieve deterministic 1-to-1 parity with `agy-powertools` (`lib/dashboard.mjs` and `lib/database.mjs`) for model identity parsing, `Argon` and `Orchestrator` codenames, verified Antigravity 2.31.0 `modelEnum` resolution, and `Matched` / `Variant` / `Mismatch` routing classification without invalidating existing `index-v1.bin` caches.
- Persist `last_active_tab` atomically in `settings.json` with backward-compatible deserialization for existing `v0.1.x` / `v0.2.0` user configs.
- Replace `ui.table` in `请求追踪` with a sticky sortable/resizable 10-column header and variable-height `ui.list` that preserves `50,000+`-row virtualization (`< 5s` headless render), sub-pixel column alignment across the scrollbar gutter, `Role::ColumnHeader` and `Role::Row` accessibility semantics, `event_id`-anchored live selection, and keyboard navigation.
- Eliminate visual zero-value noise in `请求详情检查器` while guaranteeing `项目` is always visible in `会话与工作区溯源` when `project_label` is non-empty.
- Sync Rust workspace and all 7 `@token-trace/*` package manifests and offline packaging tests to `0.3.0`.

**Non-Goals:**
- Adding new Cargo crates or npm runtime dependencies.
- Modifying `.github/workflows/release.yml` job topology or running `git commit`, `git tag v0.3.0`, `git push`, or `npm publish` during implementation (live git commit/tag/push is executed strictly **after** OpenSpec archive so archived spec deltas ship inside the `v0.3.0` commit).
- Bumping `DiskIndexCache` (`index-v1.bin`) binary format version unless newly ingested enum-only raw records require a user-triggered cache reset (already exposed in Settings via `重置缓存`).

## Decisions

### Decision 1: `agy-powertools`-Aligned Model Identity, Enum Table, and Routing Classifier

We will implement a dedicated routing identity parser (`routing_model_identity` + `canonical_model_token`) and alias table in `crates/token-trace-core/src/models_norm.rs` without external regex crates (using pure-Rust ASCII string scanning for zero allocation overhead and zero new dependencies), and expose `classify_routing_with_enum(requested_model: &str, model_enum: Option<u32>, response_model: Option<&str>) -> RoutingStatus` while keeping `classify_routing(requested_model, response_model)` delegating to `classify_routing_with_enum(requested_model, None, response_model)`.

```mermaid
flowchart TD
    A["Input: requested_model, model_enum, response_model"] --> B{"response_model empty OR id empty?"}
    B -- "Yes" --> M1["RoutingStatus::Matched"]
    B -- "No" --> C["Compute routing_model_identity(requested_model) -> (id, effort)"]
    C --> D["Canonicalize response_model -> resp_canon (strip 'models/', dot versions d.d -> d-d)"]
    D --> E["Build bases = { canonical(id) } U KNOWN_RESPONSE_MODEL_ALIASES[id]"]
    E --> F{"model_enum == Some(1669) OR Hydrogen + '(orchestrator)'?"}
    F -- "Yes" --> G["Insert 'gemini-flash-worker-agy' into bases"]
    F -- "No" --> H["Build exact = bases U { base-effort | effort.is_some() }"]
    G --> H
    H --> I{"resp_canon in exact?"}
    I -- "Yes" --> M2["RoutingStatus::Matched"]
    I -- "No" --> J{"Any base (longest-first): resp_canon.starts_with(base + '-')?"}
    J -- "Yes" --> V1["RoutingStatus::Variant"]
    J -- "No" --> K{"requested_model is 'Model #...' or 'Unknown Model'?"}
    K -- "Yes" --> V2["RoutingStatus::Variant (safe placeholder fallback)"]
    K -- "No" --> X["RoutingStatus::Mismatch"]
```

Key normalization and alias rules in `models_norm.rs` and `pricing.rs`:

| Component | Behavior |
| :--- | :--- |
| **Codename folding** | Extend `canonicalize_model_string`, `extract_model_family`, and `pricing::lookup_pricing` to include `Argon` (`Gemini 4 Argon ...` -> `Gemini Argon ...`, family `Gemini Argon`, `Orchestrator (Argon)` -> family `Orchestrator (Argon)`, plus `Claude Opus 5.5` pricing/family support). Normalize `(Extra High)` effort suffix to `XHigh`. |
| **`routing_model_identity(raw)`** | Extract optional effort (`low`, `medium`, `high`, `xhigh`, `extra high` -> `xhigh`, `max`, `minimal`, `thinking`) from parenthetical `(...)` or trailing `[-_\s]<effort>` (excluding `thinking` on bare trailing hyphens to match `agy-powertools`). For `^orchestrator(?:\s*\(([^)]+)\)\|\s+(.+))?$`: if tail contains `claude`, emit `orchestrator-<norm>` (converting `claude-(opus\|sonnet\|haiku)-d.d` -> `d-d`); if tail is empty or `(?:gemini[\s-]*4[\s-]*)?(neon\|carbon\|argon\|hydrogen\|helium)$`, emit `gemini-pro-orchestrator` for empty/`carbon` and `gemini-pro-orchestrator-<codename>` otherwise. For general strings: lowercase, strip `(...)`, collapse whitespace to `-`, strip trailing effort token, convert Claude `d.d` -> `d-d`, and fold leading `gemini-4-` (before `[a-z]`) to `gemini-`. |
| **`KNOWN_RESPONSE_MODEL_ALIASES`** | Bidirectional `gemini-{neon,carbon,helium,hydrogen,argon}` <-> `gemini-4-{neon,carbon,helium,hydrogen,argon}`; `gemini-pro-orchestrator` -> `["gemini-pro-orchestrator"]`; `gemini-pro-orchestrator-argon` -> `["gemini-pro-orchestrator-argon", "gemini-pro-orchestrator-g1-pro"]`; `gemini-pro-orchestrator-neon` -> `["gemini-pro-orchestrator-neon"]`; plus `"gemini-flash-worker-agy"` added when `model_enum == Some(1669)` or `(id == "gemini-hydrogen" \|\| id == "gemini-4-hydrogen")` with `"(orchestrator)"` in `requested_model`. |
| **`resolve_model_enum(u32)`** | Include all verified Antigravity 2.31.0 descriptor mappings (`342`, `1016`, `1026`, `1035`, `1071`, `1132`, `1298`, `1318–1320`, `1401–1402`, `1417–1419`, `1427`, `1437`, `1525–1528`, `1530–1533`, `1535`, `1537`, `1667–1669`) while keeping existing required mappings (`1556` -> `Gemini Helium (High)`, `1559 \| 1562` -> `Gemini Helium (XHigh)`, `1535` -> `Gemini Neon (XHigh)`, `1427` -> `Gemini Carbon (High)`, and non-colliding existing Carbon/Helium/Hydrogen/Gemini-3 IDs). |
| **Snapshot wiring** | `snapshot.rs` calls `classify_routing_with_enum(&raw.requested_model, raw.model_enum, raw.response_model.as_deref())`, automatically reclassifying cached `RawRequestRecord` entries on launch without touching `DiskIndexCache`. |

*Alternatives considered*: Adding the `regex` crate to `token-trace-core`. Rejected because `token-trace-core` currently compiles rapidly with zero regex dependencies, and the bounded grammar (`(...)` effort extraction, `orchestrator` prefix, `gemini-4-` prefix, and `d.d` digit pairs) translates into ~70 lines of deterministic, allocation-minimal Rust helper functions.

### Decision 2: Active Tab Persistence in `AppSettings` (`settings.json`)

We will move `ActiveTab` (`Overview` / `Requests`, `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]`) into `token_trace_engine::settings` (and re-export `pub use token_trace_engine::ActiveTab;` from `token_trace::state` and `token_trace`), adding `pub last_active_tab: ActiveTab` to `AppSettings` (which already carries `#[serde(default)]`).

- **Startup restoration**: `TokenTraceApp::base(...)` initializes `active_tab: settings.last_active_tab` instead of hardcoding `ActiveTab::Overview`.
- **Centralized mutation & persistence**: Add `TokenTraceApp::set_active_tab(&mut self, tab: ActiveTab)` which checks `if self.active_tab != tab || self.settings.last_active_tab != tab`, updates both fields, and calls `self.persist_settings()`. Route all tab transitions through `app.set_active_tab(...)`:
  1. Titlebar tab bar click (`topbar.rs`).
  2. Overview drill-downs that jump to `请求追踪` (`overview.rs`: error/cache-anomaly/routing-change scope buttons, model/project `"请求"` jump buttons, variant row clicks).
  3. Detail sheet `过滤父会话` (`state.rs::filter_parent_session_of`).

*Alternatives considered*: Storing `last_active_tab` as a raw `String` in `AppSettings` and mapping in `token-trace`. Rejected because typed enum `Serialize`/`Deserialize` matches `ThemeMode`, `UnitMode`, and `TimeRangePreset` in `AppSettings`, prevents invalid states, and keeps `settings.json` clean (`"last_active_tab": "Requests"` / `"Overview"`).

### Decision 3: Custom Sticky Header + Variable-Height Virtualized `cpui::List` for `请求追踪`

To achieve single-line rows on `RoutingStatus::Matched` (`~30px`), two-line rows strictly on `RoutingStatus::Variant | RoutingStatus::Mismatch` (`~46px`), and a purple `含思考` segment inside the `输出(含思考)` header while keeping `50,000+`-row virtualization, we replace `ui.table(...)` in `crates/token-trace/src/requests.rs` with a framed table container consisting of:

```mermaid
flowchart TD
    Frame["Framed Table Container (border 1px, rounded, fill)"] --> Header["Sticky Header Row (pr = COLUMN_GAP + 14px gutter)"]
    Header --> Cols["10 Sortable + Resizable Header Widgets (Role::ColumnHeader)"]
    Cols --> Sep["1px Horizontal Separator"]
    Sep --> VList["ui.list(row_count).estimated_row_height(30).h_fill().scrollbar_gutter().row_key(...)"]
    VList --> MatchedRow["Matched Row (~30px, 1 line, Role::Row)"]
    VList --> VariantRow["Variant / Mismatch Row (~46px, 2 lines in 模型 cell, Role::Row)"]
```

Key mechanics verified against `cpui 0.4.3` internals:
- **Gutter-exact horizontal alignment**: In `cpui 0.4.3`, `.scrollbar_gutter()` reserves `GUTTER = 14.0` logical pixels on the right edge of `ui.list`. By giving list rows `.px(12)` (`COLUMN_GAP = 12.0`) and `.gap(12)`, and giving the sticky header row `.pl(12).pr(12.0 + 14.0).gap(12)`, all 10 fixed and `Sizing::FILL` (`会话`) column widths resolve identically between header and body rows.
- **Accessibility & `cpui-test` parity via `cpui::Widget`**: Each sortable header cell is placed via a small struct implementing `cpui::Widget` (`ui.add(HeaderSortCell { ... }).aria_role(cpui::accesskit::Role::ColumnHeader).aria_label(col.aria_title)`), and each virtualized list row is placed via `ui.add(TraceRowWidget { ... }).aria_role(cpui::accesskit::Role::Row)`. Consequently, assistive technology and headless tests (`h.click(Role::ColumnHeader, "预估费用")`, `h.click(Role::ColumnHeader, "输出(含思考)")`, `h.all(Role::Row)`) work natively without fragile coordinate hacks.
- **Draggable column width resizing**: Persist `app.table_column_widths: Vec<f32>` (length `10`, `-1.0` sentinel for default width) plus an optional `app.active_column_resize: Option<(usize, f32, f32)>` (`(col_index, grab_pointer_x, initial_width)`). Each column renders a `7px` interactive drag handle at its right gap edge that sets `CursorIcon::ResizeHorizontal` on hover/drag, updates `table_column_widths[i] = (start_w + cur_x - grab_x).max(48.0)` while pressed (using `ui.pointer()` and the header cell's `Response::rect().w` for the `w_fill` column if resized), and resets to `-1.0` on double-click.
- **Keyboard navigation & programmatic reveal**: Track `scroll_to_selected: bool` on `TokenTraceApp` (set when `Key::Up` or `Key::Down` steps selection, or when stepping Prev/Next in the detail sheet) and invoke `ui.scroll_to_row(&list_resp, selected_idx)` so off-screen rows scroll smoothly into view. Clicking any row (including an already-selected row) selects it and opens `ui.open_dialog("request-detail")`, whereas clicking a column header or resize handle never opens the detail sheet.
- **10-Column compact visual contract**:

| # | Header Text | Default Width | Align | Single-Line Content (`Matched`) | 2nd Line (`Variant` / `Mismatch` ONLY) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | `时间` | `96px` | Start | `%m-%d %H:%M:%S` (mono, muted, tabular) | None |
| 2 | `会话` | `Fill` (`min 140px`) | Start | Inline `子代理:<type>` / `压缩` badge (if non-Primary) + truncated `session_title` | None (`项目` & Git branch removed from list) |
| 3 | `模型` | `188px` | Start | Truncated `requested_model` + `App`/`CLI` badge + optional `⇄` badge | `Variant`: `↳ <responseModel>` (accent mono); `Mismatch`: `异族返回` danger badge + `↳ <responseModel>` (danger mono) |
| 4 | `状态` | `72px` | Start | Status badge (`成功`/`错误`/`取消`) + optional `↻N` badge | None |
| 5 | `速度 / TTFT` | `116px` | End | Speed (`—` or `XX.X tok/s`, `[尾]` in warning color if `buffered_tail`) + inline muted `· <ttft>` when `ttft_ms > 0` | None |
| 6 | `未缓存输入` | `80px` | End | Compact count (tabular) | None |
| 7 | `缓存读取` | `74px` | End | Compact count (`palette.cache_read` when `> 0`, else muted) | None |
| 8 | `缓存命中率` | `108px` | End | Inline anomaly badge (`缓存清空`/`缓存骤降`/`缓存未命中`) when present + color-coded hit rate | None |
| 9 | `输出(含思考)` | `96px` | End | Header: `输出(` + purple `含思考` (`palette.thinking`) + `)`. Cell: `<out>/<think>` (`<think>` in `palette.thinking`) when `thinking_tokens > 0`, else `<out>` | None |
| 10 | `预估费用` | `68px` | End | Formatted USD (`$X.XXXX` or `—`) | None |

*Alternatives considered*: Patching or forking `cpui 0.4.3`'s `Table`. Rejected because `cpui` is an immutable crates.io dependency (`cpui = "0.4.3"` with `--locked` CI builds), and `cpui::List::estimated_row_height` is `cpui`'s first-class public primitive for variable-height `50,000+`-row virtualization.

### Decision 4: Request Detail Inspector Zero-Value Omission & Provenance `项目` Display

In `crates/token-trace/src/detail_sheet.rs`, we apply strict positive-value predicates before rendering fields or cards:

| Card (`detail_sheet.rs`) | Visibility & Zero-Omission Predicate |
| :--- | :--- |
| **Summary Card** | Always rendered for a selected request. Render `等效费用 <usd>` ONLY when `req.estimated_cost_usd.is_some_and(\|c\| c > 0.0)`; keep `省 <usd>` gated on `saved > 0.0`. |
| **`Token 精确明细` Card** | Omit entire card when `t.total_tokens() == 0`. Inside card, render `缓存命中率 <rate>` header label ONLY when `req.cache_hit_rate.is_some_and(\|r\| r > 0.0) \|\| req.cache_anomaly.is_some()`. Filter the 7 breakdown rows (`未缓存输入`, `缓存读取`, `缓存写入`, `思考链`, `可见输出`, `总输出`, `总计`) to `val > 0`. |
| **`上下文窗口占用` Card** | Add helper `category_has_positive_tokens(cat) -> bool` (`cat.tokens > 0 \|\| cat.children.iter().any(category_has_positive_tokens)`). Omit entire card when `cw.used_tokens == 0 && !cw.categories.iter().any(category_has_positive_tokens)`. Recursively skip any category node where `!category_has_positive_tokens(cat)`. |
| **`时延与吞吐量诊断` Card** | Collect active stat tiles among `首字延迟 (TTFT)` (`ttft_ms > 0`), `流式时长 (Streaming)` (`streaming_ms > 0`), `总耗时 (Total)` (`effective_duration_ms() > 0`), `Stream tok/s` (`stream_tps > 0.0`), `Whole tok/s` (`whole_tps > 0.0`), and `展示速度` (`display_tps > 0.0`). Omit entire card when zero positive tiles exist AND `!speed.buffered_tail`. |
| **`会话与工作区溯源` Card** | Always render `render_kv_copy_row(ui, "项目", &req.project_label, false, palette)` whenever `!req.project_label.trim().is_empty()`, AND independently render `render_kv_copy_row(ui, "工作区路径", ws, true, palette)` whenever `req.workspace_path.as_deref().is_some_and(\|s\| !s.trim().is_empty())` (replacing the previous mutually exclusive `if let Some(ws) ... else ...`). Also guard `API Provider` and `Service Tier` with `!s.trim().is_empty()`. |

### Decision 5: Synchronized `0.3.0` Version Bump & Packaging Test Alignment

- Update `[workspace.package].version` in `Cargo.toml` from `"0.2.0"` to `"0.3.0"` and refresh workspace entries in `Cargo.lock` via `cargo check --workspace` / `cargo test --workspace --locked`.
- Update `"version": "0.3.0"` across all 7 `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` manifests and all 6 `"optionalDependencies"` entries in `npm/app/package.json`.
- Update `README.md`'s release tag example (`v0.2.0` -> `v0.3.0`).
- Update `scripts/__tests__/packaging.test.mjs` to derive the active workspace version via `parseCargoWorkspaceVersion(path.join(REPO_ROOT, 'Cargo.toml'))` (asserting it equals `'0.3.0'` and tag `'v0.3.0'`) so all positive and negative tarball parity checks validate `0.3.0` cleanly. Leave historical `0.1.1 -> 0.2.0` self-updater fixtures in `updater.rs` and `headless_ui.rs` intact where `running_version` is explicitly mocked as `"0.1.1"`.

## Risks / Trade-offs

- **[Risk] Header and list column misalignment when vertical scrollbar is active** -> **Mitigation**: Use `.scrollbar_gutter()` on `ui.list` (which reserves a fixed `14.0px` right gutter in `cpui 0.4.3` regardless of hover state) and add the exact `14.0px` gutter offset to the sticky header row's right padding; verify column bounding rects in headless tests.
- **[Risk] Clicking a custom row container or sort header could trigger both sorting and detail-sheet opening** -> **Mitigation**: Keep header widgets outside `ui.list` in their own sticky row, and open `request-detail` strictly on list row click (`row_resp.clicked()`) or `Key::Enter` when no modal/sheet is open.
- **[Risk] Existing `headless_ui.rs` fixtures expect `gemini-4-helium-high` / `gemini-4-carbon-high` or `Role::ColumnHeader` labels** -> **Mitigation**: Preserve `Role::ColumnHeader` and `Role::Row` via `cpui::Widget` `.aria_role(...)`, update renamed column header assertions (`会话` and `输出(含思考)`), and add dedicated headless tests asserting `normal_row_rect.h < variant_row_rect.h`, purple `含思考` / thinking value rendering, tab persistence round-trip, detail zero-value omission, and always-visible `项目` in provenance.
- **[Risk] Historical `index-v1.bin` cached enum-only records before new `KNOWN_MODEL_ENUMS` entries were added** -> **Mitigation**: `routing_status` itself recomputes dynamically on every startup in `snapshot.rs` without cache invalidation; for rare raw records that previously lacked a string name and cached `"Model #<enum>"`, `normalize_model_name` can also re-resolve `"Model #<enum>"` when `raw.model_enum` is present during snapshot enrichment or users can click `重置缓存`. Re-resolving `Model #<enum>` via `resolve_model_enum` when `raw.requested_model.starts_with("Model #")` in `snapshot.rs` upgrades cached enum-only records automatically with zero cache rebuild!

## Migration Plan

1. Update `token-trace-core` (`models_norm.rs`, `pricing.rs`, `snapshot.rs`), `token-trace-engine` (`settings.rs`), and `token-trace` (`state.rs`, `topbar.rs`, `overview.rs`, `requests.rs`, `detail_sheet.rs`, `headless_ui.rs`).
2. Bump `Cargo.toml`, `Cargo.lock`, 7 `npm/*/package.json` manifests, `README.md`, and `scripts/__tests__/packaging.test.mjs` to `0.3.0`.
3. Run full offline verification: `node --test`, `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.3.0`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, and `cargo build --release --locked --bin token-trace`.
4. Complete OpenSpec pre-archive audit and archive `refine-routing-trace-ux-and-release-v0-3-0` into `openspec/specs/` **before** creating the `v0.3.0` git commit, `v0.3.0` tag, and remote push that triggers `.github/workflows/release.yml`.
