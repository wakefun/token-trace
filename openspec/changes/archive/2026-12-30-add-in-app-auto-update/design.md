# Design

## Context

See `proposal.md` (`## Why`) for motivation and `specs/auto-update/spec.md` plus `specs/desktop-ui/spec.md` for behavioral requirements.

Five codebase and build-pipeline facts shape the technical architecture:
1. **Change 1 (`add-native-desktop-install`) primitives already exist in `crates/token-trace/src/desktop_install.rs`**:
   - Compile-target identity: `platform_npm_package() -> Option<&'static str>` and `npm_package_for_target(os, arch)`.
   - Location & writability probes: `is_npx_cache_path(&Path)`, `probe_directory_writable(&Path)`, `requires_desktop_install_fallback(&Path)`, `find_enclosing_app_bundle(&Path)`, `old_executable_path(&Path)`, and `cleanup_old_executable_for(&Path)`.
   - Sandboxed desktop installation: `InstallPaths` (`resolve_host()` and `for_test_root(&Path)`), `InstallOptions` (`new(quiet)` and `run_macos_codesign`), `InstallOutcome` (`installed_exe`, `installed_bundle`, `used_user_applications_fallback`), and `install_with_paths(source_exe, paths, options)`. Notably, `install_macos_with_paths` discovers the enclosing `.app` bundle via `find_enclosing_app_bundle(source_exe)` (`<Name>.app/Contents/MacOS/<binary>` alongside `Contents/Info.plist`), so passing `<staged_dir>/package/Token Trace.app/Contents/MacOS/token-trace` reuses the exact macOS bundle staging, `._*` omission, `/Applications` -> `~/Applications` fallback, `xattr -cr`, and `codesign --force --deep --sign -` pipeline without duplication.
2. **Cross-compilation constraints in `.github/workflows/release.yml`**:
   - Linux ARM64 (`aarch64-unknown-linux-gnu`) compiles on `ubuntu-latest` with only `gcc-aarch64-linux-gnu` and `libc6-dev-arm64-cross` (no ARM64 OpenSSL headers and no cross CMake/NASM setup), while Windows ARM64 (`aarch64-pc-windows-msvc`) cross-compiles on `windows-latest` under `rust-version = "1.89"`.
   - `ureq 3.x` default features enable `rustls = ["rustls-no-provider", "_aws-lc-rs", "rustls-webpki-roots"]`, and `rustls 0.23.x` default features enable `aws_lc_rs` (`aws-lc-sys`), which requires CMake/NASM on several cross targets. Likewise, `native-tls` pulls `openssl-sys` on Linux, and `tar` default features pull `xattr`. Every added dependency MUST therefore use `default-features = false` where needed so **neither `openssl-sys` nor `aws-lc-sys`** enters `Cargo.lock`.
3. **Warm-startup `< 300ms` & `cpui` event-loop model**:
   - `TokenTraceApp::update(&mut self, app: &mut AppControl<'_>)` (`crates/token-trace/src/app.rs`) lazily spawns `EngineHandle` when `live_engine_enabled` is `true`, drains `EngineEvent`s via `try_recv()`, and flips `has_received_snapshot = true` inside `apply_snapshot`. Headless tests (`TokenTraceApp::with_snapshot` and `new_indexing_headless`) set `live_engine_enabled = false`.
   - Background workers wake the UI thread via `cpui::Waker` (`app.waker()`) and quit cleanly via `app.quit()` on `AppControl`.
4. **`AppSettings` persistence (`crates/token-trace-engine/src/settings.rs`)**:
   - `AppSettings` uses struct-level `#[serde(default)]` and atomic `.json.tmp` replacement (`save_settings_to`). Existing struct literals exist in `crates/token-trace-engine/src/settings.rs` (1 test site) and `crates/token-trace/tests/headless_ui.rs` (7 struct-literal test sites) and must be updated cleanly alongside backward-compatible deserialization tests.
