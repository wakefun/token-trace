# desktop-ui Specification

## Purpose

Defines the native Chinese-first desktop user interface, multi-harness navigation and 25-harness catalog view, global cross-filtering, Statistics Overview (`数据概览`) dashboard, virtualized Request Trace (`请求追踪`) table, slide-over Request Detail Inspector, export workflows, and actionable empty states.

## Requirements

### Requirement: Native shell, Chinese-first typography, themes, unit toggle, and settings
The desktop application SHALL render an integrated native titlebar window with `zh-CN` typography, tabular numeric alignment across all metrics and table cells, appearance theming defaulting to `跟随系统` (tracking live OS changes and deterministically falling back to `浅色` when OS appearance is undetectable) with live `跟随系统` / `浅色` / `深色` switching, a compact number unit toggle (`K/M` vs `万/亿`), and a Settings dialog for custom scan paths, software update controls, and cache reset.

#### Scenario: Default system appearance tracks live OS theme changes
- **WHEN** the application runs with the default `跟随系统` theme preference and the host OS switches between light and dark appearance
- **THEN** all native controls, KPI cards, charts, and tables immediately re-render in the matching light or dark theme palette while keeping the theme preference set to `跟随系统`

#### Scenario: Undetectable OS appearance deterministically falls back to Light theme
- **WHEN** the active theme preference is `跟随系统` and the host OS or desktop environment does not report a light or dark appearance
- **THEN** the application deterministically resolves and renders the `浅色` (Light) theme palette

#### Scenario: User switches compact number formatting and theme live
- **WHEN** the user toggles the compact unit setting from `K/M` to `万/亿` and switches the theme preference across `跟随系统`, `浅色`, and `深色` via the titlebar control or Settings dialog
- **THEN** all KPI figures, chart axes, and table summary counts immediately re-render using `万/亿` with tabular numeral alignment in the resolved active theme palette and the selected preference persists to `settings.json`

#### Scenario: User toggles automatic update checks and runs a manual update check in Settings
- **WHEN** the user opens `设置`, toggles the `自动检查更新` switch (enabled by default), and clicks `立即检查更新`
- **THEN** the `自动检查更新` preference persists to `settings.json` with backward-compatible defaults for older configuration files, the Settings sheet displays the active version (`v<version>`) and live check status (`检查中…`, `已是最新版本`, `发现新版本 vX.Y.Z`, or an actionable error message), and exposes an update action when a newer release is available

### Requirement: Multi-harness sidebar and 25-harness catalog sheet
The left sidebar SHALL display `全部 Harness` alongside detected active harnesses (`已检测 Harness`, showing `Google Antigravity` with `Desktop`/`CLI` sub-source counts and live request/token badges) and a `支持列表 (1 / 25)` modal/sheet grouping all 25 `README.md` harnesses by category without rendering 24 inactive buttons in the main sidebar.

#### Scenario: User inspects full 25-harness support catalog
- **WHEN** the user opens `支持列表 (1 / 25)` from the sidebar
- **THEN** a modal or sheet lists all 25 harnesses under `CLI 与终端 AI Harness`, `AI IDE 与桌面客户端`, and `IDE 扩展与插件 Harness`, highlighting `Google Antigravity` as active and the other 24 as planned

### Requirement: Global filter bar, live watcher status, and removable cross-filter chips
The top bar and filter bar SHALL synchronize filters across all tabs for time range (`今日`, `24小时`, `昨日`, `7天`, `30天`, `全部`), scope (`全部`, `主会话`, `子代理`, `上下文压缩`, `错误/重试`, `缓存异常`, `路由异动`), Model, Project/Workspace, and keyword search, rendering a manual Refresh button, removable Cross-Filter Chips, and a live watch pill that stays steady green (`实时监听中` / `监听中`) across background updates and shows `索引中` only on initial startup or explicit cache reset.

#### Scenario: Removing a cross-filter chip updates both Overview and Requests
- **WHEN** multiple filters are active (e.g., `7天`, model `Gemini Neon (XHigh)`, and project `token-trace`) and the user clicks remove on the model chip
- **THEN** the model constraint clears immediately while preserving `7天` and `token-trace` across both `数据概览` and `请求追踪`

#### Scenario: Live watch status pill stays steady green without flicker or layout jitter during background updates
- **WHEN** the initial analytics snapshot has been loaded with active directory watching (`实时监听中` / `监听中`) and background live-watch updates or routine manual refreshes deliver new snapshots
- **THEN** the titlebar status pill remains continuously green with unchanged label text and horizontal bounds (never flashing amber `索引中...` or `索引中 X/Y`) while updating the displayed analytics data and scan-statistics tooltip in place

