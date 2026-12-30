# desktop-ui Specification

## Purpose

Defines the native Chinese-first desktop user interface, multi-harness navigation and 25-harness catalog view, global cross-filtering, Statistics Overview (`数据概览`) dashboard, virtualized Request Trace (`请求追踪`) table, slide-over Request Detail Inspector, export workflows, and actionable empty states.

## Requirements

### Requirement: Native shell, Chinese-first typography, themes, unit toggle, and settings
The desktop application SHALL render an integrated native titlebar window with cross-platform `zh-CN` UI and tabular monospace font stacks across Windows, macOS, and Linux, appearance theming defaulting to `跟随系统` (tracking live OS changes and falling back to `浅色` when undetectable) with live `跟随系统` / `浅色` / `深色` switching, a compact unit toggle (`K/M` vs `万/亿`), and an orbital Settings drawer for table density, layout reset, custom scan paths, updates, and cache reset.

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

#### Scenario: Cross-platform CJK and tabular monospace font stacks resolve cleanly on macOS, Windows, and Linux
- **WHEN** the application initializes its font configuration on macOS, Windows, or Linux
- **THEN** the UI and monospace font stacks include platform-native Latin, `zh-CN` CJK, and slashed-zero tabular monospace font families for all three operating systems without missing glyphs or misaligned numeric columns

#### Scenario: User adjusts Request Trace density and resets window and column layout in Settings
- **WHEN** the user opens `设置`, switches `请求列表密度` between `紧凑` and `舒适`, and clicks `重置窗口与列宽布局`
- **THEN** the selected density updates `请求追踪` immediately and persists to `settings.json`, and clicking `重置窗口与列宽布局` clears saved window geometry and custom Request Trace column widths back to their defaults in `settings.json`

### Requirement: Multi-harness sidebar and 25-harness catalog sheet
The left sidebar SHALL display `全部 Harness`, detected active harnesses (`已检测 Harness`, showing `Google Antigravity` with `Desktop`/`CLI` sub-source counts), and a `支持列表 (1 / 25)` trigger (opening a 25-harness catalog drawer with status capsules and instant keyword search) without rendering 24 inactive buttons, and SHALL support animated collapsing to a compact icon rail via a Chinese-tooltipped toggle or `⌘B`/`Ctrl+B` persisted to `settings.json`.

#### Scenario: User inspects full 25-harness support catalog
- **WHEN** the user opens `支持列表 (1 / 25)` from the sidebar
- **THEN** a modal or sheet lists all 25 harnesses under `CLI 与终端 AI Harness`, `AI IDE 与桌面客户端`, and `IDE 扩展与插件 Harness`, highlighting `Google Antigravity` as active and the other 24 as planned

#### Scenario: User collapses and expands sidebar via button or shortcut and persists preference
- **WHEN** the user activates the sidebar collapse toggle or presses `⌘B` (macOS) / `Ctrl+B` (Windows and Linux)
- **THEN** the sidebar transitions smoothly between its expanded navigation width and a compact icon rail, persists `sidebar_collapsed` to `settings.json`, and restores that collapsed or expanded state on subsequent launches

#### Scenario: Collapsed sidebar rail keeps navigation sources and support catalog accessible
- **WHEN** the sidebar is in its collapsed icon-rail state
- **THEN** `全部 Harness`, detected active harnesses (and their sub-sources), the `支持列表 (1 / 25)` trigger, and the expand control remain keyboard- and pointer-accessible with descriptive Chinese tooltips

#### Scenario: User filters 25-harness catalog in real time with instant keyword search
- **WHEN** the user opens `支持列表 (1 / 25)` and types a keyword (matching a harness name, vendor, CLI/IDE host, or path/description) into the catalog search input, then clears the query
- **THEN** the catalog drawer filters matching harnesses in real time while hiding non-matching entries, and clearing the query restores all 25 harnesses grouped under `CLI 与终端 AI Harness`, `AI IDE 与桌面客户端`, and `IDE 扩展与插件 Harness`

### Requirement: Global filter bar, live watcher status, and removable cross-filter chips
The top bar and filter bar SHALL synchronize filters across all tabs for time range (`今日`, `24小时`, `昨日`, `7天`, `30天`, `全部`), scope (`全部`, `主会话`, `子代理`, `上下文压缩`, `错误/重试`, `缓存异常`, `路由异动`, `尾部刷出`), Model, Project/Workspace, and keyword search, rendering a manual Refresh button, removable Cross-Filter Chips, and a live watch pill that stays steady green (`实时监听中` / `监听中`) across background updates and shows `索引中` only on initial startup or explicit cache reset.

