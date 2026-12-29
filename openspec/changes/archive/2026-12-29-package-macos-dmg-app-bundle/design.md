# Design

## Context

See `proposal.md` (`## Why`) for user-facing motivation.

Currently, `.github/workflows/release.yml` is the repository's single GitHub Actions workflow file (governed by `release-automation`: *Single release workflow for version tags and manual dry-runs*). Its `macos-x86_64-and-aarch64` matrix leg runs on a GitHub-hosted macOS runner (`macos-15-intel` by default, or `macos-15` / `macos-latest` via `workflow_dispatch`), cross-compiles both `x86_64-apple-darwin` and `aarch64-apple-darwin` with `MACOSX_DEPLOYMENT_TARGET="11.0"`, verifies `lipo -archs` and native `--verify-local --json` output, and wraps each raw Mach-O binary in a flat `.tar.gz` archive uploaded as `release-macos-dual`. Downstream `bundle` and `publish` jobs on `ubuntu-latest` enforce an exact six-file manifest (`SHA256SUMS.txt`) and publish with `GITHUB_TOKEN` only (`contents: write` scoped strictly to `publish`, zero external secrets).

Two additional repository constraints shape the design:
1. **macOS system Python compatibility**: Apple Command Line Tools (`/usr/bin/python3`) on macOS runners can resolve to Python 3.9.6, which predates Python 3.11's `tomllib` module.
2. **Cross-platform line endings & version assertions**: Primary development occurs on Windows, so tracked `.sh` scripts must be protected from CRLF injection. In the Rust workspace, `crates/token-trace/src/topbar.rs` renders the version badge dynamically via `concat!("v", env!("CARGO_PKG_VERSION"))`, whereas `crates/token-trace/tests/headless_ui.rs` still hardcodes `"v0.1.0"`.

## Goals / Non-Goals

**Goals:**
- Produce reproducible, ad-hoc-signed, Retina-iconned `Token Trace.app` bundles packaged inside `token-trace-macos-x86_64.dmg` and `token-trace-macos-aarch64.dmg` on headless GitHub-hosted macOS runners (Intel or Apple Silicon) with zero external secrets.
- Keep `.github/workflows/release.yml` concise and maintainable by encapsulating macOS bundle creation, `.dmg` generation, and read-only mount verification in a tracked LF-normalized script `scripts/package-macos-dmg.sh`.
- Synchronize `Info.plist` bundle versions, Cargo workspace crates, UI integration tests, and `README.md` documentation cleanly for `v0.1.1`.

**Non-Goals:**
- Paid Apple Developer ID certificate signing, notarization (`xcrun notarytool`), or ticket stapling.
- Finder `.DS_Store` window geometry customization, custom `.dmg` background images, or AppleScript (`osascript`) WindowServer automation.
- Universal2 (`lipo -create`) multi-architecture binaries (each OS continues shipping distinct `x86_64` and `aarch64` assets).
- Modifying Windows `.zip` or Linux `.tar.gz` packaging steps.

## Decisions

### 1. Tracked `scripts/package-macos-dmg.sh` helper with `.gitattributes` LF enforcement
- **Choice**: Add `scripts/package-macos-dmg.sh` (invoked by `.github/workflows/release.yml` once for `x86_64-apple-darwin` -> `dist/token-trace-macos-x86_64.dmg` and once for `aarch64-apple-darwin` -> `dist/token-trace-macos-aarch64.dmg`) and create `.gitattributes` with `*.sh text eol=lf`.
- **Rationale**: Satisfies the single-workflow-file constraint in `.github/workflows/` without bloating `release.yml` with ~200 lines of inline shell logic, allows standalone `bash -n` syntax checking and local macOS execution, isolates `trap` cleanup per invocation, and prevents Windows Git `core.autocrlf` from corrupting bash scripts with `\r` bytes.
- **Alternatives considered**:
  - *Inline bash in `release.yml`*: Harder to lint locally on Windows and makes nested `trap` detach logic error-prone across loop iterations.
  - *Third-party GitHub Action or `cargo-bundle`*: Introduces external supply-chain dependencies or extra Cargo tooling installation time when native macOS utilities (`sips`, `iconutil`, `codesign`, `hdiutil`, `plutil`, `lipo`) are already preinstalled.

