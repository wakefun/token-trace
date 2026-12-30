# npm-distribution Spec Delta

## ADDED Requirements

### Requirement: Hermetic offline Node testability and synced npm release documentation
The npm launcher, `postinstall` hook, and staging/verification scripts SHALL support explicit path and environment overrides so automated `node --test` suites and `npm pack` checks execute strictly offline inside temporary directories, and `README.md` SHALL document npm as the primary installation channel with workspace and all seven `npm/*/package.json` manifests synchronized to the active release SemVer (`0.3.0` / `v0.3.0`).

#### Scenario: Automated Node test suite validates launcher, postinstall, and packed tarballs offline in temp directories
- **WHEN** `node --test` runs locally or in CI
- **THEN** it verifies `_npx` zero-side-effect passthrough, `node_modules > desktop` silent upgrade, `desktop > node_modules` forwarding, `postinstall.js` guards and fail-open exit `0`, and offline 7-package staging plus `npm pack` `.tgz` validation strictly inside temporary directories with zero network calls and zero host desktop mutations

#### Scenario: README documents npm primary workflows alongside GitHub Releases fallback and synced workspace release version
- **WHEN** user documentation and workspace versions are prepared for release `v0.3.0`
- **THEN** `README.md` presents `npx @token-trace/app@latest --install`, `npx @token-trace/app`, `npm i -g @token-trace/app`, `--uninstall`, `TOKEN_TRACE_NO_DESKTOP=1`, and in-app auto-update ahead of GitHub Releases offline archives, and `[workspace.package].version`, `Cargo.lock`, and all seven `npm/*/package.json` manifests report version `0.3.0`

## MODIFIED Requirements

### Requirement: Scoped 1+6 npm package topology, provenance metadata, and payload layout
The system SHALL distribute Token Trace through one primary package (`@token-trace/app`) and six platform binary packages (`@token-trace/win32-x64`, `@token-trace/win32-arm64`, `@token-trace/darwin-arm64`, `@token-trace/darwin-x64`, `@token-trace/linux-x64`, and `@token-trace/linux-arm64`) sharing an identical SemVer version synced to `Cargo.toml`, public `Apache-2.0` provenance metadata, and explicit payload whitelists.

#### Scenario: All seven manifests declare synced versions, public access, and provenance repository metadata
- **WHEN** the seven `npm/*/package.json` manifests are inspected or staged for packaging
- **THEN** every manifest declares `"version"` identical to `[workspace.package].version` in `Cargo.toml` (`"0.3.0"`), `"license": "Apache-2.0"`, `"repository": { "type": "git", "url": "git+https://github.com/wakefun/token-trace.git" }`, `"publishConfig": { "access": "public" }`, and an explicit `"files"` whitelist

#### Scenario: Primary package locks exact platform optionalDependencies and single CLI bin entry
- **WHEN** `@token-trace/app`'s `package.json` is inspected
- **THEN** it declares `"bin": { "token-trace": "bin/token-trace.js" }`, `"scripts": { "postinstall": "node scripts/postinstall.js" }`, zero runtime `"dependencies"`, and `"optionalDependencies"` pinning all six `@token-trace/<os>-<arch>` packages to the exact same version string without `^`, `~`, or range operators

#### Scenario: Platform packages enforce os and cpu constraints and self-updater tarball payload contracts
- **WHEN** each `@token-trace/<os>-<arch>` package is staged and packed via `npm pack`
- **THEN** its `package.json` restricts `"os"` and `"cpu"` to single-element arrays matching its target (`win32`/`darwin`/`linux` × `x64`/`arm64`)
- **AND** the resulting `.tgz` contains `package/bin/token-trace.exe` on Windows, `package/Token Trace.app/**` (including `Contents/Info.plist`, `Contents/PkgInfo`, `Contents/Resources/AppIcon.icns`, mode `0755` `Contents/MacOS/token-trace`, and zero `._*` AppleDouble entries) on macOS, or mode `0755` `package/bin/token-trace` plus `package/assets/icon.png` on Linux

## REMOVED Requirements

### Requirement: Hermetic offline Node testability and user-facing npm documentation
**Reason**: Replaced by `Hermetic offline Node testability and synced npm release documentation` so the scenario header does not permanently hardcode `v0.2.0` across subsequent SemVer releases (`0.3.0` and later).
**Migration**: Validate against `Hermetic offline Node testability and synced npm release documentation` in `npm-distribution`.