#### Scenario: Removing a cross-filter chip updates both Overview and Requests
- **WHEN** multiple filters are active (e.g., `7天`, model `Gemini Neon (XHigh)`, and project `token-trace`) and the user clicks remove on the model chip
- **THEN** the model constraint clears immediately while preserving `7天` and `token-trace` across both `数据概览` and `请求追踪`

#### Scenario: Live watch status pill stays steady green without flicker or layout jitter during background updates
- **WHEN** the initial analytics snapshot has been loaded with active directory watching (`实时监听中` / `监听中`) and background live-watch updates or routine manual refreshes deliver new snapshots
- **THEN** the titlebar status pill remains continuously green with unchanged label text and horizontal bounds (never flashing amber `索引中...` or `索引中 X/Y`) while updating the displayed analytics data and scan-statistics tooltip in place

#### Scenario: Initial startup and explicit cache reset display foreground indexing progress
- **WHEN** the application is performing its initial startup scan before the first snapshot arrives, or the user explicitly triggers a local index cache reset and full rebuild in Settings
- **THEN** the titlebar status pill displays amber `索引中` progress (with Empty State 1 `正在索引本地遥测数据` shown prior to the first snapshot) and transitions cleanly back to steady green `实时监听中` / `监听中` once the rebuilt snapshot is applied

#### Scenario: Selecting Buffered-Tail scope filters buffered-tail requests with removable chip
- **WHEN** the user filters by `尾部刷出` from the global filter bar, Command Palette, or `数据概览` diagnostic pulse bar
- **THEN** both `数据概览` and `请求追踪` scope immediately to requests flagged with buffered-tail generation and display a removable `范围: 尾部刷出` cross-filter chip

### Requirement: Statistics Overview KPI cards, sparklines, and token composition bar
The `数据概览` tab SHALL display four orbital-accented KPI cards each with an interactive 32-bucket sparkline (`请求次数` with success/error/retry counts, `累计 Token` with input/output split and cache hit rate, `生成速度 & TTFT` with Avg/Peak `tok/s` and `P50`/`P90` TTFT, and `预估等效费用 & 缓存节省` with active session/subagent counts) plus a hover-interactive stacked Token Composition bar (`缓存读取`, `未缓存输入`, `思考 Token`, `可见输出`).

#### Scenario: Overview reflects exact token composition proportions
- **WHEN** the filtered dataset includes cached input, uncached input, thinking tokens, and visible response tokens
- **THEN** the stacked Token Composition bar renders four proportional segments whose sum equals `100%` of `total_tokens` without double-counting thinking tokens

#### Scenario: Hovering a KPI 32-bucket sparkline previews bucket metrics without layout shift
- **WHEN** the user moves the pointer across any of the four KPI 32-bucket sparklines
- **THEN** the sparkline highlights the hovered bucket with a tracking marker and displays that slice's formatted metric value and local time window without shifting card height or surrounding layout

#### Scenario: Hovering a Token Composition segment or legend item highlights share and exact counts
- **WHEN** the user hovers over a segment of the stacked Token Composition bar or its corresponding legend item (`缓存读取`, `未缓存输入`, `思考 Token`, or `可见输出`)
- **THEN** the active segment highlights smoothly (settling immediately when zero-motion is active) and a detail readout displays the segment's exact comma-separated token count, compact unit value, and percentage share of `total_tokens`

### Requirement: Interactive time-series trend, 371-cell heatmap, and model health timeline
The `数据概览` tab SHALL render an interactive trend chart (with moving-average curve, peak marker, and crosshair tooltips) and 371-cell activity heatmap (with active-days, streak, and peak-day vitals plus 5-step legend) supporting `Token` / `请求` / `费用` switching and click drill-down, alongside an interactive 32-slice Model Health Timeline supporting slice hover tooltips and model/time-slice click filtering.

#### Scenario: Hovering and clicking an activity cell drills down into that time slice
- **WHEN** the user hovers over a bucket on the trend chart or 371-cell heatmap and clicks it
- **THEN** a tooltip previews the bucket's local date/time and metrics on hover, and clicking applies a cross-filter chip scoping the view to that period

