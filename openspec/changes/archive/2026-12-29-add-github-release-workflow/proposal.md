# Proposal

## Why

`token-trace` currently requires end users to install a Rust 1.89+ toolchain and compile the desktop binary from source, creating unnecessary friction for developers who simply want a lightweight native executable. Introducing automated multi-platform release builds on GitHub Actions enables zero-setup distribution of verified `token-trace` binaries across Windows, macOS, and Linux for both `x86_64` and `aarch64` architectures whenever a `v*` version tag is pushed.

## What Changes

- **Add Single GitHub Actions Release Workflow (`.github/workflows/release.yml`)**: Create a single, self-contained workflow triggered on `v*` tag pushes and manual `workflow_dispatch` runs that compiles `--release --locked` binaries for all 6 required targets (`x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, and `aarch64-unknown-linux-gnu`) using standard GitHub-hosted runners (`windows-latest`, `macos-latest`, `ubuntu-latest`) with zero external secrets.
- **Verify Target Architectures, Package Platform Archives & Generate Checksums**: Validate each compiled binary's machine architecture header (plus `--verify-local --json` smoke execution on native targets), package flat deterministic archives (`token-trace-windows-{x86_64,aarch64}.zip` with `token-trace.exe`; `token-trace-{macos,linux}-{x86_64,aarch64}.tar.gz` with mode-`0755` `token-trace`), and produce a verified `SHA256SUMS.txt` manifest.
- **Automate Least-Privilege GitHub Releases & Read-Only Dry Runs**: Default workflow permissions to `contents: read`, upload consolidated workflow artifacts on `workflow_dispatch` dry-runs without creating or mutating any GitHub Release when not running on a `v*` tag, and elevate only the final `v*`-tag publish job to `contents: write` to create or update the GitHub Release with generated release notes and all 7 release assets attached.
- **Optimize Release Binary Profile & Cross-Platform Build Hygiene**: Define `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`) in root `Cargo.toml` for compact stripped binaries, clean up a non-Windows unused-mutability warning in `crates/token-trace-providers/src/safe_fs.rs`, and add concise installation and release documentation to `README.md`.
- **Explicit Out-of-Scope Boundaries**: No extra GitHub Actions workflow files (`ci.yml`, `lint.yml`, etc.), no external Apple Developer ID / Windows Authenticode signing secrets, and no external package-manager repositories (`winget`, Homebrew taps, AUR).

## Capabilities

### New Capabilities
- `release-automation`: Automated 6-target (`Windows`/`macOS`/`Linux` × `x86_64`/`aarch64`) deterministic Cargo release compilation, binary architecture and smoke verification, `.zip`/`.tar.gz` archive and `SHA256SUMS.txt` checksum packaging, read-only `workflow_dispatch` dry-run validation, and zero-secret least-privilege GitHub Release publishing on `v*` tags.

### Modified Capabilities
<!-- None: no existing capability requirements under openspec/specs/ are modified. -->

## Impact

- **CI / Release Infrastructure**: Adds `.github/workflows/release.yml` as the sole GitHub Actions workflow in the repository, relying exclusively on built-in `GITHUB_TOKEN` and standard hosted runner labels (`windows-latest`, `macos-latest`, `ubuntu-latest`) that work identically across public and private GitHub repositories.
- **Workspace Build Configuration**: Updates root `Cargo.toml` with `[profile.release]` optimization and symbol-stripping settings; adds zero runtime or build crate dependencies (`Cargo.lock` remains locked).
- **Source & Documentation**: Minor cross-platform compiler-warning cleanup in `crates/token-trace-providers/src/safe_fs.rs` (`decode_file_uri_to_native_path` on non-Windows targets) and brief prebuilt-release download/build instructions in `README.md`.
