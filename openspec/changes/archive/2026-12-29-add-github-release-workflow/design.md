# Design

## Context

`token-trace` is a 4-crate pure-Rust Cargo workspace (`resolver = "3"`, `edition = "2024"`, `rust-version = "1.89"`, `version = "0.1.0"`, committed `Cargo.lock`) producing the native desktop/CLI executable `token-trace` (`crates/token-trace/src/main.rs`, configured with `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` and `--verify-local [--json] [--reset-cache]`). Currently `.github/` does not exist (`See proposal.md - Why`).

Direct inspection of `Cargo.toml`, `Cargo.lock`, Cargo target trees, and crate `build.rs` scripts across all six required target triples reveals three critical properties that shape our cross-platform CI design:

1. **Single Bundled C Dependency (`libsqlite3-sys`)**: Across all six targets, `rusqlite = { version = "0.34", features = ["bundled"] }` (`libsqlite3-sys v0.32.0`) is the **only** crate that compiles C code (`sqlite3.c` via `cc v1.16.0`). There are no OpenSSL, CMake, bindgen/libclang, or `protoc` build dependencies.
2. **Zero External Non-glibc Link Dependencies on Linux**: Although `cpui = "0.4.3"` pulls in `winit v0.30.13`, `softbuffer v0.4.8`, and `fontconfig v0.11.0`, every Linux display and font binding enables runtime `dlopen` (`wayland-sys [client,dlopen]`, `yeslogic-fontconfig-sys [dlopen]`, `tiny-xlib [dlopen]`, `x11rb [dl-libxcb]`, `x11-dl`, `xkbcommon-dl`; `wayland-backend` omits `log` so its C shim is disabled; `atspi` uses pure-Rust `zbus`). Consequently, linking `token-trace` on Linux links **only** standard glibc (`libc`, `libm`, `libdl`, `libpthread`)—no target `-dev` system libraries (`libwayland-dev`, `libx11-dev`, `libfontconfig1-dev`, `libxkbcommon-dev`) are linked at build time.
3. **One Minor Cross-Platform Warning in Source**: Inspecting all `#[cfg(windows)]` / `#[cfg(not(windows))]` sites across `crates/` shows clean POSIX paths everywhere except `crates/token-trace-providers/src/safe_fs.rs` (`decode_file_uri_to_native_path`), where `let mut native = format!("{drive}{rest}");` is only mutated inside `#[cfg(windows)]` and would emit an `unused_mut` compiler warning on macOS and Linux builds.

## Goals / Non-Goals

**Goals:**
- Deliver all release automation in a **single** `.github/workflows/release.yml` file meeting every requirement in `specs/release-automation/spec.md`.
- Guarantee out-of-the-box execution on **both public and private GitHub repositories** (including personal/free-tier private repositories where ARM-hosted Linux/Windows runner pools may be unavailable or disabled) with **zero external secrets**.
- Prevent subtle cross-compilation defects (such as host/target MSVC `LNK1112` collisions, host `x86_64` `pkg-config` `libdir` paths baked into `aarch64` Linux binaries, macOS `._*` AppleDouble tar entries, or mislabeled architecture binaries).
- Ship compact, symbol-stripped release executables with fast CI compile times via `[profile.release]` and per-target Cargo caching.

**Non-Goals:**
- Adding separate PR/push CI workflows (`ci.yml`, `lint.yml`) beyond `.github/workflows/release.yml`.
- Configuring paid Apple Developer ID signing/notarization or Windows Authenticode EV certificates.
- Introducing Docker-in-Docker / QEMU emulation (`cross-rs`) or `.msi` / `.deb` / `.rpm` / `.dmg` installer wrappers.

## Decisions

### 1. Standard Hosted Runner & Cross-Compilation Strategy for All 6 Targets

**Decision:** Build all 6 targets on the three universally available GitHub-hosted `-latest` runner families (`windows-latest`, `macos-latest`, `ubuntu-latest`), pairing 3 native builds with 3 lightweight, toolchain-native cross-compilations:

| Target Triple | Runner (`runs-on`) | Build Mode | Toolchain & Linker Configuration |
| :--- | :--- | :--- | :--- |
| `x86_64-pc-windows-msvc` | `windows-latest` (`x64`) | Native | Default VS Enterprise x64 MSVC discovered automatically by `rustc` and `cc` (`find-msvc-tools`). |
| `aarch64-pc-windows-msvc` | `windows-latest` (`x64`) | Cross (`x64` → `arm64`) | `rustup` target `aarch64-pc-windows-msvc` + VS `HostX64\arm64` `cl.exe`/`link.exe` & Windows SDK `arm64` libs resolved per-invocation by `find-msvc-tools v0.1.18` (with an idempotent `vswhere` check ensuring `Microsoft.VisualStudio.Component.VC.Tools.ARM64` is present). Leave `VCINSTALLDIR` unset so host `x64` proc-macros/build-scripts and target `arm64` `sqlite3.c`/binary linking use isolated `LIB` environments and never hit `LNK1112`. |
| `aarch64-apple-darwin` | `macos-latest` (`arm64`) | Native | Native Apple Silicon `clang` + Xcode SDK with `MACOSX_DEPLOYMENT_TARGET=11.0`. |
| `x86_64-apple-darwin` | `macos-latest` (`arm64`) | Cross (`arm64` → `x86_64`) | `rustup` target `x86_64-apple-darwin` + Apple's multi-arch `clang` (`--target=x86_64-apple-darwin` passed automatically by `cc`) linking against universal (`arm64` + `x86_64`) macOS SDK `.tbd` framework stubs (`AppKit`, `CoreFoundation`, `CoreGraphics`, `CoreText`, `Foundation`, `IOSurface`, `QuartzCore`) with `MACOSX_DEPLOYMENT_TARGET=11.0`. |
| `x86_64-unknown-linux-gnu` | `ubuntu-latest` (`x64`) | Native | Native Ubuntu `gcc` and glibc; all X11/Wayland/Fontconfig libraries are `dlopen`'d at runtime. |
| `aarch64-unknown-linux-gnu` | `ubuntu-latest` (`x64`) | Cross (`x64` → `arm64`) | Install `gcc-aarch64-linux-gnu` and `libc6-dev-arm64-cross` via `apt-get`; set `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`, `CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc`, and `AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar`. Keep `PKG_CONFIG_ALLOW_CROSS` **unset** so `x11-dl` and `tiny-xlib` record `libdir = None` and load `libX11.so.6` from the target ARM64 dynamic linker path rather than baking `/usr/lib/x86_64-linux-gnu`. |

**Alternatives considered:**
- *Native ARM64 runners (`ubuntu-24.04-arm`, `windows-11-arm`) plus deprecated Intel macOS (`macos-13`)*: `macos-13` is retired/deprecated on GitHub Actions while `macos-latest` is Apple Silicon; `windows-11-arm` and `ubuntu-24.04-arm` can fail to schedule on private free-tier accounts or restricted org policies. Using `windows-latest`, `macos-latest`, and `ubuntu-latest` works identically on every GitHub repository tier.
- *`cross-rs` / QEMU Docker containers for `aarch64-unknown-linux-gnu`*: Adds container pull latency and Docker dependency when our Linux dependency graph links zero external non-glibc shared libraries and needs only `aarch64-linux-gnu-gcc` (~20s `apt-get` install).
- *Global `ilammy/msvc-dev-cmd` (`vcvarsall.bat x64_arm64`) on Windows ARM64*: Overriding `LIB` and `VCINSTALLDIR` process-wide risks feeding ARM64 CRT/SDK paths into host `x86_64` `build.rs` and proc-macro link steps, whereas `rustc` and `cc v1.16.0` (`find-msvc-tools v0.1.18`) natively probe `HostX64\x64` for host crates and `HostX64\arm64` for `aarch64-pc-windows-msvc` target compilation when `VCINSTALLDIR` is clean.

### 2. Archive Packaging Format, Deterministic Asset Naming & macOS Standalone Binary Choice

**Decision:**
- **Tag-Independent Deterministic Filenames**:
  - `token-trace-windows-x86_64.zip` (`token-trace.exe`)
  - `token-trace-windows-aarch64.zip` (`token-trace.exe`)
  - `token-trace-macos-x86_64.tar.gz` (`token-trace`, mode `0755`)
  - `token-trace-macos-aarch64.tar.gz` (`token-trace`, mode `0755`)
  - `token-trace-linux-x86_64.tar.gz` (`token-trace`, mode `0755`)
  - `token-trace-linux-aarch64.tar.gz` (`token-trace`, mode `0755`)
  - `SHA256SUMS.txt` (6 lines sorted with `LC_ALL=C`, standard `<sha256>  <filename>` two-space format compatible with both `sha256sum -c` and `shasum -a 256 -c`).
  Omitting the version string from asset filenames provides permanent `/releases/latest/download/token-trace-<os>-<arch>.<ext>` URLs and ensures identical filenames between `v*` tag releases and branch `workflow_dispatch` dry-runs.