#### Scenario: Trend chart renders moving average overlay, peak marker, and multi-metric hover readout
- **WHEN** `数据概览` renders a multi-bucket time-series trend chart and the user hovers a bucket
- **THEN** the chart renders gradient bars overlaid with a smooth moving-average curve and a peak-bucket marker, while hovering draws a vertical crosshair and multi-metric tooltip showing local period, exact metric values, share of window total/peak, and a click-to-drill-down hint

#### Scenario: Daily activity heatmap header displays active days, streak, and peak day vitals
- **WHEN** `数据概览` renders the 371-cell local daily activity heatmap
- **THEN** the heatmap header displays computed `活跃天数`, `连续活跃` (current and max streak), and `单日峰值` summary metrics alongside the 5-step `少 → 多` intensity legend, and highlights hovered or selected day cells with a crisp ring

#### Scenario: Hovering and clicking the 32-slice Model Health Timeline inspects slices and applies dual filters
- **WHEN** the user hovers a slice on a model's 32-slice health timeline, clicks a model label, or clicks a specific slice
- **THEN** hovering displays a tooltip with that slice's local time range, request count, success/error counts, and slice success rate `%`; clicking the model label filters by that model; and clicking a slice applies both that model filter and that slice's time-window cross-filter

### Requirement: Model share, project usage cards, and expandable routing-variant table
The `数据概览` tab SHALL present Model Share and Project/Workspace cards (with `parent/name` labels, proportion micro-bars, hoverable 28-bucket project micro-heatmaps, and cross-filter navigation) and a Model Statistics Breakdown Table (`模型`, `请求数`, `总 Token`, `缓存命中率`, `预估费用`, `平均 TTFT`, `平均速度`, `峰值速度`) with inline share/cache micro-bars, variant expand badges, and tree-guided `↳ responseModel` sub-rows.

#### Scenario: Expanding a model row reveals actual `responseModel` variant metrics
- **WHEN** a requested model row in the Model Statistics Breakdown Table has routed across multiple `responseModel` variants and the user clicks to expand it
- **THEN** indented `↳ <responseModel>` child rows appear underneath displaying each variant's exact request count, token total, cache hit rate, TTFT, and throughput

#### Scenario: Hovering a 28-bucket project micro-heatmap previews slice activity
- **WHEN** the user hovers over a bucket in a project row's 28-bucket activity micro-heatmap
- **THEN** the hovered bucket highlights and displays a tooltip with that slice's local time window and token activity while preserving click-to-cross-filter navigation on the project row

#### Scenario: Breakdown table renders inline micro-bars, variant expand pill, and tree-guided child rows
- **WHEN** the Model Statistics Breakdown Table renders models with routing variants and the user expands a multi-variant row
- **THEN** parent rows display inline proportion/cache micro-bars and a variant-count expand/collapse pill badge, and expanded `↳ <responseModel>` child rows render with an accented tree guide line and click-to-filter navigation into `请求追踪`

### Requirement: Virtualized Request Trace List with stable selection across live updates
The `请求追踪` tab SHALL render a virtualized, sortable, resizable `50,000+`-row 10-column list (`时间`, `会话`, `模型`, `状态`, `速度 / TTFT`, `未缓存输入`, `缓存读取`, `缓存命中率` with anomaly badges and `2px` micro-bar, `输出(含思考)` with purple `含思考`/`<output>/<thinking>` and `2px` micro-bar, and `预估费用`), keeping `Matched` rows single-line (`2` lines only on `Variant`/`Mismatch`) with an orbital selection bar, native right-click context menu, and `↑`/`↓`/`Enter`/`Esc` navigation.

#### Scenario: Live background refresh preserves selected request row
- **WHEN** the user has selected a specific request row in `请求追踪` and a live file-watcher update prepends newer requests to the snapshot
- **THEN** selection remains anchored to the same request's `event_id` rather than shifting to an unrelated row at the old numeric index

#### Scenario: Ordinary requests render compact single-line rows while routing variants and mismatches expand to two lines
- **WHEN** `请求追踪` displays a `Matched` request (even when `thinking_tokens > 0`, `ttft_ms > 0`, and a cache-anomaly badge is active) alongside a `Variant` or `Mismatch` request
- **THEN** the `Matched` request renders on a single compact line without a second `responseModel` line or project sub-line, while the `Variant` or `Mismatch` request renders at a taller two-line height showing `↳ <responseModel>` (and `异族返回` on `Mismatch`) on line 2 of the `模型` cell

