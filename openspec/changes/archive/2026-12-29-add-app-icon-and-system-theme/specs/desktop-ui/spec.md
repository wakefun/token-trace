# desktop-ui Specification Delta

## MODIFIED Requirements

### Requirement: Native shell, Chinese-first typography, themes, unit toggle, and settings
The desktop application SHALL render an integrated native titlebar window with `zh-CN` typography, tabular numeric alignment across all metrics and table cells, appearance theming defaulting to `跟随系统` (tracking live OS changes and deterministically falling back to `浅色` when OS appearance is undetectable) with live `跟随系统` / `浅色` / `深色` switching, a compact number unit toggle (`K/M` vs `万/亿`), and a Settings dialog for custom scan paths and cache reset.

#### Scenario: Default system appearance tracks live OS theme changes
- **WHEN** the application runs with the default `跟随系统` theme preference and the host OS switches between light and dark appearance
- **THEN** all native controls, KPI cards, charts, and tables immediately re-render in the matching light or dark theme palette while keeping the theme preference set to `跟随系统`

#### Scenario: Undetectable OS appearance deterministically falls back to Light theme
- **WHEN** the active theme preference is `跟随系统` and the host OS or desktop environment does not report a light or dark appearance
- **THEN** the application deterministically resolves and renders the `浅色` (Light) theme palette

#### Scenario: User switches compact number formatting and theme live
- **WHEN** the user toggles the compact unit setting from `K/M` to `万/亿` and switches the theme preference across `跟随系统`, `浅色`, and `深色` via the titlebar control or Settings dialog
- **THEN** all KPI figures, chart axes, and table summary counts immediately re-render using `万/亿` with tabular numeral alignment in the resolved active theme palette and the selected preference persists to `settings.json`

## ADDED Requirements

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