5. **Titlebar width budget at `1024×680` minimum window size (`crates/token-trace/src/topbar.rs`)**:
   - At `.gap(10)`, existing titlebar controls consume ~`992px` horizontally, leaving only ~`32px` of margin at the `1024px` minimum width enforced by `main.rs` (`min_size(1024, 680)`) and verified by `tests/headless_ui.rs` (`topbar_renders_brand_logo_image_and_fits_minimum_window_width`). Adding an update notification capsule requires responsive horizontal compaction at narrow widths so `rect.x + rect.w <= 1024.0` holds for every control.

## Goals / Non-Goals

**Goals:**
- Deliver a pure-Rust, zero-telemetry npm Registry update checker and user-confirmed `.tgz` self-updater that compiles cleanly across all 6 release targets (`x86_64` & `aarch64` × Windows, macOS, Linux) under `rust-version = "1.89"` with zero `openssl-sys`, zero `aws-lc-sys`, and zero `tokio`.
- Enforce cryptographic and archive safety: `SHA-512` `dist.integrity` verification in memory **before** any gzip decompression or disk extraction, bounded `64 MiB` download and `128 MiB` unpacked size caps, and strict tar-slip / symlink-escape rejection.
- Preserve `< 300ms` warm startup by deferring automatic checks strictly until after the first analytics snapshot renders and enforcing a 6-hour persisted cooldown.
- Reuse Change 1's `desktop_install` primitives for `_npx` and unwritable-directory fallback, and isolate all HTTP, filesystem, installation, and process-relaunch side effects behind injectable test seams.

**Non-Goals:**
- Silent background `.tgz` downloading or silent background binary replacement without user confirmation.
- Creating `npm/` JS wrapper packages, modifying `scripts/package-macos-dmg.sh` or `.github/workflows/release.yml`, updating `README.md`, or bumping `[workspace.package].version` to `0.2.0` (all deferred to Change 3 `add-npm-distribution-and-release-v0-2-0`).
- Delta binary patching or pre-release channel opt-in UI (queries stable `/latest` dist-tag only).

## Decisions

### 1. Pure-Rust `ureq 3.6` + `rustls 0.23` (`ring` + `webpki-roots`) & zero-C-zlib/OpenSSL/AWS-LC dependency configuration
- **Choice**: Configure workspace and `token-trace` dependencies explicitly with `default-features = false` where native/AWS-LC defaults exist:
  ```toml
  ureq = { version = "3.6", default-features = false, features = [
      "rustls-no-provider",
      "rustls-webpki-roots",
      "json",
  ] }
  rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12"] }
  flate2 = { version = "1.2", default-features = false, features = ["rust_backend"] }
  tar = { version = "0.4", default-features = false }
  sha2 = "0.11"
  base64 = "0.23"
  semver = "1.0"
  ```
  Construct a shared `ureq::Agent` passing `Arc::new(rustls::crypto::ring::default_provider())` via `ureq::tls::TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::WebPki).unversioned_rustls_crypto_provider(crypto).build()`, with bounded timeouts (`10s` connect, `15s` response headers, `120s` body) and `User-Agent: token-trace/<CARGO_PKG_VERSION>` (containing zero host/user identifiers). Note `base64 = "0.23"` matches `ureq 3.6`'s transitive `base64 0.23.1`, avoiding duplicate `base64` versions in `Cargo.lock`, and every crate's MSRV is `<= 1.88` (within workspace `rust-version = "1.89"`).
- **Rationale**: `ring 0.17` compiles cleanly with standard `gcc-aarch64-linux-gnu` and MSVC ARM64 tools already installed in `.github/workflows/release.yml`, requiring zero OpenSSL headers, zero CMake, and zero NASM, while `flate2` `rust_backend` (`miniz_oxide`) and `tar` (`default-features = false`) avoid `libz-sys` and `xattr`.
- **Alternatives considered**:
  - *`ureq = "3"` with default `rustls` feature*: Pulls `aws-lc-rs` / `aws-lc-sys`, breaking ARM64 cross-compilation without CMake/NASM.
  - *`reqwest` + `tokio`*: Adds an entire async runtime for two occasional HTTP GET requests, increasing binary size and compile time unnecessarily.
  - *`native-tls`*: Pulls `openssl-sys` on Linux, breaking `aarch64-unknown-linux-gnu` CI builds.