#### Scenario: Initial startup and explicit cache reset display foreground indexing progress
- **WHEN** the application is performing its initial startup scan before the first snapshot arrives, or the user explicitly triggers a local index cache reset and full rebuild in Settings
- **THEN** the titlebar status pill displays amber `索引中` progress (with Empty State 1 `正在索引本地遥测数据` shown prior to the first snapshot) and transitions cleanly back to steady green `实时监听中` / `监听中` once the rebuilt snapshot is applied

### Requirement: Statistics Overview KPI cards, sparklines, and token composition bar
The `数据概览` tab SHALL display four KPI summary cards each with a 32-bucket area sparkline (`请求次数` with success/error/retry counts, `累计 Token` with input/output split and cache hit rate, `生成速度 & TTFT` with Avg/Peak `tok/s` and `P50`/`P90` TTFT, and `预估等效费用 & 缓存节省` with active session/subagent counts) plus a stacked Token Composition bar (`缓存读取`, `未缓存输入`, `思考 Token`, `可见输出`).

#### Scenario: Overview reflects exact token composition proportions
- **WHEN** the filtered dataset includes cached input, uncached input, thinking tokens, and visible response tokens
- **THEN** the stacked Token Composition bar renders four proportional segments whose sum equals `100%` of `total_tokens` without double-counting thinking tokens

### Requirement: Interactive time-series trend, 371-cell heatmap, and model health timeline
The `数据概览` tab SHALL render an interactive time-series trend chart and 371-cell daily activity heatmap supporting metric switching (`Token` / `请求` / `费用`), hover tooltips, and click-to-filter drill-down, accompanied by a 32-slice Model Health Timeline showing per-slice success, error, or idle status and success rate `%` for top active models.

#### Scenario: Hovering and clicking an activity cell drills down into that time slice
- **WHEN** the user hovers over a bucket on the trend chart or 371-cell heatmap and clicks it
- **THEN** a tooltip previews the bucket's local date/time and metrics on hover, and clicking applies a cross-filter chip scoping the view to that period

### Requirement: Model share, project usage cards, and expandable routing-variant table
The `数据概览` tab SHALL present Model Share and Project/Workspace distribution cards (with disambiguated `parent/name` labels, 28-bucket project activity micro-heatmaps, and click-to-cross-filter navigation) and a Model Statistics Breakdown Table (`模型`, `请求数`, `总 Token`, `缓存命中率`, `预估费用`, `平均 TTFT`, `平均速度`, `峰值速度`) with expandable `↳ responseModel` routing variant sub-rows.

#### Scenario: Expanding a model row reveals actual `responseModel` variant metrics
- **WHEN** a requested model row in the Model Statistics Breakdown Table has routed across multiple `responseModel` variants and the user clicks to expand it
- **THEN** indented `↳ <responseModel>` child rows appear underneath displaying each variant's exact request count, token total, cache hit rate, TTFT, and throughput

### Requirement: Virtualized Request Trace List with stable selection across live updates
The `请求追踪` tab SHALL render a virtualized, sortable, resizable `50,000+`-row list with columns `时间`, `会话` (inline scope badges, no project text), `模型` (source/`⇄` badges; 2nd line `↳ responseModel` / `异族返回` only on `Variant`/`Mismatch`), `状态` (`↻N`), `速度 / TTFT` (inline `[尾]` & TTFT), `未缓存输入`, `缓存读取`, `缓存命中率` (inline anomaly badges), `输出(含思考)` (purple `含思考` header and `<output>/<thinking>`), and `预估费用`, keeping `Matched` rows single-line with `↑`/`↓`/`Enter`/`Esc` navigation.

#### Scenario: Live background refresh preserves selected request row
- **WHEN** the user has selected a specific request row in `请求追踪` and a live file-watcher update prepends newer requests to the snapshot
- **THEN** selection remains anchored to the same request's `event_id` rather than shifting to an unrelated row at the old numeric index

#### Scenario: Ordinary requests render compact single-line rows while routing variants and mismatches expand to two lines
- **WHEN** `请求追踪` displays a `Matched` request (even when `thinking_tokens > 0`, `ttft_ms > 0`, and a cache-anomaly badge is active) alongside a `Variant` or `Mismatch` request
- **THEN** the `Matched` request renders on a single compact line without a second `responseModel` line or project sub-line, while the `Variant` or `Mismatch` request renders at a taller two-line height showing `↳ <responseModel>` (and `异族返回` on `Mismatch`) on line 2 of the `模型` cell

