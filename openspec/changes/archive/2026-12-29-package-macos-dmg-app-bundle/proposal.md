# Proposal

## Why

macOS release assets currently ship as naked Mach-O executables inside `.tar.gz` tarballs (`token-trace-macos-x86_64.tar.gz` and `token-trace-macos-aarch64.tar.gz`), causing Finder to display a generic Unix `exec` icon and launch an unwanted `Terminal.app` session whenever a user opens Token Trace. Packaging each macOS architecture as a standard compressed `.dmg` disk image containing a Retina-iconned, ad-hoc-signed `Token Trace.app` bundle and an `Applications` drag-and-drop symlink provides native macOS desktop installation for the `v0.1.1` release while preserving zero-secret GitHub Actions automation.

## What Changes

- **BREAKING**: Replace macOS release tarballs `token-trace-macos-x86_64.tar.gz` and `token-trace-macos-aarch64.tar.gz` in GitHub Releases and `SHA256SUMS.txt` with compressed read-only disk images `token-trace-macos-x86_64.dmg` and `token-trace-macos-aarch64.dmg` (Windows `.zip` and Linux `.tar.gz` archives remain unchanged).
- Assemble a standard macOS application bundle `Token Trace.app` per macOS target (`x86_64-apple-darwin` and `aarch64-apple-darwin`) containing `Contents/Info.plist` (with `CFBundleShortVersionString` and `CFBundleVersion` synced from `[workspace.package].version`), `Contents/PkgInfo`, `Contents/MacOS/token-trace` (`0755`), and `Contents/Resources/AppIcon.icns` generated from `assets/icon.png` (`1024x1024`) using native macOS `sips` and `iconutil`.
- Strip extended attributes (`xattr -cr`) and apply ad-hoc bundle signing (`codesign --force --deep --sign -`) to `Token Trace.app` without requiring Apple Developer ID certificates or external secrets.
- Add tracked helper script `scripts/package-macos-dmg.sh` (with LF line endings enforced by `.gitattributes`) invoked from `.github/workflows/release.yml` to build `Token Trace.app`, stage a top-level `Applications -> /Applications` symlink, create a compressed `UDZO` `.dmg` volume (`"Token Trace"`) headlessly via `hdiutil create`, and run headless CI mount, `Info.plist`, icon, Mach-O architecture, code-signature, and native CLI smoke verification with guaranteed `hdiutil detach` cleanup.
- Bump `[workspace.package].version` from `0.1.0` to `0.1.1` in `Cargo.toml` and sync workspace packages in `Cargo.lock`, replace the hardcoded `"v0.1.0"` badge check in `crates/token-trace/tests/headless_ui.rs` with `concat!("v", env!("CARGO_PKG_VERSION"))`, and update `README.md` for `.dmg` installation, Gatekeeper quarantine removal on `/Applications/Token Trace.app`, bundled CLI verification path, and `v0.1.1` tag examples.

## Capabilities

### New Capabilities
<!-- None -->

### Modified Capabilities
- `release-automation`: Update platform-native release archive requirements so macOS targets publish `token-trace-macos-{x86_64,aarch64}.dmg` instead of `.tar.gz` while preserving Windows `.zip`, Linux `.tar.gz`, and six-asset `SHA256SUMS.txt` manifest validation; add requirements for macOS `Token Trace.app` bundle layout, `AppIcon.icns` generation, ad-hoc signing, headless `.dmg` creation, and headless CI verification.

## Impact

- **CI & Packaging**: Introduces `scripts/package-macos-dmg.sh` and `.gitattributes` (`*.sh text eol=lf`); updates `.github/workflows/release.yml` (`build` macOS packaging step and `archive_type: dmg`, `bundle` expected asset manifest, and `publish` release asset list) while maintaining the single-workflow-file and zero-secret constraints.
- **Rust Workspace & UI Tests**: Updates `Cargo.toml` (`version = "0.1.1"`), `Cargo.lock` (`token-trace`, `token-trace-core`, `token-trace-engine`, `token-trace-providers` at `0.1.1`), and `crates/token-trace/tests/headless_ui.rs` (compile-time version badge assertion matching `crates/token-trace/src/topbar.rs`).
- **Documentation & Consumers**: Updates `README.md` download table, macOS SHA-256 verification and `.dmg` drag-and-drop instructions, Gatekeeper `xattr -cr "/Applications/Token Trace.app"` guidance, bundled `--verify-local` invocation, and `v0.1.1` release tag examples. Scripts or users downloading macOS release assets by filename switch from `.tar.gz` to `.dmg`.
