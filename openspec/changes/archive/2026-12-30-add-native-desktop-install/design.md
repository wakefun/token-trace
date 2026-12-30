# Design

## Context

See `proposal.md` (`## Why`) for motivation and `specs/desktop-integration/spec.md` for behavioral requirements.

Three codebase and roadmap facts shape the implementation:
1. **Current `main.rs` entry point & Windows GUI subsystem**: `crates/token-trace/src/main.rs` sets `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so double-clicking `token-trace.exe` never flashes a black console window, and currently checks `args.iter().any(|a| a == "--verify-local")` ad hoc before launching `cpui::run(...)`. Meanwhile, `.github/workflows/release.yml` runs Windows smoke checks via PowerShell `Start-Process -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile`, while terminal users and the upcoming `@token-trace/app` Node launcher invoke `token-trace` both interactively (`stdio: 'inherit'`) and via pipe capture (`execFileSync` parsing `token-trace --version`).
2. **Zero-new-crate-download constraint**: `windows = 0.62.2` and `windows-core = 0.62.2` are already present in `Cargo.lock` (transitively via `cpui 0.4.3`), exposing verified feature gates `Win32_Foundation`, `Win32_Storage_FileSystem`, `Win32_System_Com`, `Win32_System_Console`, and `Win32_UI_Shell`. Likewise, `assets/icon.png` (`1024×1024` RGBA PNG) is already embedded at compile time in `crates/token-trace/src/icon.rs` via `include_bytes!("../../../assets/icon.png")`.
3. **3-Change Roadmap contract**: This change (`add-native-desktop-install`) is Change 1 of 3. Change 2 (`add-in-app-auto-update`) will import this crate's platform npm package identifier, `_npx` / unwritable-directory detection, and native `install_desktop_app(...)` fallback when an `_npx` or read-only instance self-updates; Change 3 (`add-npm-distribution-and-release-v0-2-0`) will wrap `--install [--quiet]`, `--uninstall [--quiet]`, and `--version` inside `@token-trace/app`.

## Goals / Non-Goals

**Goals:**
- Provide deterministic CLI parsing, pipe-safe Windows console attachment without GUI console flash, and silent startup `.exe.old` cleanup.
- Implement 100% native Rust desktop installation and uninstallation across Windows, macOS, and Linux with zero external script spawning (`powershell.exe`, `cmd.exe`, `WScript.Shell`).
- Expose clean, reusable Rust APIs in `token_trace` for compile-time npm platform package mapping, canonical installed executable/bundle path resolution, `_npx`/unwritable location detection, and target-overridable install/uninstall operations.
- Guarantee complete host filesystem isolation during `cargo test` by routing all install/uninstall operations through explicit `InstallPaths` structs backed by `tempfile::TempDir` in tests.

**Non-Goals:**
- Network update polling against npm Registry, `SHA-512` `.tgz` verification, hot-swap self-restart, `AppSettings` update fields, or `cpui` update UI (Change 2).
- Authoring `npm/` JS packages, refactoring `scripts/package-macos-dmg.sh`, adding npm OIDC steps to `.github/workflows/release.yml`, updating `README.md`, or bumping workspace version to `0.2.0` (Change 3).
- Deleting user analytics cache or `settings.json` (`%LOCALAPPDATA%\token-trace` / `~/.cache/token-trace`) during `--uninstall` (`--uninstall` removes only the installed application binary/bundle and desktop shortcuts/menu entries).

## Decisions

### 1. Focused module decomposition and reusable public API in `crates/token-trace`
- **Choice**: Add three focused modules under `crates/token-trace/src/` and re-export the reusable contracts in `crates/token-trace/src/lib.rs`:
  - `cli.rs`: Pure argument parser (`CliAction` enum: `LaunchGui`, `Install { quiet: bool }`, `Uninstall { quiet: bool }`, `VerifyLocal { json: bool, reset_cache: bool }`, `Version`, `Help`; `parse_cli_args`, `format_version_line`, `format_help_text`, and `has_cli_invocation_args`). Filters out macOS LaunchServices `-psn_*` tokens before evaluation; rejects unknown flags or incompatible flag combinations (e.g., `--json` without `--verify-local`, or unknown `--foo`) with a structured `CliParseError` carrying an error message and usage hint.
  - `win_console.rs`: `attach_parent_console_for_cli()` (`#[cfg(windows)]` Win32 implementation + `#[cfg(not(windows))]` inline no-op).
  - `desktop_install.rs`: Startup `.exe.old` cleanup (`old_executable_path`, `cleanup_old_executable_for`, `cleanup_current_exe_old`), npm platform identity (`npm_package_for_target`, `platform_npm_package`), ephemeral/read-only path detection (`is_npx_cache_path`, `is_directory_writable`, `requires_desktop_install_fallback`), `InstallPaths` / `InstallOptions` / `InstallOutcome` / `UninstallOutcome`, and OS-specific install/uninstall backends.
  - `icon.rs`: Promote `ICON_PNG_BYTES` to `pub(crate)` / `pub fn icon_png_bytes() -> &'static [u8]` so Linux `--install` writes the embedded `1024×1024` PNG bytes directly without duplicating `include_bytes!` or depending on an external `assets/icon.png` file next to the binary.