#### Scenario: Output column highlights thinking header and inline thinking share in purple and omits slash when thinking is zero
- **WHEN** `请求追踪` renders the `输出(含思考)` column header, a request with `output_tokens = 100` and `thinking_tokens = 80`, and a request with `output_tokens = 120` and `thinking_tokens = 0`
- **THEN** the header renders `含思考` in the purple thinking color, the first request cell renders `100/80` on a single line with `80` styled in purple and no `思` prefix, and the second request cell renders `120` alone without `/` or a zero thinking count

#### Scenario: Cache hit rate and output cells render inline single-line micro-bars without increasing Matched row height
- **WHEN** `请求追踪` renders rows with reported `cache_hit_rate` and positive `output_tokens` (with and without `thinking_tokens > 0`) alongside rows without reported cache rate or output
- **THEN** `缓存命中率` and `输出(含思考)` render `2px` inline bottom micro-bars (highlighting thinking share in purple when `thinking_tokens > 0`) inside the existing cell bounds while keeping all `Matched` rows at uniform single-line height (`matched_h < variant_h`)

#### Scenario: Right-clicking a request row opens forensic context menu actions
- **WHEN** the user secondary-clicks (right-clicks) a request row in `请求追踪`
- **THEN** a native Chinese context menu opens offering `查看请求详情`, `仅看此会话`, `过滤父会话` (shown when the request belongs to a subagent or has a parent conversation), `按此模型筛选`, `复制 Event ID`, and `复制完整 JSON`, and choosing an action executes it immediately

### Requirement: Slide-over Request Detail Inspector token, context, and timing forensics
Selecting a request SHALL open a right-side slide-over detail sheet displaying Summary metadata, exact comma-formatted Token Breakdown (`未缓存输入`, `缓存读取`, `缓存写入`, `思考链`, `可见输出`, `总输出`, `总计`) with a visual bar, Context Window usage (`Used / Max` and category tree with proportional micro-bars), and Timing forensics (proportional `TTFT` vs `Streaming` Timing Waterfall, `Stream`/`Whole`/`展示速度`, and `Buffered Tail Flush` indicator), omitting all zero or unreported fields, categories, and empty cards.

#### Scenario: Detail sheet exposes exact unrounded tokens and buffered-tail timing
- **WHEN** the user selects a request row whose generation triggered the buffered-tail guard with positive token, context window, and timing metrics
- **THEN** the right-side detail sheet opens showing exact comma-separated raw token counts, context window utilization, both `Stream tok/s` and `Whole tok/s`, and the `Buffered Tail Flush` indicator

#### Scenario: Zero-value cost, token rows, context categories, timing tiles, and empty cards are omitted
- **WHEN** the user inspects a request with `$0.00` or unknown cost, `cache_write = 0`, `thinking_tokens = 0`, a zero-token context category alongside positive categories, and `ttft_ms = Some(0)` (or inspects an aborted zero-token, untimed request)
- **THEN** `等效费用`, `缓存写入`, `思考链`, the zero-token context category, and `首字延迟 (TTFT)` are omitted while positive sibling metrics remain visible (and completely zero-token or untimed cards are hidden altogether)

#### Scenario: Timing waterfall visualizes proportional TTFT and Streaming phases with buffered-tail terminal highlight and hover details
- **WHEN** the user inspects a request with positive timing metrics in `时延与吞吐量诊断` and hovers over the Timing Waterfall bar
- **THEN** the Timing Waterfall proportionally renders `TTFT` (`首字等待`) and `Streaming` (`流式生成`) across total duration, highlights an amber terminal `尾部刷出` (`Buffered Tail Flush`) marker when `buffered_tail` is true, and displays a segment detail tooltip on hover

#### Scenario: Context window card renders proportional micro-bars for positive categories while omitting zero categories
- **WHEN** the user inspects a request reporting Context Window usage with both positive-token and zero-token categories
- **THEN** `上下文窗口占用 (Context Window)` renders an overall utilization micro-bar and proportional micro-bars for every positive-token category while omitting all zero-token categories

