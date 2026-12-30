# desktop-ui Specification (Delta)

## MODIFIED Requirements

### Requirement: Native shell, Chinese-first typography, themes, unit toggle, and settings
The desktop application SHALL render an integrated native titlebar window with cross-platform `zh-CN` UI and tabular monospace font stacks across Windows, macOS, and Linux, appearance theming defaulting to `跟随系统` (tracking live OS changes and deterministically falling back to `浅色` when OS appearance is undetectable) with live `跟随系统` / `浅色` / `深色` switching, a compact number unit toggle (`K/M` vs `万/亿`), and a Settings dialog for custom scan paths, software update controls, and cache reset.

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

### Requirement: Multi-harness sidebar and 25-harness catalog sheet
The left sidebar SHALL display `全部 Harness`, detected active harnesses (`已检测 Harness`, showing `Google Antigravity` with `Desktop`/`CLI` sub-source counts and live badges), and a `支持列表 (1 / 25)` catalog trigger without rendering 24 inactive buttons, and SHALL support animated collapsing and expanding between full navigation and a compact icon rail via a Chinese-tooltipped toggle button or `⌘B`/`Ctrl+B` with state persisted to `settings.json`.

#### Scenario: User inspects full 25-harness support catalog
- **WHEN** the user opens `支持列表 (1 / 25)` from the sidebar
- **THEN** a modal or sheet lists all 25 harnesses under `CLI 与终端 AI Harness`, `AI IDE 与桌面客户端`, and `IDE 扩展与插件 Harness`, highlighting `Google Antigravity` as active and the other 24 as planned

#### Scenario: User collapses and expands sidebar via button or shortcut and persists preference
- **WHEN** the user activates the sidebar collapse toggle or presses `⌘B` (macOS) / `Ctrl+B` (Windows and Linux)
- **THEN** the sidebar transitions smoothly between its expanded navigation width and a compact icon rail, persists `sidebar_collapsed` to `settings.json`, and restores that collapsed or expanded state on subsequent launches

#### Scenario: Collapsed sidebar rail keeps navigation sources and support catalog accessible
- **WHEN** the sidebar is in its collapsed icon-rail state
- **THEN** `全部 Harness`, detected active harnesses (and their sub-sources), the `支持列表 (1 / 25)` trigger, and the expand control remain keyboard- and pointer-accessible with descriptive Chinese tooltips

## ADDED Requirements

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
The desktop application SHALL provide a global Command Palette opened via `⌘K` (macOS) / `Ctrl+K` (Windows and Linux) or a compact integrated titlebar trigger (fitting strictly within `1024×680` even alongside an active update capsule), supporting instant fuzzy filtering and keyboard execution (`↑`, `↓`, `Enter`, `Esc`) of workspace commands, alongside global tab shortcuts (`⌘1`/`⌘2` or `Ctrl+1`/`Ctrl+2`, and plain `1`/`2` when no text input or modal is focused).

#### Scenario: User searches and executes workspace actions from the Command Palette
- **WHEN** the user presses `⌘K` / `Ctrl+K` or clicks the titlebar Command Palette trigger, types a fuzzy query (such as a tab name, time preset, model, project, theme, unit, or settings action), navigates with `↑`/`↓`, and presses `Enter`
- **THEN** the Command Palette modal filters matching Chinese commands in real time, executes the highlighted action immediately on `Enter`, closes the palette, and updates the active workspace state (while `Esc` dismisses the palette without side effects)

#### Scenario: Titlebar Command Palette trigger preserves 1024x680 bounds alongside update notification capsule
- **WHEN** the window is at the `1024×680` minimum size while an update notification capsule (`有新版本 vX.Y.Z`) is visible in the integrated titlebar
- **THEN** the brand logo, tabs, Command Palette trigger, update capsule, theme switcher, and `设置` button all remain completely within the `1024px` horizontal window boundary (`x + w <= 1024.0`) and remain clickable

#### Scenario: Quick tab shortcuts ignore plain digits while typing in text inputs
- **WHEN** the user presses `1` or `2` while no text input or modal dialog has focus, versus while typing inside the filter search input or Command Palette search box
- **THEN** pressing `1` or `2` outside text inputs switches between `数据概览` and `请求追踪` (persisting `last_active_tab`), whereas typing `1` or `2` inside a focused text input inserts characters into the query without switching tabs

### Requirement: Orbital Telemetry visual hierarchy and accessible interactive controls
The desktop UI SHALL apply layered light (`瓷白实验室`) and dark (`深空星轨遥测`) surface tokens with orbital accent highlights across shell chrome and reusable telemetry components, and SHALL expose accessible roles, labels, pointer hover cursors, and Chinese tooltips on all icon-only interactive controls while honoring zero-motion test configurations (`motion == 0.0`) with zero idle CPU redraws.

#### Scenario: Icon-only controls and custom shell components expose accessible Chinese metadata and settle to idle
- **WHEN** the desktop shell renders in light or dark theme (including headless zero-motion mode) and the user hovers or focuses icon-only buttons and custom telemetry controls
- **THEN** every icon-only button provides a non-empty Chinese tooltip and accessible label without debug assertion failures, interactive targets indicate clickability, and animations snap cleanly when `motion == 0.0` without requesting continuous idle repaints