- **Rationale**: Keeps `main.rs` minimal (`cleanup_current_exe_old()` -> `parse_cli_args` / `attach_parent_console_for_cli()` -> CLI dispatch or `cpui::run`), enables exhaustive unit testing of CLI parsing and path logic without spawning GUI windows, and gives Change 2 direct Rust function calls instead of shelling out to `current_exe() --install`.
- **Alternatives considered**:
  - *Adding `clap`*: Introduces unnecessary transitive dependencies and `Cargo.lock` churn for 8 simple flags.
  - *Putting install logic in `token-trace-engine`*: Desktop shortcuts, bundles, embedded brand icons, and Win32 COM belong in the `token-trace` application crate rather than the headless analytics engine.

### 2. Pipe-safe Windows `AttachConsole(ATTACH_PARENT_PROCESS)` under `windows_subsystem = "windows"`
- **Choice**:
  1. Never invoke `attach_parent_console_for_cli()` when `parse_cli_args` resolves to `CliAction::LaunchGui` (empty args or only `-psn_*`), preserving zero console flash on double-click or `.lnk` launch.
  2. When non-GUI CLI args are present, run `attach_parent_console_for_cli()` **before** the first `println!` / `eprintln!` (including error output for unknown flags):
     - Query `orig_out = GetStdHandle(STD_OUTPUT_HANDLE)` and `orig_err = GetStdHandle(STD_ERROR_HANDLE)`.
     - Classify a handle `h` as pre-bound/valid when `!h.is_invalid() && !h.0.is_null() && GetFileType(h) != FILE_TYPE_UNKNOWN` (which holds for redirected pipes `FILE_TYPE_PIPE`, redirected files `FILE_TYPE_DISK`, and inherited debug-build consoles `FILE_TYPE_CHAR`, while returning false for null GUI-subsystem handles).
     - If **both** `orig_out` and `orig_err` are already valid, return immediately without calling `AttachConsole`.
     - Otherwise call `let _ = AttachConsole(ATTACH_PARENT_PROCESS);` (ignoring failure when no parent console exists).
     - Immediately restore whichever individual stream was already valid prior to `AttachConsole` via `SetStdHandle(STD_OUTPUT_HANDLE, orig_out)` and/or `SetStdHandle(STD_ERROR_HANDLE, orig_err)`.
- **Rationale**: Unconditional `AttachConsole(ATTACH_PARENT_PROCESS)` overwrites `STD_OUTPUT_HANDLE` and `STD_ERROR_HANDLE` in the Win32 PEB with the parent console's `CONOUT$`, silently breaking PowerShell `Start-Process -RedirectStandardOutput` (used in `.github/workflows/release.yml`), shell redirection (`token-trace --version > out.txt`), and Node `execFileSync` pipe capture whenever the parent process happens to own a console. Saving and restoring valid handles guarantees both interactive terminals and partial/full stream redirections work identically.
- **Alternatives considered**:
  - *Removing `windows_subsystem = "windows"` and calling `FreeConsole()` on GUI startup*: Causes an ugly visible black console window flash every time the user double-clicks the desktop shortcut.
  - *Shipping two separate binaries (`token-trace.exe` + `token-trace-cli.exe`)*: Doubles Windows package payload (~19 MB vs ~9.4 MB) and complicates self-updates.