### Requirement: Slide-over Request Detail Inspector diagnostics, provenance, and navigation
The slide-over Request Detail Inspector SHALL display routing, cache-anomaly, and error/retry diagnostics, session and workspace provenance (`会话标题`, copyable `Conversation ID` and `Request Event ID`, `Subagent Type` with `过滤父会话`, `项目` when non-empty, copyable `工作区路径` when present, `Git 分支` when present, copyable `来源文件`), and `上一条`/`下一条` stepping controls with `[` and `]` shortcut hints and keyboard stepping.

#### Scenario: User jumps from subagent request detail to parent conversation filter
- **WHEN** the user inspects a subagent request in the slide-over detail sheet and clicks `过滤父会话`
- **THEN** the active filter updates to show the parent cascade/conversation and its associated requests

#### Scenario: Provenance card displays both Project and Workspace Path whenever both are available
- **WHEN** the user inspects a request that has both a non-empty `project_label` (e.g., `work/token-trace`) and a `workspace_path` (e.g., `E:\work\token-trace`)
- **THEN** `会话与工作区溯源` renders both the `项目` row and the copyable `工作区路径` row instead of hiding `项目`

#### Scenario: Bracket keyboard shortcuts step previous and next requests while Detail Inspector is open
- **WHEN** the Request Detail Inspector sheet is open without a focused text input or higher modal dialog and the user presses `]` or `[`
- **THEN** pressing `]` steps selection to `下一条` and pressing `[` steps selection to `上一条` (clamped at list boundaries and keeping the underlying virtualized table selection synchronized)

### Requirement: Filtered CSV and JSON request export
The application SHALL allow exporting the currently filtered and sorted request dataset to UTF-8 CSV or JSON files containing full raw token fields, timing durations, throughput, cache hit rate and anomaly tags, model routing fields, cost estimates, session/subagent IDs, and workspace provenance.

#### Scenario: Exporting filtered slice writes matching records only
- **WHEN** active filters narrow the dataset to `42` requests and the user exports to CSV or JSON
- **THEN** the written export file contains exactly those `42` filtered requests in the active sort order with exact unrounded numeric fields

### Requirement: Four distinct empty and loading states
The UI MUST distinguish and render four dedicated non-blank states on centered orbital telemetry hero cards with custom canvas radar/ring artwork and direct recovery actions: (1) initial background indexing progress, (2) active Harness not detected with a custom scan path action, (3) zero requests in the selected time range with one-click `30天` / `全部` buttons, and (4) zero matches for active filters with a one-click `重置筛选` action.

#### Scenario: Empty today window offers one-click expansion when historical data exists
- **WHEN** local Antigravity history contains older requests but zero requests fall within `今日`
- **THEN** the view displays the empty time-range state with one-click buttons to switch to `30天` or `全部` rather than claiming no harness is installed

#### Scenario: All four empty and loading states render orbital radar hero surfaces with zero-motion idle settle
- **WHEN** any of the four empty or indexing states renders in light or dark theme (including zero-motion headless mode)
- **THEN** the state displays a centered orbital telemetry hero surface with canvas radar ring artwork and its primary recovery controls without requesting continuous idle repaints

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

### Requirement: Spacious default window geometry, work-area clamping, and persistence
The desktop application SHALL launch at a default window size of `1540×920` logical pixels (with a `1024×680` minimum size) when no window geometry is saved, persist user-resized `window_width`, `window_height`, and `window_maximized` states to `settings.json` only when changed, and clamp restored dimensions to the active monitor work area and minimum bounds.

#### Scenario: Fresh launch or legacy settings opens at 1540x920 default geometry
- **WHEN** the application starts with no existing `settings.json` or with a legacy `settings.json` that omits `window_width`, `window_height`, `window_maximized`, and `sidebar_collapsed`
- **THEN** deserialization succeeds preserving all existing preferences, the sidebar defaults to expanded, and the main window opens unmaximized at `1540×920` logical pixels (clamped to the active monitor work area if smaller)

#### Scenario: Resized and maximized window state persists on change and clamps to monitor work area
- **WHEN** the user resizes or maximizes the main window and later relaunches the application (including on a smaller display work area)
- **THEN** `settings.json` writes updates only when window dimensions or maximized state actually change, restores the saved size or maximized state on relaunch, and clamps oversized or undersized dimensions safely within `[1024, work_area.width]` and `[680, work_area.height]`