### 2. npm Registry metadata resolution, SemVer comparison, and dual-stage mirror fallback
- **Choice**:
  - Represent registry configuration as `UpdaterEndpoints { primary_base: String, mirror_base: String }` defaulting to `"https://registry.npmjs.org"` and `"https://registry.npmmirror.com"`.
  - Resolve the platform package via `platform_npm_package()` (e.g., `@token-trace/win32-x64`). Fetch `<primary_base>/<package>/latest`; on any transport/TLS/timeout error, non-200 HTTP status, or JSON parse failure, automatically retry against `<mirror_base>/<package>/latest`.
  - Parse `{ version, dist: { tarball, integrity } }`:
    - Parse both `running_version` (`env!("CARGO_PKG_VERSION")`) and `remote_version` with `semver::Version::parse`. Report `UpdateCheckOutcome::Available(ReleaseInfo)` only when `remote_version > running_version`; otherwise report `UpdateCheckOutcome::UpToDate`.
    - Parse `dist.integrity` upfront before reporting an update (or before downloading): extract the `sha512-<base64>` Subresource Integrity token (supporting standard single-token or whitespace-separated multi-token SRI strings, rejecting empty, non-`sha512-`, or non-64-byte decoded digests).
    - Enforce HTTPS URLs for `dist.tarball` in production while permitting `http://127.0.0.1:<port>` / `http://[::1]:<port>` loopback URLs when custom test endpoints are configured.
  - **Tarball download mirror fallback**: When downloading `release.tarball_url` fails (connection error, timeout, mid-stream IO error, or non-200 status) and `release.source` was the primary registry, query `<mirror_base>/<package>/latest` (accepting it only if `mirror.version == release.version`), then download from `mirror.dist.tarball` while verifying against the **pinned `release.expected_sha512`** digest.
- **Rationale**: Users behind restricted networks frequently experience timeouts on `registry.npmjs.org` or `files.pythonhosted`/`npmjs` CDNs while `registry.npmmirror.com` succeeds; pinning the `SHA-512` digest ensures mirror fallback cannot downgrade or tamper with binary contents.
- **Alternatives considered**:
  - *Rewriting tarball URLs via string replacement*: Fragile because npmmirror tarball paths (`cdn.npmmirror.com/packages/...`) differ structurally from `registry.npmjs.org/@token-trace/.../-/...tgz`; fetching mirror metadata for `dist.tarball` uses the mirror's authoritative CDN URL.

### 3. Bounded in-memory `.tgz` streaming, mandatory pre-extraction `SHA-512`, and hardened tar extraction
- **Choice**:
  1. **Bounded streaming (`MAX_TARBALL_BYTES = 64 MiB`)**: Check `Content-Length` if present (abort immediately if `> 64 MiB`). Stream response body chunks (`32 KiB` buffer) via `Read::take((MAX_TARBALL_BYTES + 1) as u64)` into a `Vec<u8>`, emitting `UpdateEvent::DownloadProgress { downloaded_bytes, total_bytes }` every `>= 64 KiB` (and on completion) and waking `cpui::Waker`. If `buf.len() > MAX_TARBALL_BYTES`, abort immediately with an oversized-archive error.
  2. **Mandatory pre-extraction `SHA-512` check**: Compute `let actual = sha2::Sha512::digest(&tgz_bytes);` over the complete in-memory `.tgz` slice and verify `actual.as_slice() == release.expected_sha512.as_slice()` **before** constructing `GzDecoder` or creating any staging files. Any mismatch aborts immediately in memory with zero extracted disk artifacts.
  3. **Tar-slip-safe manual unpacking (`MAX_EXTRACTED_BYTES = 128 MiB`)**:
     - Create an isolated staging directory (`StagingGuard` RAII wrapper that deletes the directory on drop unless explicitly committed/cleaned up) inside a configurable staging root (`std::env::temp_dir()` in production, `TempDir` in tests).
     - Iterate `tar::Archive::new(flate2::read::GzDecoder::new(Cursor::new(&tgz_bytes))).entries()?` entry by entry (never calling `Archive::unpack` directly):
       - Reject any entry whose `path()` contains `Component::ParentDir` (`..`), `Component::RootDir`, or `Component::Prefix`, or whose first normal component is not `"package"`.
       - Skip any entry whose filename starts with `"._"` (AppleDouble metadata sidecars).
       - Allow only `EntryType::Regular`, `EntryType::Directory`, and `EntryType::Symlink` (rejecting `HardLink`, `Char`, `Block`, `Fifo`, and continuous/unknown special types).
       - For `EntryType::Symlink`, require a relative `link_name()` and lexically verify that resolving `entry_parent.join(&link_target)` without following outside links remains strictly inside `<stage_dir>/package`.
       - Stream regular files with `Read::take` tracking cumulative unpacked bytes against `MAX_EXTRACTED_BYTES`, and preserve Unix executable bits (`0o755`) where `header.mode()` marks execution or on the canonical binary path.
     - Validate expected target payload layout inside `<stage_dir>/package`:
       - Windows payload: `package/bin/token-trace.exe`
       - macOS payload: `package/Token Trace.app` containing `Contents/Info.plist` and `Contents/MacOS/token-trace`
       - Linux payload: `package/bin/token-trace` (`0o755`)
