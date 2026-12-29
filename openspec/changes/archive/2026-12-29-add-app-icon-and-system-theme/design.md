# Design

## Context

See `proposal.md` for motivation. Four technical constraints shape how brand icons and system-following themes integrate into Token Trace:

1. **Supplied artwork baseline**: Two untracked user-supplied files currently sit at the repository root: `token-trace-orbit.png` (`1024×1024` 32-bit RGBA PNG, `84,319` bytes) and `token-trace-orbit.svg` (`1,046` bytes, `viewBox="0 0 128 128"`). Meanwhile, `crates/token-trace/src/topbar.rs` paints a temporary 3-bar placeholder canvas, `main.rs` sets no `cpui::Options::icon(...)`, and Windows `.exe` builds embed no Win32 PE icon resources.
2. **Zero-dependency, `--locked`, `VCINSTALLDIR`-stripped release pipeline**: `.github/workflows/release.yml` compiles all six release targets (`x86_64` and `aarch64` across Windows, macOS, and Linux) with `cargo build --release --locked --bin token-trace`, and explicitly removes `Env:VCINSTALLDIR` and `Env:LIB` on Windows runners before compiling both `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`. Consequently, `Cargo.lock` cannot be modified (zero new crates) and `build.rs` cannot shell out to `rc.exe` or rely on `winres` / `embed-resource`.
3. **`cpui 0.4.3` image caching & window icon sizing**: `cpui::Ui::image(&Bitmap)` caches scaled mipmaps keyed by `Bitmap::key()` (an `AtomicU64` assigned on each `Bitmap::from_rgba` / `Bitmap::from_png` call). Decoding a `Bitmap` per frame would allocate a fresh key every frame and defeat caching. Additionally, passing a raw `1024×1024` (4 MB) RGBA buffer to `winit::window::Icon` risks oversized `_NET_WM_ICON` property payloads on X11.
4. **`cpui 0.4.3` dual-slot theme resolution**: `cpui::Context` stores `[light_theme, dark_theme]` and selects between them using `Appearance` (`System`, `Light`, `Dark`) and `system_dark: bool` (initialized to `false`, i.e. Light, whenever the OS theme is unknown across Windows `AppsUseLightTheme`, macOS `window.theme()`, and Linux XDG Desktop Portal / X11). Currently, `TokenTraceApp::ui()` calls `ui.set_theme(next_theme)`, which overwrites *both* slots with a single theme and prevents `Appearance::System` from switching palettes when OS appearance changes.

## Goals / Non-Goals

**Goals:**
- Establish `assets/icon.{svg,png,ico}` as the single source of brand artwork (with zero leftover root `token-trace-orbit.*` files) and wire it into `README.md`, `cpui::Options::icon`, the topbar header, and Windows PE `.exe` resources.
- Embed Windows PE `RT_ICON` + `RT_GROUP_ICON` resources via pure-Rust `crates/token-trace/build.rs` with zero new Cargo dependencies, zero `Cargo.lock` edits, and zero external `rc.exe` calls across native and cross-compiled Windows targets.
- Default `AppSettings.theme` to `ThemeMode::System` (`跟随系统`) with an explicit engine contract (`ThemeMode::resolve(None) == ResolvedTheme::Light`), live OS theme reactivity in `cpui`, backward-compatible `settings.json` persistence, and 3-way switching in both the topbar and Settings sheet.

**Non-Goals:**
- Modifying `.github/workflows/release.yml` or `openspec/specs/release-automation/spec.md`.
- Packaging macOS `.app` bundles / `.icns` files or Linux `.desktop` installers (release archives distribute flat single-file binaries per `release-automation`).
- Executing `git commit`, `git push`, or `git tag v0.1.0` during implementation tasks (performed post-archive so archived OpenSpec artifacts land inside `v0.1.0`).

## Decisions

### 1. Canonical `assets/` layout and pre-generated multi-size `assets/icon.ico`