- **Flat Single-Binary Root Layout & Clean macOS Tarballs**: Place only the executable (`token-trace.exe` or `token-trace`) at the archive root so `tar -xzf token-trace-*.tar.gz -C ~/.local/bin` or `Expand-Archive` extracts directly into `PATH` directories without polluting them with `README.md` or nested subdirectories. Export `COPYFILE_DISABLE=1` before running `tar` on macOS so BSD `tar` never writes `._token-trace` AppleDouble extended-attribute entries.
- **Standalone Executable in `.tar.gz` on macOS (Rather Than Unsigned `.app` Bundle)**:
  1. `token-trace` operates both as a foreground `cpui`/`winit` GUI application (which automatically activates `NSApplicationActivationPolicyRegular` when launched as a bare binary on macOS) and as a CLI verification tool (`token-trace --verify-local --json`).
  2. With zero Apple Developer ID certificate or notarization secrets in CI, browser-downloaded unsigned `.app` bundles trigger macOS Gatekeeper's `"Token Trace.app is damaged and can't be opened"` quarantine rejection in Finder, whereas a `.tar.gz` standalone executable follows standard Rust developer-tool distribution (`ripgrep`, `fd`, etc.) and works cleanly from terminal or `PATH`.
  3. The repository currently has no macOS `.icns` icon asset or `Info.plist` resource bundle; wrapping a bare executable without signed bundle resources adds friction without UX benefit.

**Alternatives considered:**
- *Unsigned `Token Trace.app` inside `.dmg` or `.zip` on macOS*: Degrades CLI ergonomics (`--verify-local`), lacks `.icns` assets, and hits stricter Finder Gatekeeper UX when un-notarized.
- *Including `LICENSE` / `README.md` inside archives*: Note that no root `LICENSE` file currently exists on disk (referencing it unconditionally would fail CI), and bundling `README.md` at archive root clobbers files when users extract directly into `~/.local/bin`.

### 3. Three-Job Least-Privilege Pipeline (`build` → `bundle` → `publish`) & Binary Verification

**Decision:** Structure `.github/workflows/release.yml` into three sequential jobs under workflow-level `permissions: contents: read` and `concurrency: { group: release-${{ github.ref }}, cancel-in-progress: ${{ !startsWith(github.ref, 'refs/tags/v') }} }`:

1. **`build` (`permissions: contents: read`, 6-target matrix, `fail-fast: false`)**:
   - Installs platform cross-toolchains, `dtolnay/rust-toolchain@stable` (`targets: ${{ matrix.target }}`) with an explicit MSRV `>= 1.89` check, and `Swatinem/rust-cache@v2` keyed by `key: ${{ matrix.target }}` so `x86_64` and `aarch64` legs sharing an OS runner label never collide in cache storage.
   - Runs `cargo build --release --locked --bin token-trace --target ${{ matrix.target }}`.
   - **Binary Architecture Header Verification (all 6 legs)**: Parses PE COFF Machine header bytes on Windows (`0x8664` for `x86_64`, `0xAA64` for `aarch64`), `lipo -archs` on macOS (`x86_64` vs `arm64`), and `readelf -h` on Linux (`Advanced Micro Devices X86-64` vs `AArch64`), failing immediately on any mismatch.
   - **Native Runtime Smoke Verification (3 native legs)**: Invokes `token-trace --verify-local --json` on `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, and `x86_64-unknown-linux-gnu` (redirecting stdout and asserting exit code `0` plus `"total_requests"` in JSON output).
   - Packages `dist/${{ matrix.asset_name }}` and uploads `release-${{ matrix.asset_name }}` via `actions/upload-artifact@v4` (`if-no-files-found: error`).
2. **`bundle` (`needs: build`, `runs-on: ubuntu-latest`, `permissions: contents: read`)**:
   - Downloads all `release-*` artifacts via `actions/download-artifact@v4` (`merge-multiple: true`), asserts all 6 expected archive filenames exist and are non-empty, generates `SHA256SUMS.txt` (`LC_ALL=C`), verifies `sha256sum -c SHA256SUMS.txt`, and uploads the consolidated 7-file `token-trace-release-assets` workflow artifact (`6` archives + `SHA256SUMS.txt`).
   - On `workflow_dispatch` runs outside `refs/tags/v*`, the pipeline terminates cleanly here with all 7 release files available in the workflow run's Artifacts and zero write permissions ever granted.
3. **`publish` (`needs: bundle`, `if: startsWith(github.ref, 'refs/tags/v')`, `runs-on: ubuntu-latest`, `permissions: contents: write`)**:
   - Downloads `token-trace-release-assets`, re-verifies `sha256sum -c SHA256SUMS.txt`, emits a non-fatal `::warning::` annotation if `${GITHUB_REF_NAME#v}` differs from `[workspace.package].version` in `Cargo.toml`, and uses GitHub's pre-installed first-party `gh` CLI (`GH_TOKEN: ${{ github.token }}`) to publish idempotently:
     - If `gh release view "$TAG" --repo "$GITHUB_REPOSITORY"` succeeds: runs `gh release upload "$TAG" dist/* --clobber --repo "$GITHUB_REPOSITORY"`, updating assets without erasing existing release notes.
     - Otherwise: runs `gh release create "$TAG" dist/* --repo "$GITHUB_REPOSITORY" --verify-tag --title "$TAG" --generate-notes` (adding `--prerelease` automatically when `$TAG` contains `-`, e.g., `v0.1.0-rc.1`).

**Alternatives considered:**
- *Uploading release assets directly from each `build` matrix leg*: Requires granting `contents: write` to all 6 build runners and leaves broken half-populated GitHub Releases whenever one target fails mid-build.
- *Third-party release action (`softprops/action-gh-release`) in `publish`*: Works well, but invoking GitHub's built-in `gh release` CLI eliminates third-party Action code execution inside the sole `contents: write` job.

### 4. Cargo `[profile.release]` Tuning & Cross-Platform Warning Hygiene

**Decision:**
- Add `[profile.release]` to root `Cargo.toml`:
  ```toml
  [profile.release]
  lto = "thin"
  codegen-units = 1
  strip = "symbols"
  ```
  `lto = "thin"` and `codegen-units = 1` optimize `cpui`'s CPU rasterizer, font shaping (`harfrust`/`skrifa`), and `proto_wire` tight loops while compiling in parallel across cores with modest linker memory and zero cross-language LLVM linker-plugin coupling (`sqlite3.c` compiles independently via `cc`). `strip = "symbols"` delegates symbol stripping directly to Cargo/rustc (`-Wl,--strip-all` on GNU ELF including cross-compiled `aarch64-unknown-linux-gnu`, Mach-O strip on Apple `arm64`/`x86_64`, and lean symbol-free `.exe` output on MSVC).
- Refactor `decode_file_uri_to_native_path` in `crates/token-trace-providers/src/safe_fs.rs` so `native` is not declared `mut` on `#[cfg(not(windows))]`, ensuring zero compiler warnings across Linux, macOS, and Windows builds.

**Alternatives considered:**
- *Fat LTO (`lto = true`) + `panic = "abort"`*: Fat LTO adds multi-minute single-threaded link stalls across 6 CI builds for marginal size gains over ThinLTO, and omitting `panic = "abort"` preserves standard Rust panic unwinding semantics across `rayon` worker pools and `--release` test invocations.

## Risks / Trade-offs

- **[Unsigned binaries trigger OS quarantine notices when downloaded via web browser]** → Mitigated by zero-secret scope discipline, shipping macOS/Linux `.tar.gz` binaries suited to terminal/developer workflows, and documenting macOS `xattr -d com.apple.quarantine` / Windows SmartScreen notes concisely in `README.md`.
- **[Linux glibc version floor (`ubuntu-latest` Ubuntu 24.04 builds against glibc 2.39)]** → Acceptable for modern developer Linux workstations (Ubuntu 24.04+, Fedora 40+, Debian Trixie, Arch, NixOS); if older LTS distros (Ubuntu 22.04) are requested later, only the `ubuntu-latest` runner label in `.github/workflows/release.yml` needs pinning to `ubuntu-22.04`.
- **[Cross-compiled ARM64 Windows/Linux and x86_64 macOS binaries cannot execute natively on host runners without emulation]** → Mitigated by deterministic `--locked` compilation, mandatory binary header architecture assertions (`PE32+` `0xAA64`, ELF `AArch64`, Mach-O `x86_64`) on every build, and runtime `--verify-local --json` smoke tests on all 3 native targets covering Windows, macOS, and Linux code paths.
- **[Tag name (`vX.Y.Z`) pushed out of sync with `Cargo.toml` version]** → Mitigated by emitting a clear GitHub Actions `::warning::` annotation during release publishing when `${GITHUB_REF_NAME#v}` diverges from `[workspace.package].version`, without blocking pre-release or hotfix verification tags.

## Migration Plan

1. **Additive Rollout**: Add `[profile.release]` in `Cargo.toml`, apply the non-Windows warning cleanup in `crates/token-trace-providers/src/safe_fs.rs`, create `.github/workflows/release.yml`, and document prebuilt binary downloads and release tagging in `README.md`.
2. **Pre-Release Dry-Run Verification**: Trigger `.github/workflows/release.yml` manually via `workflow_dispatch` on the default branch after merging to verify all 6 target builds, architecture assertions, smoke checks, and `token-trace-release-assets` (`6` archives + `SHA256SUMS.txt`) before pushing `v0.1.0`.
3. **Rollback**: Deleting `.github/workflows/release.yml` (or deleting a tag/release via `gh release delete`) immediately disables release automation with zero impact on application runtime or local user data.