### 2. Version & `Info.plist` generation via `cargo metadata` + Python 3.9 stdlib (`json` + `plistlib`)
- **Choice**: Query `[workspace.package].version` via `cargo metadata --no-deps --format-version 1` parsed by `python3` `json` ( locating the `token-trace` package version), write `Contents/Info.plist` using Python stdlib `plistlib.dump(..., fmt=plistlib.FMT_XML, sort_keys=False)`, write `Contents/PkgInfo` (`printf 'APPL????'`), and validate with `plutil -lint`.
- **Rationale**: Avoids `import tomllib` (unavailable in Apple CLT `/usr/bin/python3` 3.9.6) and fragile regex TOML parsing while guaranteeing well-formed XML property lists with strict plist types:
  - `CFBundleIdentifier`: `"dev.tokentrace.app"`
  - `CFBundleName` / `CFBundleDisplayName`: `"Token Trace"`
  - `CFBundleExecutable`: `"token-trace"`
  - `CFBundleIconFile`: `"AppIcon"`
  - `CFBundlePackageType`: `"APPL"`
  - `CFBundleInfoDictionaryVersion`: `"6.0"`
  - `CFBundleShortVersionString` / `CFBundleVersion`: workspace version (`"0.1.1"`)
  - `LSMinimumSystemVersion`: `"11.0"` (matching `MACOSX_DEPLOYMENT_TARGET="11.0"`)
  - `NSHighResolutionCapable`: `True`
  - `NSPrincipalClass`: `"NSApplication"`
  - `NSSupportsAutomaticGraphicsSwitching`: `True`
  - `LSApplicationCategoryType`: `"public.app-category.developer-tools"`
- **Alternatives considered**:
  - *Python `tomllib`*: Fails on macOS runners when `/usr/bin/python3` is invoked ahead of Homebrew/hosted toolcache Python.
  - *Shell heredoc XML*: Error-prone escaping and lacks structural plist generation.

### 3. On-the-fly Retina `AppIcon.icns` compilation from `assets/icon.png`
- **Choice**: Validate `assets/icon.png` (`1024x1024`), populate a temporary `AppIcon.iconset` directory with all 10 standard standard/Retina PNG slices (`16x16`, `16x16@2x`, `32x32`, `32x32@2x`, `128x128`, `128x128@2x`, `256x256`, `256x256@2x`, `512x512`, `512x512@2x`) using `sips -z <px> <px> assets/icon.png --out ...`, compile `Contents/Resources/AppIcon.icns` via `iconutil -c icns`, and assert the output starts with the 4-byte `icns` magic header and non-trivial byte size.
- **Rationale**: Keeps `assets/icon.svg` and `assets/icon.png` as the single artwork source of truth in Git and leverages built-in macOS imaging tools with zero external packages.
- **Alternatives considered**:
  - *Committing prebuilt `assets/icon.icns`*: Adds binary asset duplication that cannot be regenerated natively on Windows/Linux if the icon changes later.

### 4. Extended-attribute scrubbing and ad-hoc bundle signing
- **Choice**: Run with `COPYFILE_DISABLE=1`, copy the verified target binary to `Token Trace.app/Contents/MacOS/token-trace` with `chmod 0755`, scrub extended attributes via `xattr -cr "Token Trace.app"`, and sign via `codesign --force --deep --sign - "Token Trace.app"`.
- **Rationale**: Apple Silicon (`arm64`) enforces mandatory code-signature presence on executables and app bundles at kernel load time, and stray extended attributes / AppleDouble `._*` files cause `codesign --verify --deep --strict` to fail. Ad-hoc signing (`--sign -`) produces a valid local seal for both `x86_64` and `arm64` bundles while requiring zero secrets.
- **Alternatives considered**:
  - *Unsigned `.app` bundle*: Fails `codesign --verify` and risks `SIGKILL` (`Code Signature Invalid`) on Apple Silicon after bundle modification.

### 5. Resilient headless `hdiutil` `.dmg` creation and trap-guarded mount verification
- **Choice**:
  1. Stage `Token Trace.app` and `ln -s /Applications "${dmg_stage}/Applications"` in a clean temp directory (`xattr -cr` applied, zero `._*` files).
  2. Run `hdiutil create -volname "Token Trace" -srcfolder "${dmg_stage}" -fs HFS+ -ov -format UDZO -imagekey zlib-level=9 "${out_dmg}"` inside a 3-attempt retry loop (`sleep 2` between attempts, removing any partial output file before retry).
  3. Verify image structure via `hdiutil verify "${out_dmg}"`, then mount read-only to an explicit temporary mount directory via `hdiutil attach "${out_dmg}" -mountpoint "${mount_dir}" -readonly -nobrowse -noautoopen` with an `EXIT` trap guaranteeing `hdiutil detach "${mount_dir}"` (falling back to `hdiutil detach -force "${mount_dir}"`).
  4. Inside the mounted volume, assert:
     - `Token Trace.app` directory exists and zero `._*` entries exist.
     - `Applications` is a symlink resolving to `/Applications`.
     - `plutil -lint` passes on `Token Trace.app/Contents/Info.plist` and bundle version/identifier match expectations.
     - `Token Trace.app/Contents/Resources/AppIcon.icns` starts with magic bytes `icns`.
     - `Token Trace.app/Contents/MacOS/token-trace` is executable (`-x`) and `lipo -archs` equals the expected architecture (`x86_64` or `arm64`).
     - `codesign --verify --deep --strict` succeeds on the mounted `Token Trace.app`.
     - When the bundle's architecture matches `uname -m` (`x86_64` on Intel runner or `arm64` on Apple Silicon runner), executing `"${mount_dir}/Token Trace.app/Contents/MacOS/token-trace" --verify-local --json` exits `0` and emits valid JSON containing `total_requests`.
