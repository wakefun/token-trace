# Proposal

## Why

Token Trace is preparing its `v0.1.0` desktop release, yet it still renders a temporary three-bar placeholder canvas in the titlebar, ships without a native window or Windows `.exe` executable icon (despite user-supplied orbital artwork sitting untracked at the repository root), and hard-defaults new installations to a forced Dark palette that ignores the host operating system's appearance preference. Establishing canonical brand assets across window, titlebar, and PE binary surfaces while defaulting appearance to follow the OS system theme (with deterministic Light fallback when undetected) gives `v0.1.0` a cohesive, native desktop identity out of the box.

## What Changes

- **Canonical orbital brand assets**: Relocate and rename the repository-root `token-trace-orbit.svg` and `token-trace-orbit.png` files to `assets/icon.svg` and `assets/icon.png` (leaving no stray root logo files), generate a multi-resolution Windows `assets/icon.ico` (`16`, `24`, `32`, `48`, `64`, `128`, `256` px), and reference the canonical artwork in `README.md`.
- **Native window and topbar brand icon**: Configure `cpui::Options::icon(...)` with a once-decoded, downscaled `256×256` `cpui::Bitmap` derived from `assets/icon.png`, and replace the 3-bar placeholder canvas in the integrated titlebar with `ui.image(&brand_icon).size(24, 24).alt("Token Trace")` backed by a persistent `Bitmap` instance so `cpui`'s mipmap cache stays warm across frames.
- **Zero-dependency Windows `.exe` PE icon resource**: Add a pure-Rust `crates/token-trace/build.rs` that emits a standard Win32 COFF/PE `.res` file (`RT_ICON` + `RT_GROUP_ICON`) from `assets/icon.ico` into `OUT_DIR` and links it via `cargo:rustc-link-arg-bin=token-trace=<res_path>` whenever `CARGO_CFG_TARGET_OS == "windows"`, acting as a no-op on macOS and Linux and requiring zero new Cargo crates, zero `Cargo.lock` edits, and zero external `rc.exe` lookup.
- **System-following default theme with deterministic Light fallback**: Expand `ThemeMode` to `{ #[default] System, Light, Dark }` (making `AppSettings::default().theme == ThemeMode::System`), introduce `ResolvedTheme { Light, Dark }` and `ThemeMode::resolve(system_dark: Option<bool>) -> ResolvedTheme` where `System` resolves `Some(true) => Dark` and `Some(false) | None => Light`, and maintain backward-compatible `settings.json` deserialization for `"System"`, `"Light"`, and `"Dark"`.
- **Live OS theme reactivity and 3-way UI controls**: Synchronize `cpui` via `.themes(light, dark)` / `ui.set_themes(light, dark)` and `.appearance(...)` / `ui.set_appearance(...)` (removing `ui.set_theme(...)` slot clobbering), derive per-frame `TokenPalette` from the resolved active `cpui` theme (`ui.theme().is_dark()`), and upgrade both the Settings sheet (`跟随系统` / `浅色` / `深色` segmented control) and topbar theme button (3-mode cycle with active resolved-theme tooltip).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `desktop-ui`: Expand the native shell and theme requirement to default to `跟随系统` (`System`) with live OS appearance tracking, deterministic fallback to `浅色` (`Light`) when OS appearance cannot be detected, and 3-way user switching (`跟随系统` / `浅色` / `深色`); add a requirement for canonical orbital brand assets (`assets/icon.{svg,png,ico}`), native window and topbar icon rendering, and `--release --locked`-compatible Windows PE executable icon embedding.

## Impact

- **Assets & Docs**: Removes untracked `token-trace-orbit.png` and `token-trace-orbit.svg` from repo root; adds `assets/icon.svg`, `assets/icon.png`, and `assets/icon.ico`; updates `README.md` header branding.
- **`crates/token-trace-engine`**: Updates `ThemeMode` default and variants, adds `ResolvedTheme` and deterministic resolution/cycling helpers in `src/settings.rs`, and re-exports `ResolvedTheme` in `src/lib.rs`.
- **`crates/token-trace`**: Adds pure-Rust `build.rs` for Windows `.res` generation/linking and a shared `icon` module for once-decoded `cpui::Bitmap` loading and `256×256` downscaling; updates `main.rs`, `app.rs`, `state.rs`, `theme.rs`, `topbar.rs`, `settings_sheet.rs`, and `tests/headless_ui.rs`.
- **Dependencies & CI/Release**: Zero new Cargo dependencies, zero `Cargo.lock` changes, and zero modifications to `.github/workflows/release.yml`; compatible with all six `--release --locked` release matrix targets (`x86_64` and `aarch64` across Windows, macOS, and Linux), including Windows cross-builds where `VCINSTALLDIR` is stripped.