- **Approach**: Move `token-trace-orbit.svg` → `assets/icon.svg` and `token-trace-orbit.png` → `assets/icon.png` (deleting the repo-root files), generate and commit `assets/icon.ico` containing 7 standard square resolutions (`16, 24, 32, 48, 64, 128, 256` px, 32-bit RGBA), and reference `assets/icon.svg` in `README.md`.
- **Rationale**: Committing `assets/icon.ico` directly in `assets/` keeps all CI runners free of external image tools (`magick`) and avoids needing PNG decoding/resizing code inside `build.rs` (which has no build-dependencies under `--locked`).
- **Alternatives considered**:
  - *Generate `.ico` dynamically inside `build.rs` from `assets/icon.png`*: Rejected because `build.rs` cannot depend on `cpui` or `image` without changing `Cargo.lock`, and duplicating a full PNG decoder + resampler inside `build.rs` adds unnecessary build-script complexity compared to a committed `.ico`.

### 2. Pure-Rust Win32 `.res` emission in `crates/token-trace/build.rs`

- **Approach**: Add `crates/token-trace/build.rs` using only `std`:
  1. Emit `cargo:rerun-if-changed=build.rs` and `cargo:rerun-if-changed=../../assets/icon.ico`.
  2. Check `std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")` (target-driven rather than `#[cfg(windows)]` so cross-builds behave accurately). Return `Ok(())` immediately as a no-op for `macos` and `linux` targets.
  3. Read and validate `../../assets/icon.ico` (`ICONDIR` with `idReserved == 0`, `idType == 1`, `idCount >= 1`, and bounds-checked 16-byte `ICONDIRENTRY` slices).
  4. Write a standard 32-bit Win32 binary resource file `$OUT_DIR/token-trace-icon.res`:
     - Leading 32-byte null resource header (`DataSize = 0`, `HeaderSize = 32`, `Type = 0xFFFF, 0x0000`, `Name = 0xFFFF, 0x0000`, 16 zero bytes).
     - One `RT_ICON` (`Type = ordinal 3`, `Name = ordinal 1..=N`, `MEMORYFLAG = 0x1010`, `LANGUAGE = 0x0409`) record per `.ico` entry containing the exact raw frame payload bytes from `assets/icon.ico`, 4-byte DWORD-aligned with trailing zero padding.
     - One `RT_GROUP_ICON` (`Type = ordinal 14`, `Name = ordinal 1`, `MEMORYFLAG = 0x1030`, `LANGUAGE = 0x0409`) record whose payload is `GRPICONDIR` (`6 + N * 14` bytes: 6-byte header + `N` packed 14-byte `GRPICONDIRENTRY` records mapping each entry to ordinal `nID = 1..=N`), 4-byte DWORD-aligned.
  5. Emit `cargo:rustc-link-arg-bin=token-trace=<OUT_DIR>/token-trace-icon.res`. Use `--bin` scoping (`rustc-link-arg-bin=token-trace=...`) so library and integration test binaries are unaffected.
- **Rationale**: MSVC `link.exe` and `lld-link` natively accept Win32 `.res` inputs for both `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` without invoking `rc.exe` or requiring `VCINSTALLDIR` on `PATH`.
- **Alternatives considered**:
  - *`winres` or `embed-resource` build-dependencies*: Rejected because adding crates mutates `Cargo.lock` (breaking `--locked` until updated and adding external crate surface) and invokes `rc.exe`, which can fail when `.github/workflows/release.yml` strips `VCINSTALLDIR`.

### 3. Single embedded PNG, `4×4` premultiplied box downscale to `256×256`, and `OnceLock<Bitmap>` caching

- **Approach**: Add `crates/token-trace/src/icon.rs` embedding `include_bytes!("../../../assets/icon.png")` (`1024×1024`) once:
  - On first access inside `OnceLock<Bitmap>`, decode the `1024×1024` RGBA buffer via `cpui::Bitmap::from_png` and downscale it by an exact `4×4` premultiplied-alpha box filter (`1024 / 256 = 4`) into a `256×256` `cpui::Bitmap`, immediately dropping the temporary 4 MB decoded buffer.
  - Expose `brand_icon_bitmap() -> &'static Bitmap` (and `window_icon_bitmap() -> Bitmap`, a cheap `Arc`-backed clone sharing the same pixel buffer and `Bitmap::key()`).
  - Pass `.icon(window_icon_bitmap())` to `cpui::Options` in `main.rs`, and render `ui.image(brand_icon_bitmap()).size(24, 24).alt("Token Trace")` in `topbar::render_title_bar` in place of the 3-bar placeholder `ui.canvas(24, 24)`.
