# desktop-ui Specification (Delta)

## MODIFIED Requirements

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

### Requirement: Four distinct empty and loading states
The UI MUST distinguish and render four dedicated non-blank states on centered orbital telemetry hero cards with custom canvas radar/ring artwork and direct recovery actions: (1) initial background indexing progress, (2) active Harness not detected with a custom scan path action, (3) zero requests in the selected time range with one-click `30天` / `全部` buttons, and (4) zero matches for active filters with a one-click `重置筛选` action.

#### Scenario: Empty today window offers one-click expansion when historical data exists
- **WHEN** local Antigravity history contains older requests but zero requests fall within `今日`
- **THEN** the view displays the empty time-range state with one-click buttons to switch to `30天` or `全部` rather than claiming no harness is installed

#### Scenario: All four empty and loading states render orbital radar hero surfaces with zero-motion idle settle
- **WHEN** any of the four empty or indexing states renders in light or dark theme (including zero-motion headless mode)
- **THEN** the state displays a centered orbital telemetry hero surface with canvas radar ring artwork and its primary recovery controls without requesting continuous idle repaints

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

## ADDED Requirements

### Requirement: Request Trace workbench toolbar, persisted row density, and persisted column widths
The `请求追踪` tab SHALL display an orbital workbench toolbar summarizing live filtered slice metrics (`请求数`, `累计 Token`, `命中率`, `预估费用`) alongside a persisted row density toggle (`紧凑` vs `舒适`, defaulting to `紧凑`) and a `重置列宽` action, and SHALL persist user-resized column widths to `settings.json` with safe bounds sanitization and backward-compatible defaults while preserving single-line `Matched` rows (`matched_h < variant_h`) and unclipped 10-column default fit at `1540×920`.

#### Scenario: User toggles Compact and Comfortable row density with single-line Matched invariant and persistence
- **WHEN** the user switches the `请求追踪` density toggle between `紧凑` and `舒适` and relaunches the application reading the same `settings.json`
- **THEN** row vertical spacing updates immediately (`舒适` rows taller than `紧凑` rows), `Matched` rows remain single-line (`matched_h < variant_h`) while `Variant` and `Mismatch` rows expand to two lines in both densities, all 10 default columns remain unclipped at `1540×920` with expanded sidebar, and the chosen density persists across restarts (defaulting to `紧凑` for legacy `settings.json` files)

#### Scenario: Customized column widths persist across launches with bounds clamping and one-click reset
- **WHEN** the user drags a column splitter to customize column width, relaunches the application (including if `settings.json` contains out-of-range width values), and subsequently clicks `重置列宽` or double-clicks the column splitter
- **THEN** the customized column width persists to `settings.json` and restores on launch with corrupt/extreme values safely clamped to usable column bounds, and clicking `重置列宽` or double-clicking the splitter restores default column geometry and clears the persisted override
