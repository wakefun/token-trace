# Tasks

## 1. Canonical Brand Assets & Documentation

- [x] 1.1 Relocate `token-trace-orbit.svg` to `assets/icon.svg` and `token-trace-orbit.png` to `assets/icon.png` while removing both repository-root `token-trace-orbit.*` files, and verify `assets/icon.svg` and `assets/icon.png` exist with zero `token-trace-orbit.*` files left at the repo root
- [x] 1.2 Generate multi-resolution `assets/icon.ico` containing `16, 24, 32, 48, 64, 128, 256` px 32-bit RGBA frames from `assets/icon.png`, and verify the `.ico` `ICONDIR` header reports `idType == 1` with all 7 expected square frame entries
- [x] 1.3 Update `README.md` header branding to display or reference `assets/icon.svg`, and verify the relative asset path resolves cleanly from the repository root

## 2. Engine Theme Contract & Persistence (`token-trace-engine`)

- [x] 2.1 Update `crates/token-trace-engine/src/settings.rs` and `src/lib.rs` to expand `ThemeMode` to `{ #[default] System, Light, Dark }`, default `AppSettings.theme` to `ThemeMode::System`, add `ResolvedTheme { #[default] Light, Dark }` (`is_dark`), and implement `ThemeMode::resolve(self, system_dark: Option<bool>) -> ResolvedTheme`, `cycled(self) -> Self` (`System -> Light -> Dark -> System`), and `label_zh(self) -> &'static str`, verifying `cargo check -p token-trace-engine` succeeds
- [x] 2.2 Add unit tests in `crates/token-trace-engine/src/settings.rs` verifying `AppSettings::default().theme == ThemeMode::System`, deterministic `ThemeMode::System.resolve(None) == ResolvedTheme::Light` fallback alongside `Some(false)` / `Some(true)`, 3-mode `cycled()` transitions, and backward-compatible `settings.json` deserialization for `"System"`, `"Light"`, `"Dark"`, and missing/invalid files, verifying `cargo test -p token-trace-engine` passes

## 3. Pure-Rust Windows PE Icon Resource & In-App Icon Loader (`token-trace`)

- [x] 3.1 Add pure-Rust `crates/token-trace/build.rs` (zero external crates, zero `Cargo.lock` modifications, zero `rc.exe` calls) that checks `CARGO_CFG_TARGET_OS == "windows"`, packs `../../assets/icon.ico` into a 4-byte-aligned Win32 `.res` file (`RT_ICON` ordinals `1..=N` + `RT_GROUP_ICON` ordinal `1`) in `OUT_DIR`, and passes `cargo:rustc-link-arg-bin=token-trace=<res_path>` while acting as a no-op on non-Windows targets, verifying `cargo build --locked --bin token-trace` succeeds with `Cargo.lock` unchanged
- [x] 3.2 Add `crates/token-trace/src/icon.rs` (exported via `src/lib.rs`) embedding `../../../assets/icon.png` once, decoding and downscaling `1024×1024` to `256×256` via a premultiplied-alpha `4×4` box filter inside `OnceLock<cpui::Bitmap>`, exposing `brand_icon_bitmap() -> &'static cpui::Bitmap` and `window_icon_bitmap() -> cpui::Bitmap`, and adding unit tests for `256×256` dimensions, non-empty alpha coverage, stable cached `Bitmap` reuse across calls, and `.ico` → `.res` record alignment (`cargo test -p token-trace --lib`)

## 4. Desktop Shell Icon Wiring, Dual-Slot Theme Sync & 3-Way UI Controls (`token-trace`)

- [x] 4.1 Update `crates/token-trace/src/theme.rs`, `src/state.rs`, `src/main.rs`, and `src/app.rs` so `TokenPalette::for_resolved` and `build_cpui_theme` accept `ResolvedTheme`, `main.rs` wires `Options::icon(window_icon_bitmap())`, `.appearance(...)`, and `.themes(light, dark)`, `App::ui()` syncs both light/dark `cpui::Theme` slots (preserving `motion`) and `ui.set_appearance(...)` instead of `ui.set_theme(...)`, and per-frame `TokenPalette` resolves from `ui.theme().is_dark()`, verifying `cargo check -p token-trace` succeeds
- [x] 4.2 Update `crates/token-trace/src/topbar.rs` and `src/settings_sheet.rs` to replace the 3-bar placeholder canvas with `ui.image(brand_icon_bitmap()).size(24, 24).alt("Token Trace")` (with `v0.1.0` version badge), upgrade the topbar theme button to a 3-mode cycle (`跟随系统` / `IconName::Monitor` → `浅色` / `IconName::Sun` → `深色` / `IconName::Moon`) with active resolved-theme tooltip, and upgrade Settings to a 3-way `跟随系统` / `浅色` / `深色` segmented control with Light-fallback description, verifying `cargo check --workspace --all-targets` succeeds
- [x] 4.3 Update `make_harness` and existing theme assertions in `crates/token-trace/tests/headless_ui.rs` to configure dual light/dark `cpui` themes and `Appearance`, and add headless integration tests verifying default `ThemeMode::System` → `Light` fallback when OS theme is unset, live `h.ctx.set_system_dark(true)` / `set_system_dark(false)` palette updates while preserving `ThemeMode::System`, 3-way topbar and Settings theme switching + `settings.json` persistence, and `Role::Image` `"Token Trace"` brand logo rendering (`cargo test -p token-trace --test headless_ui`)

## 5. End-to-End Integration & Locked Release Verification

- [x] 5.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `git diff --exit-code Cargo.lock`, verifying zero warnings, zero test failures, and zero lockfile changes
- [x] 5.2 Compile `cargo build --release --locked --bin token-trace` (including with `Env:VCINSTALLDIR` unset on Windows to mirror CI), run `target/release/token-trace.exe --verify-local --json`, and inspect the compiled `target/release/token-trace.exe` PE resource directory to verify embedded `RT_GROUP_ICON` and multi-size `RT_ICON` resources match `assets/icon.ico`

## Workflow follow-up

- Run pre-archive OpenSpec audit and archive `add-app-icon-and-system-theme` so delta specs sync into `openspec/specs/desktop-ui/spec.md`.
- After OpenSpec archive completes, commit all workspace and archived OpenSpec changes, push `main` to `origin`, and create/push tag `v0.1.0`.