- **Rationale**: In-memory pre-extraction `SHA-512` completely eliminates parser-differential and malicious-gzip/tar attacks from unauthenticated mirrors (for a ~4 MB `.tgz`, buffering in RAM costs ~4 MB transiently), while explicit tar entry validation still guards against malformed/accidental path traversal in archives.
- **Alternatives considered**:
  - *Streaming tar extraction while hashing on the fly*: Writes unverified files to disk before the final `SHA-512` digest is known, violating §4.1's strict pre-extraction verification requirement.

### 4. Per-OS atomic hot-swap, `_npx` / read-only fallback via `desktop_install`, and injectable relaunch
- **Choice**:
  - Define an injectable `UpdateRuntime` / `ApplyContext` containing:
    - `current_exe: PathBuf`
    - `target_os: UpdaterPlatform` (defaults to host compile target; overridable in unit tests so Windows/Linux/macOS staging and hot-swap logic can be unit-tested deterministically)
    - `install_paths: InstallPaths` (`InstallPaths::resolve_host()?` in production, `InstallPaths::for_test_root(...)` in tests)
    - `install_options: InstallOptions` (`InstallOptions::new(true)` in production; `run_macos_codesign: false` for synthetic non-Mach-O test fixtures)
    - `launcher: Arc<dyn ProcessLauncher>` where `enum RelaunchTarget { Executable(PathBuf), MacOsBundle(PathBuf) }`
  - **Execution flow**:
    1. If `requires_desktop_install_fallback(&ctx.current_exe)` is `true` (`_npx` cache path or unwritable parent directory):
       - Invoke `desktop_install::install_with_paths(&staged_payload.executable_path, &ctx.install_paths, &ctx.install_options)?`.
       - Select `RelaunchTarget::MacOsBundle(bundle)` if `outcome.installed_bundle` is `Some(bundle)`, else `RelaunchTarget::Executable(outcome.installed_exe)`.
    2. Otherwise perform in-place hot-swap:
       - **Windows**: Copy staged `token-trace.exe` to `<exe_dir>/.token-trace-new-<pid>.exe.tmp`; call `cleanup_old_executable_for(&ctx.current_exe)`; rename `ctx.current_exe` -> `old_executable_path(&ctx.current_exe)`; rename `.tmp` -> `ctx.current_exe` (rolling back `.old` -> `ctx.current_exe` if the second rename fails); select `RelaunchTarget::Executable(ctx.current_exe.clone())`.
       - **macOS**: If `find_enclosing_app_bundle(&ctx.current_exe)` returns `Some(target_bundle)`, stage `package/Token Trace.app` into `<bundle_parent>/.Token Trace.app.updating-<pid>` (omitting `._*`, preserving permissions/symlinks, ensuring `Contents/MacOS/token-trace` is `0755`), run `/usr/bin/xattr -cr` and `/usr/bin/codesign --force --deep --sign -` when `install_options.run_macos_codesign` is enabled, rotate `target_bundle` to `.Token Trace.app.backup-<pid>`, rename updating bundle -> `target_bundle` (rolling back backup on error), remove backup, and select `RelaunchTarget::MacOsBundle(target_bundle)`. (If running an unbundled raw Mach-O binary in a writable folder, perform the Unix `0755` sibling temp rename and `RelaunchTarget::Executable`.)
       - **Linux**: Copy staged `token-trace` to `<exe_dir>/.token-trace-new-<pid>.tmp`, set permissions `0o755`, `std::fs::rename(&tmp, &ctx.current_exe)` atomically, and select `RelaunchTarget::Executable(ctx.current_exe.clone())`.
    3. Clean up the temporary extraction directory, invoke `ctx.launcher.launch(&relaunch_target)?` (production `SystemProcessLauncher` spawns `Command::new(exe)` detached with empty args on Windows/Linux or `Command::new("/usr/bin/open").arg("-n").arg(bundle)` on macOS), and send `UpdateEvent::RestartReady(relaunch_target)` to the UI thread.
    4. `TokenTraceApp::update` receives `UpdateEvent::RestartReady` and calls `app.quit()` on `cpui::AppControl` (when `quit_on_restart` is enabled in live desktop mode, or records `restart_requested = true` in headless tests).
