# release-automation Specification Delta

## MODIFIED Requirements

### Requirement: Platform-native release archives and SHA-256 checksum manifest
The workflow SHALL package each verified target into `token-trace-windows-<arch>.zip` on Windows (flat `token-trace.exe`), `token-trace-macos-<arch>.dmg` on macOS (compressed `.dmg` with `Token Trace.app` and `Applications` symlink), and `token-trace-linux-<arch>.tar.gz` on Linux (flat `token-trace` with mode `0755` and zero `._*` entries), and SHALL generate a verified `SHA256SUMS.txt` checksum manifest covering all six assets.

#### Scenario: Windows targets package flat zip archives containing token-trace.exe
- **WHEN** the Windows `x86_64` and `aarch64` builds complete verification
- **THEN** the workflow produces `token-trace-windows-x86_64.zip` and `token-trace-windows-aarch64.zip` each containing `token-trace.exe` at the archive root

#### Scenario: macOS targets package compressed dmg disk images containing Token Trace.app
- **WHEN** the macOS `x86_64` and `aarch64` builds complete verification
- **THEN** the workflow produces `token-trace-macos-x86_64.dmg` and `token-trace-macos-aarch64.dmg` each containing `Token Trace.app` and a top-level `Applications` symlink pointing to `/Applications` with zero `._*` sidecar entries

#### Scenario: macOS and Linux targets package clean executable tar.gz archives
- **WHEN** the Unix builds complete verification across macOS (`x86_64`, `aarch64`) and Linux (`x86_64`, `aarch64`)
- **THEN** Linux produces `token-trace-linux-x86_64.tar.gz` and `token-trace-linux-aarch64.tar.gz` each containing `token-trace` at the archive root with mode `0755` executable permissions preserved, while macOS supersedes legacy `.tar.gz` tarballs with `.dmg` disk images and zero `._*` sidecar entries are emitted on either platform

#### Scenario: SHA256SUMS.txt lists and validates all six archives
- **WHEN** the bundling stage consolidates artifacts from all six matrix legs
- **THEN** it verifies all six expected release files (`token-trace-linux-aarch64.tar.gz`, `token-trace-linux-x86_64.tar.gz`, `token-trace-macos-aarch64.dmg`, `token-trace-macos-x86_64.dmg`, `token-trace-windows-aarch64.zip`, and `token-trace-windows-x86_64.zip`) are present, generates `SHA256SUMS.txt` sorted lexicographically by filename in standard two-space `sha256sum` format, and passes `sha256sum -c SHA256SUMS.txt`

## ADDED Requirements

### Requirement: macOS application bundle, ad-hoc signing, and headless DMG verification
For each macOS target (`x86_64-apple-darwin` and `aarch64-apple-darwin`), the workflow SHALL assemble a Retina-iconned, ad-hoc-signed `Token Trace.app` bundle (`Contents/Info.plist`, `Contents/PkgInfo`, `Contents/MacOS/token-trace` mode `0755`, and `Contents/Resources/AppIcon.icns` from `assets/icon.png`), create a compressed `UDZO` `.dmg` volume `"Token Trace"` headlessly without GUI automation, and verify the mounted `.dmg` before detaching.

#### Scenario: Token Trace.app bundle contains synced Info.plist metadata, Retina AppIcon.icns, and executable binary
- **WHEN** the macOS packaging step assembles `Token Trace.app` for `x86_64-apple-darwin` or `aarch64-apple-darwin`
- **THEN** the bundle contains `Contents/Info.plist` with `CFBundleIdentifier` `dev.tokentrace.app`, `CFBundleName` and `CFBundleDisplayName` `Token Trace`, `CFBundleExecutable` `token-trace`, `CFBundleIconFile` `AppIcon`, `CFBundlePackageType` `APPL`, `LSMinimumSystemVersion` `11.0`, `NSHighResolutionCapable` `true`, `NSPrincipalClass` `NSApplication`, `NSSupportsAutomaticGraphicsSwitching` `true`, `LSApplicationCategoryType` `public.app-category.developer-tools`, and `CFBundleShortVersionString` / `CFBundleVersion` synced to `[workspace.package].version`
- **AND** the bundle contains `Contents/PkgInfo` (`APPL????`), `Contents/MacOS/token-trace` with mode `0755`, and `Contents/Resources/AppIcon.icns` compiled from `assets/icon.png` via native `sips` and `iconutil`

#### Scenario: Bundle clears extended attributes and receives valid ad-hoc signature without external secrets
- **WHEN** `Token Trace.app` is finalized prior to disk image creation
- **THEN** extended attributes are cleared (`xattr -cr`) and the bundle is ad-hoc signed (`codesign --force --deep --sign -`) without requiring Apple Developer certificates or repository secrets

#### Scenario: Headless UDZO disk image packages Token Trace.app and Applications symlink without GUI dependencies
- **WHEN** the disk image is built on a headless GitHub Actions macOS runner
- **THEN** `hdiutil create` generates a compressed `UDZO` `.dmg` with volume name `"Token Trace"` containing `Token Trace.app` and an `Applications` symlink targeting `/Applications` using zero Finder or AppleScript (`osascript`) GUI calls

#### Scenario: Mounted DMG passes headless integrity, plist, icon, architecture, signature, and smoke checks with guaranteed detach
- **WHEN** CI verifies a generated `token-trace-macos-<arch>.dmg` artifact
- **THEN** the image passes `hdiutil verify`, mounts read-only via `hdiutil attach -readonly -nobrowse`, and passes `plutil -lint` on `Contents/Info.plist`, `icns` magic header check on `Contents/Resources/AppIcon.icns`, `Applications` -> `/Applications` symlink verification, `lipo -archs` architecture match (`x86_64` or `arm64`), `codesign --verify --deep --strict`, and `--verify-local --json` CLI smoke execution on the runner-native bundle
- **AND** the mounted volume is guaranteed to detach via `hdiutil detach` even if a verification check fails