### Requirement: Unclipped 10-column Request Trace default layout and synchronized horizontal scroll fallback
The `请求追踪` table SHALL size its 10 columns and inter-column gaps so all 10 headers and data cells fit completely within the `1540×920` default window without horizontal clipping even when the sidebar is expanded, and SHALL provide synchronized header-and-body horizontal scrolling whenever the available table viewport is narrower than total column width while preserving `50,000+`-row vertical virtualization.

#### Scenario: All 10 Request Trace columns fit unclipped at 1540x920 with expanded sidebar
- **WHEN** the application renders `请求追踪` at the `1540×920` default window size with the sidebar expanded and default column widths
- **THEN** all 10 column headers and row cells from `时间` through right-aligned `预估费用` lie strictly inside the visible table viewport with zero horizontal clipping and without requiring horizontal scrolling, while `速度 / TTFT` displays buffered-tail throughput plus TTFT (`[尾] · <ttft>`) without truncation

#### Scenario: Narrow viewport or widened columns scroll header and virtualized rows horizontally in lockstep
- **WHEN** the window is narrowed (down to `1024×680`) or columns are dragged wider so total column width exceeds the table viewport, and the user scrolls horizontally
- **THEN** the sticky 10-column header and the virtualized data rows pan horizontally in exact pixel alignment to reveal rightmost columns including `输出(含思考)` and `预估费用`, while vertical scrolling across `50,000+` variable-height rows remains virtualized

### Requirement: Adaptive global filter bar search usability across narrow viewports
The global filter bar SHALL adapt its control layout based on available workspace width so that time range presets, scope, model, project filters, and the keyword search input all remain visible and interactive down to the `1024×680` minimum window size, keeping the keyword search input at least `140px` wide at all times.

#### Scenario: Keyword search input retains at least 140px width at 1024x680 minimum window size
- **WHEN** the window is resized to the `1024×680` minimum dimensions with the sidebar expanded
- **THEN** the global filter bar adapts cleanly (via responsive control sizing or multi-row wrapping) so the keyword search input renders with width `>= 140px` and remains focusable via click or `⌘F`/`Ctrl+F`

### Requirement: Global Command Palette and workspace keyboard shortcuts
The desktop application SHALL provide a global Command Palette opened via `⌘K` / `Ctrl+K` or a compact titlebar trigger (fitting strictly within `1024×680` alongside an active update capsule), supporting instant fuzzy search and keyboard execution (`↑`, `↓`, `Enter`, `Esc`) of workspace, table-density, and column-reset commands, alongside global tab shortcuts (`⌘1`/`⌘2` or `Ctrl+1`/`Ctrl+2`, and plain `1`/`2` when no text input or modal is focused).

#### Scenario: User searches and executes workspace actions from the Command Palette
- **WHEN** the user presses `⌘K` / `Ctrl+K` or clicks the titlebar Command Palette trigger, types a fuzzy query (such as a tab name, time preset, model, project, theme, unit, or settings action), navigates with `↑`/`↓`, and presses `Enter`
- **THEN** the Command Palette modal filters matching Chinese commands in real time, executes the highlighted action immediately on `Enter`, closes the palette, and updates the active workspace state (while `Esc` dismisses the palette without side effects)

#### Scenario: Titlebar Command Palette trigger preserves 1024x680 bounds alongside update notification capsule
- **WHEN** the window is at the `1024×680` minimum size while an update notification capsule (`有新版本 vX.Y.Z`) is visible in the integrated titlebar
- **THEN** the brand logo, tabs, Command Palette trigger, update capsule, theme switcher, and `设置` button all remain completely within the `1024px` horizontal window boundary (`x + w <= 1024.0`) and remain clickable

#### Scenario: Quick tab shortcuts ignore plain digits while typing in text inputs
- **WHEN** the user presses `1` or `2` while no text input or modal dialog has focus, versus while typing inside the filter search input or Command Palette search box
- **THEN** pressing `1` or `2` outside text inputs switches between `数据概览` and `请求追踪` (persisting `last_active_tab`), whereas typing `1` or `2` inside a focused text input inserts characters into the query without switching tabs

#### Scenario: Command Palette executes Request Trace density switching and column width reset
- **WHEN** the user opens the Command Palette and executes `表格密度：舒适`, `表格密度：紧凑`, or `重置请求列表列宽`
- **THEN** the Request Trace table density or column widths update immediately and persist the updated layout state to `settings.json`