- **Rationale**: Reusing `install_with_paths` guarantees 100% behavioral parity between `npx @token-trace/app@latest --install` and in-app self-update from an `_npx` session, while `ProcessLauncher` + `InstallPaths` injection makes every hot-swap and fallback branch testable inside `tempfile::TempDir` with zero real child GUI processes.
- **Alternatives considered**:
  - *Calling `std::process::exit(0)` directly on the worker thread*: Bypasses `cpui` window teardown, skips `Drop` handlers (`settings.json` / staging cleanup), and makes in-process restart tests impossible.

### 5. Warm-startup `< 300ms` deferral, background worker channel, and `AppSettings` extension
- **Choice**:
  - Extend `AppSettings` in `crates/token-trace-engine/src/settings.rs` with:
    ```rust
    pub auto_check_updates: bool,
    pub last_update_check_ms: Option<i64>,
    ```
    with `AppSettings::default()` setting `auto_check_updates: true` and `last_update_check_ms: None`. Because `AppSettings` already carries struct-level `#[serde(default)]`, existing `settings.json` files lacking these keys automatically deserialize with `auto_check_updates = true` and `last_update_check_ms = None`.
  - Add `UpdaterController` (lightweight `std::sync::mpsc::Receiver<UpdateEvent>` + job generation counter so stale responses are ignored if a newer check starts) on `TokenTraceApp`, with `auto_update_startup_checked: bool` initialized to `false`.
  - In `TokenTraceApp::update(&mut self, app: &mut AppControl<'_>)`:
    1. Drain `EngineHandle` events and apply any incoming `AnalyticsSnapshot` **first**.
    2. Only when `self.live_engine_enabled && self.has_received_snapshot && !self.auto_update_startup_checked`:
       - Set `self.auto_update_startup_checked = true`.
       - Evaluate `should_run_auto_update_check(&self.settings, now_ms)` (`settings.auto_check_updates` is `true` AND `last_update_check_ms` is `None` or `now_ms.saturating_sub(last_ms) >= 21_600_000`).
       - When due, record `self.settings.last_update_check_ms = Some(now_ms)` (persisting to `settings.json` so rapid app restarts within 6 hours do not hammer the registry) and spawn a single `std::thread` running the metadata check and waking `app.waker()`.
    3. Drain `UpdaterController` events in `App::update` (updating `self.update_state`, persisting `last_update_check_ms` on manual checks as well, and calling `app.quit()` upon `UpdateEvent::RestartReady`).