- **Rationale**: `HFS+` + `UDZO` (`zlib-level=9`) mounts cleanly on macOS 11.0+ without APFS container indirection, `-readonly -nobrowse -noautoopen` avoids Finder / Spotlight locks, retry backoff mitigates transient macOS VM `Resource busy` errors, and explicit `-mountpoint` + `trap` guarantees clean unmounting between the `x86_64` and `aarch64` builds on the same dual-target runner.

### 6. Dynamic version assertion in `headless_ui.rs` and workspace `0.1.1` bump
- **Choice**: Update `[workspace.package].version` in `Cargo.toml` to `"0.1.1"`, refresh workspace crate entries in `Cargo.lock` (`token-trace`, `token-trace-core`, `token-trace-engine`, `token-trace-providers`) without upgrading external dependency versions, and change `crates/token-trace/tests/headless_ui.rs` from `"v0.1.0"` to `concat!("v", env!("CARGO_PKG_VERSION"))`.
- **Rationale**: Keeps `Cargo.lock` `--locked`-ready for CI immediately and permanently prevents topbar badge test breakage on version bumps.

## Risks / Trade-offs

- **[Gatekeeper quarantine on browser-downloaded ad-hoc `.app`]** → Without paid Apple notarization, Safari/Chrome attach `com.apple.quarantine` to downloaded `.dmg` files and dragged `.app` bundles. Mitigation: Document `xattr -cr "/Applications/Token Trace.app"` clearly in `README.md` alongside `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`.
- **[Transient `hdiutil` `Resource busy` contention on virtualized macOS runners]** → Spotlight (`mds`) or disk arbitration can briefly hold volume handles during create/detach. Mitigation: 3-attempt retry loop with 2-second backoff on `hdiutil create`, read-only `-nobrowse -noautoopen` mount flags, and `hdiutil detach` -> `hdiutil detach -force` fallback in trap cleanup.
- **[Windows CRLF line endings breaking `scripts/package-macos-dmg.sh` on macOS]** → Mitigation: Enforce `*.sh text eol=lf` in `.gitattributes`, write pure LF bytes, and verify zero `\r` bytes plus `bash -n` syntax during local validation.
- **[Breaking macOS release filename change (`.tar.gz` -> `.dmg`)]** → Mitigation: Declare **BREAKING** in proposal/release documentation, update `.github/workflows/release.yml` (`build`, `bundle`, `publish`) and `README.md` atomically, and verify via `git grep` that zero stale `token-trace-macos-*.tar.gz` references remain in active files.

## Migration Plan

1. Add `.gitattributes` and `scripts/package-macos-dmg.sh` (LF line endings, executable permission recorded in Git index via `git update-index --chmod=+x` if needed or invoked explicitly via `bash scripts/package-macos-dmg.sh` in `release.yml`).
2. Update `.github/workflows/release.yml` (`archive_type: dmg`, macOS packaging step invoking `bash scripts/package-macos-dmg.sh`, `bundle` `expected` list, and `publish` `assets` list).
3. Bump workspace version to `0.1.1` in `Cargo.toml` and `Cargo.lock`, update `crates/token-trace/tests/headless_ui.rs`, and update `README.md` installation, Gatekeeper, bundled CLI path, and `v0.1.1` tag documentation.
4. Run full local validation (`bash -n`, LF check, YAML parse check, stale reference check, `cargo fmt --check`, `cargo clippy`, `cargo test --workspace --locked`, `cargo build --release --locked --bin token-trace`).
5. Post-archive, trigger `workflow_dispatch` dry-run or push `v0.1.1` tag to publish the new `.dmg` assets. Rollback is a single Git revert or re-uploading assets with `gh release upload --clobber`.
