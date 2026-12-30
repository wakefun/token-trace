# desktop-ui Specification Delta

## MODIFIED Requirements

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

## ADDED Requirements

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