- **Rationale**: Zero threads, TLS initialization, or socket syscalls run during initial window creation, disk-cache hydration, or first-frame snapshot build, preserving the sub-300ms warm startup contract while avoiding `tokio`.

### 6. Chinese-first `cpui` UI state machine and `1024×680` responsive titlebar fit
- **Choice**:
  - Model UI state explicitly on `TokenTraceApp` via `UpdateUiState`:
    - `Idle`
    - `Checking`
    - `UpToDate`
    - `Available(ReleaseInfo)`
    - `Downloading { release: ReleaseInfo, downloaded_bytes: u64, total_bytes: Option<u64> }`
    - `VerifyingAndApplying { release: ReleaseInfo }`
    - `Restarting { release: ReleaseInfo, target: RelaunchTarget }`
    - `Failed { release: Option<ReleaseInfo>, message: String }`
  - **Responsive Integrated Titlebar (`crates/token-trace/src/topbar.rs`)**:
    - When `app.available_update_release()` returns `Some(release)` (across `Available`, `Downloading`, `VerifyingAndApplying`, or `Failed { release: Some(_), .. }`), render a prominent clickable button in the titlebar right after `ui.spacer()`: `ui.button(format!("有新版本 v{}", release.version)).primary().small().icon(IconName::Download)` (clicking opens `ui.open_dialog("auto-update")`), without ever opening the dialog automatically.
    - Compute `let (win_w, _) = ui.window_size();` and `let usable_w = win_w - pad_left - pad_right;`. When `usable_w < 1180.0` (covering the `1024×680` minimum viewport with or without native OS titlebar caption button insets), switch the titlebar row to compact density:
      - Row `.gap(6)` instead of `.gap(10)`.
      - Concise status pill label (`"监听中"` / `"离线"` / `"索引中"`) with tighter `.px(7)`.
      - Concise export button labels (`"CSV"` and `"JSON"`, keeping `IconName::Download` / `IconName::FileJson` and full descriptive tooltips), while keeping `"Token Trace"`, `"v<version>"`, `"数据概览"`, `"请求追踪"`, `"有新版本 vX.Y.Z"`, `"刷新"`, `K/M` / `万/亿`, `"跟随系统"` / `"浅色"` / `"深色"`, and `"设置"` labels unchanged.
      - At `usable_w >= 1180.0` (e.g., default `1380×880` and standard test `1360×860`), retain `.gap(10)` and full `"实时监听中"`, `"导出 CSV"`, and `"导出 JSON"` labels.
  - **Settings Sheet (`crates/token-trace/src/settings_sheet.rs`)**:
    - Add a `软件更新` section card displaying:
      - Current version badge (`concat!("v", env!("CARGO_PKG_VERSION"))`) and live status label (`未检查` / `检查中…` / `已是最新版本` / `发现新版本 vX.Y.Z` / `更新检查失败: …`).
      - `ui.switch(&mut next_auto_check, "自动检查更新")` persisting immediately to `settings.json`.
      - `ui.button("立即检查更新").outline().small().icon(IconName::Refresh)` (disabled while `Checking`, `Downloading`, or `VerifyingAndApplying`), plus a primary `ui.button(format!("更新至 v{}", release.version)).primary().small()` button when a release is available that opens `ui.open_dialog("auto-update")`.
  - **Update Dialog (`crates/token-trace/src/update_dialog.rs`, `ui.dialog("auto-update")`)**:
    - Displays current version vs. target version (`v<current> → v<new>`), platform package name, and whether the update will hot-swap in place or install to the user's desktop applications directory (`_npx` / read-only notice).
    - `Available`: renders `"下载并重启更新"` (primary) and `"稍后"` (outline).
    - `Downloading`: renders `ui.progress(fraction).w_fill()` and tabular byte progress (`已下载 X.XX MB / Y.YY MB`), disabling duplicate download triggers.
    - `VerifyingAndApplying`: renders `ui.spinner()` and `"正在校验 SHA-512 完整性并替换应用文件…"`.
    - `Failed`: renders a danger alert box with the Chinese error description plus `"重试"` and `"关闭"` actions.