### 3. Startup `.exe.old` cleanup and Windows running-binary replacement / self-path resilience
- **Choice**:
  - **Startup cleanup**: `old_executable_path(exe)` maps `<dir>/<filename>` to `<dir>/<filename>.old` (e.g., `token-trace.exe.old`). At the top of `main()`, `cleanup_current_exe_old()` attempts `std::fs::remove_file(old_path)` and discards all errors (`NotFound`, `PermissionDenied`, sharing violation).
  - **Windows `--install` binary placement**:
    1. Detect self-copy: if destination `token-trace.exe` exists and refers to the same file as `source_exe` (via `std::fs::canonicalize` equality, with case-insensitive normalized path fallback), skip binary file copying so the running executable never attempts to overwrite itself, and still create/refresh both `.lnk` shortcuts.
    2. Otherwise create `%LOCALAPPDATA%\Programs\Token Trace\`, copy `source_exe` to a sibling temp file (`token-trace.exe.tmp.<pid>`), and attempt direct/atomic replacement of `token-trace.exe`.
    3. If removing or overwriting `token-trace.exe` fails due to a running-process lock (`PermissionDenied` / sharing violation), best-effort delete any stale `token-trace.exe.old`, rename the running `token-trace.exe` -> `token-trace.exe.old` (permitted by NTFS even while mapped and executing), and rename the staged temp file -> `token-trace.exe`.
  - **Windows `--uninstall` self-lock tolerance**: Delete Start Menu and Desktop `Token Trace.lnk` first (ignoring `NotFound`), then remove contents of `%LOCALAPPDATA%\Programs\Token Trace\`. If `token-trace.exe` inside that directory is the currently executing process and Windows rejects `remove_file`, rename it to `<install_dir>\token-trace.exe.old` (or `%TEMP%\token-trace-uninstalled-<pid>.exe.old` when same-volume move succeeds) so shortcuts vanish immediately and no fatal error breaks `--uninstall`.
- **Rationale**: Users frequently run `npx @token-trace/app@latest --install` while an older installed Token Trace window is still open, or run `token-trace --install` / `token-trace --uninstall` from the installed binary itself.
- **Alternatives considered**:
  - *Failing `--install` when Token Trace is open*: Poor UX and blocks unattended `npm update -g` `postinstall` refreshes.

### 4. Zero-script Win32 KnownFolder resolution and COM `.lnk` creation via `windows = "0.62"`
- **Choice**:
  - Add `[target.'cfg(windows)'.dependencies] windows = { version = "0.62", features = ["Win32_Foundation", "Win32_Storage_FileSystem", "Win32_System_Com", "Win32_System_Console", "Win32_UI_Shell"] }` to `crates/token-trace/Cargo.toml` (linking against `windows 0.62.2` already locked in `Cargo.lock`, updating only `token-trace`'s dependency edge in `Cargo.lock` with zero external crate downloads or version bumps).
  - Resolve real host Start Menu Programs (`FOLDERID_Programs`) and Desktop (`FOLDERID_Desktop`) via `SHGetKnownFolderPath(..., KF_FLAG_DEFAULT, None)` with an RAII guard calling `CoTaskMemFree`, falling back to `%APPDATA%\Microsoft\Windows\Start Menu\Programs` and `%USERPROFILE%\Desktop` only if the Shell API returns an error in restricted service containers.
  - Create both `<programs_dir>\Token Trace.lnk` and `<desktop_dir>\Token Trace.lnk` in-process via COM:
    - `CoInitializeEx(None, COINIT_APARTMENTTHREADED)` with an RAII `ComGuard` that calls `CoUninitialize()` on `S_OK` / `S_FALSE` and tolerates `RPC_E_CHANGED_MODE` without uninitializing foreign apartment state.
    - `CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)` -> `SetPath` (installed `token-trace.exe`), `SetWorkingDirectory` (`%LOCALAPPDATA%\Programs\Token Trace`), `SetDescription` (`"Token Trace"`), `SetIconLocation` (installed `token-trace.exe`, `0`) -> `Interface::cast::<IPersistFile>()` -> `Save(&HSTRING::from(lnk_path), true)`.
- **Rationale**: Eliminates `powershell.exe` / `WScript.Shell` child-process creation (a major trigger for Windows Defender and third-party AV heuristic alerts during `npm postinstall`), completes in a few milliseconds, and accurately follows OneDrive Desktop Known Folder redirection (`C:\Users\<user>\OneDrive\Desktop`).
- **Alternatives considered**:
  - *Spawning `powershell.exe -NoProfile -Command "(New-Object -ComObject WScript.Shell)..."`*: Explicitly prohibited by plan §3 due to AV heuristics and ~400–800 ms PowerShell startup latency.
  - *Hand-encoding raw `[MS-SHLLINK]` binary bytes*: Brittle across Unicode/ItemIDList edge cases when Win32 `IShellLinkW` is already available in `windows 0.62.2`.

### 5. macOS `.app` bundle discovery, `/Applications` write probe, clean staging, and ad-hoc re-signing
- **Choice**:
  - Locate the enclosing `.app` bundle from `source_exe` by matching `<Bundle>.app/Contents/MacOS/<exe>` where `<Bundle>.app/Contents/Info.plist` exists. (If invoked from an unbundled raw binary on macOS, return a clear error instructing the caller to run `--install` from a packaged `Token Trace.app` bundle or npm distribution.)
  - Determine destination root by probing actual write access on `system_applications_dir` (`/Applications`) via creating and immediately deleting a hidden temporary directory `.token-trace-probe-<pid>-<nanos>`. Use `/Applications/Token Trace.app` when the probe succeeds; otherwise create `user_applications_dir` (`~/Applications`) if missing and use `~/Applications/Token Trace.app`.
  - If canonicalized source bundle == destination bundle, skip directory replacement and simply refresh `xattr -cr` and `codesign`. Otherwise stage a clean recursive copy at `<dest_parent>/.Token Trace.app.staging-<pid>` preserving Unix permissions and internal symlinks while skipping any `._*` AppleDouble entries.
  - Run `/usr/bin/xattr -cr <staged_app>` and `/usr/bin/codesign --force --deep --sign - <staged_app>` before swapping `<staged_app>` into `<dest_app>` (removing any previous `<dest_app>` cleanly and cleaning up `<staged_app>` on error). Allow an internal test-only option on `InstallOptions` to skip external `xattr`/`codesign` invocation only for synthetic non-Mach-O unit test fixtures on non-macOS hosts while running full `xattr` + `codesign` on real macOS bundle tests.
- **Rationale**: Checking POSIX mode bits alone is unreliable on macOS (`admin` group ACLs/sticky bits on `/Applications`); an actual filesystem create/delete probe is authoritative. Re-running `xattr -cr` and `codesign --force --deep --sign -` guarantees Apple Silicon (`arm64`) kernel code-signing enforcement never `SIGKILL`s the copied bundle.
- **Alternatives considered**:
  - *Prompting for `osascript` admin elevation when `/Applications` is read-only*: Breaks headless/--quiet `postinstall` flows and violates non-intrusive user-level fallback expectations.

### 6. Linux XDG installation with atomic binary swap and freedesktop `.desktop` entry
- **Choice**:
  - Resolve base data directory from `$XDG_DATA_HOME` (when non-empty) with fallback to `$HOME/.local/share`.
  - Write `<data_dir>/token-trace/token-trace` via a sibling temporary file (`chmod 0o755` via `std::os::unix::fs::PermissionsExt`) followed by `std::fs::rename` (preventing `ETXTBSY` if the installed Linux binary is currently running), and write `icon::icon_png_bytes()` to `<data_dir>/token-trace/icon.png` (`0o644`).
  - Write `<data_dir>/applications/token-trace.desktop` atomically via sibling temp file with standard Desktop Entry keys (`Type=Application`, `Name=Token Trace`, `Comment=Local AI compute telemetry and Token consumption analyzer`, `Exec=<quoted-if-needed-bin-path>`, `Icon=<icon-path>`, `Terminal=false`, `Categories=Development;Utility;`, `StartupWMClass=token-trace`).
- **Rationale**: Atomic `rename()` on Linux replaces in-use executables cleanly without `ETXTBSY`, embedded PNG bytes avoid fragile relative asset lookups, and `StartupWMClass=token-trace` links Wayland/X11 window icons to the launcher entry.

### 7. Platform npm package identity, `_npx` / unwritable detection, and `InstallPaths` test isolation
- **Choice**:
  - Provide pure `npm_package_for_target(os: &str, arch: &str) -> Option<&'static str>` covering all six `(windows|macos|linux) × (x86_64|aarch64)` targets plus `platform_npm_package() -> Option<&'static str>` evaluated for `std::env::consts::{OS, ARCH}`.
  - Implement `is_npx_cache_path(path: &Path) -> bool` by splitting on both `/` and `\` (and `Path::components`) so any `_npx` directory segment (case-insensitive on Windows, exact/ASCII case-insensitive cross-platform) matches across Windows, macOS, and Linux paths.
  - Implement `requires_desktop_install_fallback(exe_path: &Path) -> bool` returning `true` when `is_npx_cache_path(exe_path)` is true OR when the effective update parent directory (the `.app` bundle's parent directory on macOS, or `exe_path.parent()` on Windows/Linux) fails a write-permission probe.
  - Enforce **strict test isolation** by parameterizing all install and uninstall operations over an explicit `InstallPaths` struct:
    - Windows fields: `win_install_dir`, `win_start_menu_dir`, `win_desktop_dir`, `temp_dir`.
    - macOS fields: `macos_system_applications_dir`, `macos_user_applications_dir`.
    - Linux fields: `linux_xdg_data_dir`.
    - Production `main.rs` constructs `InstallPaths::resolve_host()?` exclusively during real CLI `--install` / `--uninstall` runs; tests construct `InstallPaths::for_test_root(temp_dir.path())` so `cargo test` **cannot** touch real host directories even by omission.
- **Rationale**: Directly satisfies §6.2 hard test-isolation guardrails while making cross-OS path layout, `.desktop` rendering, macOS bundle staging, and Windows COM `.lnk` creation 100% deterministic under `tempfile::TempDir`.

## Risks / Trade-offs

- **[`AttachConsole` clobbering redirected stdout/stderr pipes in CI or Node `execFileSync`]** → Mitigation: Inspect `GetStdHandle` + `GetFileType` before calling `AttachConsole(ATTACH_PARENT_PROCESS)`, skip `AttachConsole` when both handles are already valid, and restore any valid pre-existing handle via `SetStdHandle`; add an integration test on Windows verifying captured stdout/stderr across subprocess pipe and file redirections.
- **[Test accidentally mutating real host Start Menu, Desktop, or `/Applications`]** → Mitigation: Do not provide default host-path fallbacks inside core `install_with_paths` / `uninstall_with_paths` functions; require callers to pass an explicit `&InstallPaths` and test exclusively with `tempfile::TempDir`-rooted `InstallPaths`.
- **[Windows running binary lock during `--install` or in-place `--uninstall`]** → Mitigation: Detect self-path install as a no-op binary copy, fall back to renaming locked `token-trace.exe` -> `token-trace.exe.old` during upgrades, clean up `<current_exe>.old` silently on every startup, and handle self-uninstall file locks via `.old` rename fallback without failing exit status.
- **[macOS unbundled dev binary running `--install`]** → Mitigation: Validate that `source_exe` sits inside `<Name>.app/Contents/MacOS/` with `Contents/Info.plist` before installing on macOS, returning a clear actionable stderr message and non-zero exit code if invoked from `target/debug/token-trace` directly.

## Migration Plan

1. Add `[target.'cfg(windows)'.dependencies] windows = { version = "0.62", features = [...] }` to `crates/token-trace/Cargo.toml` and verify `Cargo.lock` updates cleanly offline without changing any third-party crate version.
2. Expose `icon_png_bytes()` in `crates/token-trace/src/icon.rs` and implement `cli.rs`, `win_console.rs`, and `desktop_install.rs`, re-exporting reusable APIs from `crates/token-trace/src/lib.rs`.
3. Wire `cleanup_current_exe_old()`, `parse_cli_args`, `attach_parent_console_for_cli()`, and CLI action handlers into `crates/token-trace/src/main.rs` while preserving `--verify-local [--json] [--reset-cache]` and GUI startup behavior identically.
4. Add unit and integration tests using `tempfile::TempDir`-isolated `InstallPaths` (plus subprocess CLI verification for `--version`, `--help`, unknown flags, and Windows pipe redirection) and run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, and `cargo build --release --locked --bin token-trace`.
5. Rollback (if ever needed before Change 2/3) is a clean revert of `crates/token-trace` with zero persistent state or schema migration impact.