#### Scenario: Output column highlights thinking header and inline thinking share in purple and omits slash when thinking is zero
- **WHEN** `请求追踪` renders the `输出(含思考)` column header, a request with `output_tokens = 100` and `thinking_tokens = 80`, and a request with `output_tokens = 120` and `thinking_tokens = 0`
- **THEN** the header renders `含思考` in the purple thinking color, the first request cell renders `100/80` on a single line with `80` styled in purple and no `思` prefix, and the second request cell renders `120` alone without `/` or a zero thinking count

### Requirement: Slide-over Request Detail Inspector token, context, and timing forensics
Selecting a request (via click or `Enter`) SHALL open a right-side slide-over detail sheet displaying Summary metadata, exact comma-formatted Token Breakdown (`未缓存输入`, `缓存读取`, `缓存写入`, `思考链`, `可见输出`, `总输出`, `总计`) with a visual bar, Context Window usage (`Used / Max` and category tree), and Timing forensics (`TTFT`, `Streaming`, `Total`, `Stream tok/s`, `Whole tok/s`, `展示速度`, and `Buffered Tail Flush` indicator), omitting all zero or unreported metric fields, categories, and empty cards.

#### Scenario: Detail sheet exposes exact unrounded tokens and buffered-tail timing
- **WHEN** the user selects a request row whose generation triggered the buffered-tail guard with positive token, context window, and timing metrics
- **THEN** the right-side detail sheet opens showing exact comma-separated raw token counts, context window utilization, both `Stream tok/s` and `Whole tok/s`, and the `Buffered Tail Flush` indicator

#### Scenario: Zero-value cost, token rows, context categories, timing tiles, and empty cards are omitted
- **WHEN** the user inspects a request with `$0.00` or unknown cost, `cache_write = 0`, `thinking_tokens = 0`, a zero-token context category alongside positive categories, and `ttft_ms = Some(0)` (or inspects an aborted zero-token, untimed request)
- **THEN** `等效费用`, `缓存写入`, `思考链`, the zero-token context category, and `首字延迟 (TTFT)` are omitted while positive sibling metrics remain visible (and completely zero-token or untimed cards are hidden altogether)

### Requirement: Slide-over Request Detail Inspector diagnostics, provenance, and navigation
The slide-over Request Detail Inspector SHALL display routing classification details, cache-anomaly diagnostic explanations, error and retry error messages, session and workspace provenance (`会话标题`, `Conversation ID` with Copy, `Request Event ID` with Copy, `Subagent Type` with one-click `过滤父会话`, `项目` whenever `project_label` is non-empty, `工作区路径` with Copy whenever `workspace_path` is present, `Git 分支` when present, `来源文件` with Copy), and `上一条`/`下一条` request stepping controls.

#### Scenario: User jumps from subagent request detail to parent conversation filter
- **WHEN** the user inspects a subagent request in the slide-over detail sheet and clicks `过滤父会话`
- **THEN** the active filter updates to show the parent cascade/conversation and its associated requests

#### Scenario: Provenance card displays both Project and Workspace Path whenever both are available
- **WHEN** the user inspects a request that has both a non-empty `project_label` (e.g., `work/token-trace`) and a `workspace_path` (e.g., `E:\work\token-trace`)
- **THEN** `会话与工作区溯源` renders both the `项目` row and the copyable `工作区路径` row instead of hiding `项目`

### Requirement: Filtered CSV and JSON request export
The application SHALL allow exporting the currently filtered and sorted request dataset to UTF-8 CSV or JSON files containing full raw token fields, timing durations, throughput, cache hit rate and anomaly tags, model routing fields, cost estimates, session/subagent IDs, and workspace provenance.

#### Scenario: Exporting filtered slice writes matching records only
- **WHEN** active filters narrow the dataset to `42` requests and the user exports to CSV or JSON
- **THEN** the written export file contains exactly those `42` filtered requests in the active sort order with exact unrounded numeric fields

### Requirement: Four distinct empty and loading states
The UI MUST distinguish and render four dedicated non-blank states with direct recovery actions: (1) initial background indexing progress, (2) active Harness not detected with a custom scan path action, (3) zero requests in the selected time range with one-click `30天` / `全部` buttons, and (4) zero matches for active filters with a one-click `重置筛选` action.

#### Scenario: Empty today window offers one-click expansion when historical data exists
- **WHEN** local Antigravity history contains older requests but zero requests fall within `今日`
- **THEN** the view displays the empty time-range state with one-click buttons to switch to `30天` or `全部` rather than claiming no harness is installed