- **Rationale**: Keeps update discovery calm and non-disruptive during telemetry analysis, requires explicit user intent before downloading ~4 MB binaries, and guarantees zero horizontal clipping at `1024×680`.

## Risks / Trade-offs

- **[`ureq` or `rustls` accidentally pulling `aws-lc-sys` or `openssl-sys` via default features]** → Mitigation: Set `default-features = false` on both `ureq` and `rustls` (and `flate2` / `tar`), configure `rustls::crypto::ring::default_provider()` explicitly, and verify via `cargo tree` across host and ARM64 targets (`--target aarch64-unknown-linux-gnu`, `--target aarch64-pc-windows-msvc`) that neither `openssl-sys` nor `aws-lc-sys` appears anywhere in the dependency graph.
- **[Titlebar horizontal overflow at `1024×680` when update capsule is visible]** → Mitigation: Apply responsive compact spacing/labels in `render_title_bar` when `usable_w < 1180.0`, and add an explicit `1024×680` `cpui-test` regression assertion in `tests/headless_ui.rs` verifying `rect.x + rect.w <= 1024.0` and clickability for the update capsule, theme button, and `设置` button.
- **[Tampered or truncated mirror `.tgz` or malicious archive paths]** → Mitigation: Buffer bounded `<= 64 MiB` `.tgz` bytes in RAM, verify exact 64-byte `SHA-512` `dist.integrity` before gzip/tar parsing, and manually validate every tar entry against `..`, root/prefix components, hardlinks, special files, `._*` sidecars, and escaping symlinks inside an RAII-cleaned temporary directory.
- **[Windows locked `.exe` during in-place self-update or `_npx` cache deletion]** → Mitigation: Detect `_npx` and unwritable directories via `requires_desktop_install_fallback` and delegate to `desktop_install::install_with_paths`; on writable Windows installs, rotate running `<exe>` -> `<exe>.old` (cleaned up automatically on next startup by Change 1's `cleanup_current_exe_old()`) with rollback if moving the new `.exe` fails.
- **[Automated tests leaking real HTTP traffic, spawning GUI processes, or mutating host shortcuts]** → Mitigation: Bind local `std::net::TcpListener::bind("127.0.0.1:0")` mock HTTP servers in tests, pass `TempDir`-rooted `InstallPaths::for_test_root`, and inject a recording `ProcessLauncher` mock rather than calling `SystemProcessLauncher`.

## Migration Plan

1. Add pure-Rust update dependencies (`ureq`, `rustls`, `flate2`, `tar`, `sha2`, `base64`, `semver`) to `Cargo.toml` / `crates/token-trace/Cargo.toml` and verify via `cargo tree` that `openssl-sys` and `aws-lc-sys` are completely absent and MSRV `<= 1.89` holds.
2. Extend `AppSettings` in `crates/token-trace-engine/src/settings.rs` with `auto_check_updates` (`true`) and `last_update_check_ms` (`None`), updating existing struct literals and adding backward-compatibility tests.
3. Implement `crates/token-trace/src/updater.rs` (registry client + mirror fallback, SemVer & `SHA-512` SRI parser, bounded download with progress + tarball mirror fallback, pre-extraction `SHA-512` verification, hardened tar staging, per-OS hot-swap + `desktop_install::install_with_paths` fallback, `ProcessLauncher` trait, and `UpdaterController` background worker).
4. Wire deferred post-snapshot scheduling and event handling into `state.rs` and `app.rs`, add `update_dialog.rs`, update `topbar.rs` (including narrow-viewport compaction) and `settings_sheet.rs`, and re-export public updater types in `lib.rs`.
5. Add comprehensive loopback-HTTP, archive-security, hot-swap/fallback, and `1024×680` `headless_ui` tests, then verify `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, and `cargo build --release --locked --bin token-trace`.
6. Rollback (if ever needed prior to Change 3) reverts the updater modules, `AppSettings` fields (ignored safely by older builds), and Cargo dependency additions without affecting local telemetry databases or index caches.