- **Rationale**: `256×256` (`256 KB` RGBA) is crisp at all desktop DPI scales for both OS window decorations and the `24×24` topbar mark, avoids 4 MB `_NET_WM_ICON` X11 issues, embeds only ~84 KB in the binary, and keeps a constant `Bitmap::key()` across all UI frames so `cpui`'s internal mipmap cache scales `256 → 24` (or `48` at 2x DPI) only once.
- **Alternatives considered**:
  - *Embed a second separate `48×48` PNG for the topbar*: Unnecessary binary duplication since `cpui` already caches `scale_rgba` mipmaps per `(Bitmap::key(), target_px_size)`.
  - *Decode `Bitmap::from_png` inside `render_title_bar`*: Rejected because each call increments `Bitmap`'s atomic key counter and invalidates `cpui`'s image cache every frame.

### 4. `ThemeMode::System` and `ResolvedTheme` contract in `token-trace-engine`

- **Approach**: In `crates/token-trace-engine/src/settings.rs` (re-exported from `crates/token-trace-engine/src/lib.rs`):
  - Redefine `ThemeMode` as:
    ```rust
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub enum ThemeMode {
        #[default]
        System,
        Light,
        Dark,
    }
    ```
  - Add `ResolvedTheme { #[default] Light, Dark }` (`is_dark(self) -> bool`) and methods on `ThemeMode`:
    - `resolve(self, system_dark: Option<bool>) -> ResolvedTheme`: maps `Light => Light`, `Dark => Dark`, and `System => match system_dark { Some(true) => Dark, Some(false) | None => Light }`.
    - `cycled(self) -> Self`: cycles `System -> Light -> Dark -> System`.
    - `label_zh(self) -> &'static str`: `"跟随系统"`, `"浅色"`, `"深色"`.
  - Change `AppSettings::default().theme` from `ThemeMode::Dark` to `ThemeMode::System`.
- **Rationale**: Separating persisted user intent (`ThemeMode`, 3 states) from concrete rendered palette (`ResolvedTheme`, 2 states) makes illegal palette states unrepresentable in `TokenPalette` / `build_cpui_theme` while codifying the `None => ResolvedTheme::Light` fallback in pure engine unit tests. Existing `settings.json` files with `"Dark"` or `"Light"` deserialize unchanged.
- **Alternatives considered**:
  - *Overwrite `settings.theme` with `Light` or `Dark` at startup based on detected OS theme*: Rejected because persisting the resolved theme would destroy `跟随系统` intent and stop tracking subsequent live OS theme changes.

### 5. Dual-slot `cpui` theme wiring, per-frame palette resolution, and 3-way UI controls