### Requirement: Orbital Telemetry visual hierarchy and accessible interactive controls
The desktop UI SHALL apply layered light (`瓷白实验室`) and dark (`深空星轨遥测`) surface tokens with orbital accent highlights across shell chrome and reusable telemetry components, and SHALL expose accessible roles, labels, pointer hover cursors, and Chinese tooltips on all icon-only interactive controls while honoring zero-motion test configurations (`motion == 0.0`) with zero idle CPU redraws.

#### Scenario: Icon-only controls and custom shell components expose accessible Chinese metadata and settle to idle
- **WHEN** the desktop shell renders in light or dark theme (including headless zero-motion mode) and the user hovers or focuses icon-only buttons and custom telemetry controls
- **THEN** every icon-only button provides a non-empty Chinese tooltip and accessible label without debug assertion failures, interactive targets indicate clickability, and animations snap cleanly when `motion == 0.0` without requesting continuous idle repaints

### Requirement: Actionable Telemetry Anomaly Pulse diagnostic bar
The `数据概览` tab SHALL display a live diagnostic pulse bar summarizing actionable anomalies in the active filtered dataset—Errors/Retries (`错误/重试`), Cache Anomalies (`缓存异常`), Routing Changes (`路由异动`), and non-zero Buffered-Tail Flushes (`尾部刷出`)—as clickable capsules that jump directly into `请求追踪` scoped to the corresponding filter while persisting `last_active_tab`, or displaying a steady green health badge (`遥测链路健康 · 无异常告警`) when all anomaly counts are zero.

#### Scenario: Clicking an anomaly diagnostic capsule jumps to Request Trace with matching scope filter
- **WHEN** the active filtered dataset contains one or more errors/retries, cache anomalies, routing changes, or buffered-tail flushes and the user clicks the corresponding diagnostic capsule in the pulse bar
- **THEN** the workspace switches immediately to `请求追踪`, applies the matching scope filter (`错误/重试`, `缓存异常`, `路由异动`, or `尾部刷出`) with a removable cross-filter chip, and persists `请求追踪` as `last_active_tab` in `settings.json`

#### Scenario: Zero-anomaly slice displays calm green steady-health badge
- **WHEN** all four anomaly counts (`错误/重试`, `缓存异常`, `路由异动`, and `尾部刷出`) in the active filtered dataset are zero
- **THEN** the diagnostic pulse bar renders the steady green health badge `遥测链路健康 · 无异常告警` without displaying zero-count warning buttons

### Requirement: Request Trace workbench toolbar, persisted row density, and persisted column widths
The `请求追踪` tab SHALL display an orbital workbench toolbar summarizing live filtered slice metrics (`请求数`, `累计 Token`, `命中率`, `预估费用`) alongside a persisted row density toggle (`紧凑` vs `舒适`, defaulting to `紧凑`) and a `重置列宽` action, and SHALL persist user-resized column widths to `settings.json` with safe bounds sanitization and backward-compatible defaults while preserving single-line `Matched` rows (`matched_h < variant_h`) and unclipped 10-column default fit at `1540×920`.

#### Scenario: User toggles Compact and Comfortable row density with single-line Matched invariant and persistence
- **WHEN** the user switches the `请求追踪` density toggle between `紧凑` and `舒适` and relaunches the application reading the same `settings.json`
- **THEN** row vertical spacing updates immediately (`舒适` rows taller than `紧凑` rows), `Matched` rows remain single-line (`matched_h < variant_h`) while `Variant` and `Mismatch` rows expand to two lines in both densities, all 10 default columns remain unclipped at `1540×920` with expanded sidebar, and the chosen density persists across restarts (defaulting to `紧凑` for legacy `settings.json` files)

#### Scenario: Customized column widths persist across launches with bounds clamping and one-click reset
- **WHEN** the user drags a column splitter to customize column width, relaunches the application (including if `settings.json` contains out-of-range width values), and subsequently clicks `重置列宽` or double-clicks the column splitter
- **THEN** the customized column width persists to `settings.json` and restores on launch with corrupt/extreme values safely clamped to usable column bounds, and clicking `重置列宽` or double-clicking the splitter restores default column geometry and clears the persisted override