### Requirement: Canonical orbital brand assets and platform application icons
The repository SHALL store the canonical orbital brand artwork under `assets/icon.svg`, `assets/icon.png`, and multi-resolution `assets/icon.ico` without stray logo files at the repository root, render the orbital brand mark in both the native OS window icon and the integrated titlebar header, and embed the multi-size icon resource into compiled Windows `.exe` binaries during locked release builds.

#### Scenario: Canonical icon assets replace repository-root artwork
- **WHEN** the repository asset layout is inspected
- **THEN** `assets/icon.svg`, `assets/icon.png`, and multi-resolution `assets/icon.ico` exist at their canonical paths and no stray `token-trace-orbit.*` logo files remain at the repository root

#### Scenario: Native window and integrated titlebar display the orbital brand icon
- **WHEN** the desktop application launches
- **THEN** the native OS window icon and the integrated titlebar brand mark both render the orbital Token Trace icon with accessible label `Token Trace` instead of a placeholder graphic

#### Scenario: Locked Windows release binary embeds multi-size PE icon resources
- **WHEN** `token-trace` is compiled for Windows with `--release --locked`
- **THEN** the resulting `token-trace.exe` embeds standard Win32 group-icon and icon resources matching `assets/icon.ico` without modifying `Cargo.lock` or affecting macOS and Linux target builds

### Requirement: Non-intrusive integrated titlebar update notification capsule
When a newer stable application version is detected, the integrated titlebar SHALL display a compact, clickable Chinese update notification capsule (such as `有新版本 vX.Y.Z`) without opening an unsolicited modal dialog, and MUST keep all titlebar controls including `设置` strictly within the window bounds down to the `1024×680` minimum window size.

#### Scenario: Available update renders non-intrusive titlebar capsule without unsolicited modal
- **WHEN** an automatic or manual update check resolves a remote version newer than the running version
- **THEN** a clickable update notification capsule displaying the new version appears in the integrated titlebar while the active workspace remains interactive and no modal dialog opens automatically

#### Scenario: Titlebar update capsule fits strictly within 1024x680 minimum window width
- **WHEN** the window is sized at the `1024×680` minimum viewport while an update notification capsule is visible in the integrated titlebar
- **THEN** the update capsule, theme switcher, and `设置` button all remain completely inside the `1024px` horizontal boundary (`x + w <= 1024.0`) and remain clickable

### Requirement: Interactive click-to-download update progress and restart dialog
Clicking the titlebar update capsule or the Settings update trigger SHALL open an update dialog displaying the current and available versions, starting the `.tgz` download only upon explicit user action, rendering real-time download progress and `SHA-512` verification status, offering retry actions on failure, and triggering hot-swap restart into the updated version.

#### Scenario: Clicking update capsule opens dialog and awaits user download confirmation
- **WHEN** an update is available and the user clicks the titlebar update capsule or the Settings update trigger
- **THEN** the update dialog opens showing the running version and target version with an explicit `下载并重启更新` confirmation button and zero bytes of the `.tgz` archive downloaded yet

#### Scenario: Confirmed update displays real-time download progress, verification state, and restart completion
- **WHEN** the user clicks `下载并重启更新` in the update dialog
- **THEN** the dialog displays a live progress bar with downloaded byte counts, transitions through `SHA-512` integrity verification and staging feedback, executes the platform hot-swap (or desktop install fallback), launches the updated application, and closes the current process

#### Scenario: Download or integrity failure displays actionable error and retry option
- **WHEN** `.tgz` downloading, `SHA-512` verification, or payload staging fails after user confirmation
- **THEN** the update dialog displays a clear Chinese error summary without terminating the running application and allows the user to retry or dismiss the dialog

### Requirement: Persistent last active tab across restarts
The desktop application SHALL persist the user's last active top-level workspace tab (`数据概览` vs `请求追踪`) in `settings.json` (defaulting to `数据概览` when `settings.json` is absent or omits the field) and automatically restore that tab on next launch, updating `settings.json` whenever the user switches tabs in the titlebar or navigates into `请求追踪` via an interactive drill-down action.

#### Scenario: Selected workspace tab persists and restores on next launch
- **WHEN** the user switches from `数据概览` to `请求追踪` (via the titlebar tab bar or an overview/detail drill-down) and relaunches the application reading the same `settings.json`
- **THEN** `settings.json` records `请求追踪` (`Requests`) as the last active tab and the new application session opens directly on `请求追踪`

#### Scenario: Legacy settings.json without tab field defaults cleanly to Statistics Overview
- **WHEN** the application loads a `settings.json` created by an earlier version that omits `last_active_tab`
- **THEN** deserialization succeeds without resetting other saved preferences and the initial workspace tab defaults to `数据概览`