- **Approach**:
  - Update `TokenPalette::for_resolved(ResolvedTheme)` and `build_cpui_theme(ResolvedTheme) -> cpui::Theme` in `crates/token-trace/src/theme.rs`, plus `appearance_for_mode(ThemeMode) -> cpui::Appearance`.
  - In `main.rs`, configure `Options` with `.appearance(appearance_for_mode(app.settings.theme))` and `.themes(build_cpui_theme(ResolvedTheme::Light), build_cpui_theme(ResolvedTheme::Dark))`.
  - In `App::ui()` (`crates/token-trace/src/app.rs`), when `self.pending_theme_sync` is `true`, preserve `let motion = ui.theme().motion;` across both `light` and `dark` `cpui::Theme` instances, call `ui.set_themes(light, dark)`, and call `ui.set_appearance(appearance_for_mode(self.settings.theme))`—never `ui.set_theme(...)`. Keep `pending_theme_sync = true` on initial app construction (including headless constructors) so frame 0 always installs both theme slots and the active `Appearance` with `cpui-test`'s `motion = 0.0` intact.
  - Derive the active palette on every frame from `cpui`'s resolved theme:
    ```rust
    let resolved = if ui.theme().is_dark() {
        ResolvedTheme::Dark
    } else {
        ResolvedTheme::Light
    };
    let palette = TokenPalette::for_resolved(resolved);
    ```
  - Update UI controls:
    - **Settings sheet (`settings_sheet.rs`)**: 3-item `ui.segmented(&mut next_theme)` with `(ThemeMode::System, "跟随系统")`, `(ThemeMode::Light, "浅色")`, `(ThemeMode::Dark, "深色")` and subtitle `"默认跟随系统深浅色；无法识别系统主题时自动使用浅色"`.
    - **Topbar (`topbar.rs`)**: Compact cycle button displaying the current `ThemeMode` icon and label (`System` → `IconName::Monitor` + `"跟随系统"`, `Light` → `IconName::Sun` + `"浅色"`, `Dark` → `IconName::Moon` + `"深色"`), cycling `System → Light → Dark → System` via `app.cycle_theme()`, with tooltip reporting both the current mode (including active resolved `浅色`/`深色` when in `跟随系统`) and the next mode on click.
- **Rationale**: `cpui` already listens for OS appearance events (`WM_SETTINGCHANGE` / `AppsUseLightTheme`, `NSApplication` / `winit` `ThemeChanged`, XDG Desktop Portal `color-scheme`) and defaults `system_dark` to `false` (`Light`) whenever detection is unavailable. Keeping both theme slots populated and reading `ui.theme().is_dark()` guarantees zero drift between `cpui` widgets and custom `TokenPalette` canvases.
- **Alternatives considered**:
  - *Polling OS dark-mode APIs separately inside `token-trace`*: Rejected as redundant and platform-fragile when `cpui` already tracks `system_dark` cross-platform and exposes deterministic simulation via `ctx.set_system_dark(bool)` in `cpui-test`.

## Risks / Trade-offs

- **[Risk] Topbar horizontal width pressure from `"跟随系统"` button label on `1024px` minimum window width** → **Mitigation**: Keep the button `.outline().small()` alongside compact controls and verify layout + clickability in `cpui-test` headless frames (including `1024×680` minimum-size sanity check or standard `1360×860` harness).
- **[Risk] Malformed `.res` DWORD padding causing MSVC `link.exe` `LNK1123` / `CVTRES` errors** → **Mitigation**: Enforce 4-byte alignment padding after every `.res` record header and data block, scope link args with `cargo:rustc-link-arg-bin=token-trace=...`, unit-test the `.res` byte layout against `assets/icon.ico`, and verify the compiled release `token-trace.exe` PE `.rsrc` section (`RT_GROUP_ICON` + `RT_ICON` entries) via Win32 API / PE resource inspection.
- **[Risk] Existing headless UI tests assuming `AppSettings::default().theme == ThemeMode::Dark` or 2-state `"浅色"` button label** → **Mitigation**: Update existing `headless_ui.rs` assertions to match the new `ThemeMode::System` default and 3-mode cycle button, and add dedicated tests covering `System` → `Light` fallback, live `ctx.set_system_dark(true/false)` transitions, manual overrides, and `Role::Image` `"Token Trace"` rendering.

## Migration Plan

1. Relocate root `token-trace-orbit.{svg,png}` to `assets/icon.{svg,png}`, generate `assets/icon.ico`, and remove the root files.
2. Update `token-trace-engine` (`ThemeMode`, `ResolvedTheme`) while keeping `"Dark"` and `"Light"` JSON representation unchanged so existing `settings.json` files migrate seamlessly without user intervention.
3. Land `build.rs`, `icon.rs`, dual-slot `cpui` theme sync, and UI control updates in `crates/token-trace`, followed by unit tests, headless integration tests, and `--release --locked` PE icon verification.
