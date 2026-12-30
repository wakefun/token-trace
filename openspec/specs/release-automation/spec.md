# release-automation Specification

## Purpose

Defines automated multi-platform release compilation, binary architecture and runtime smoke verification, deterministic archive and SHA-256 checksum packaging, read-only manual dry-run validation, and zero-secret GitHub Release publication for Token Trace across Windows, macOS, and Linux (`x86_64` and `aarch64`).

## Requirements

### Requirement: Single release workflow for version tags and manual dry-runs
The repository SHALL define its dual-channel GitHub Releases and npm OIDC release pipeline in a single workflow file at `.github/workflows/release.yml` without adding auxiliary workflow files, supporting automatic dual-channel publication on Git tag pushes matching `v*` and non-publishing manual dry-run execution via `workflow_dispatch`.

#### Scenario: Pushing a version tag runs full build, checksum, and release pipeline
- **WHEN** a commit tag matching `v*` (such as `v0.2.0`) is pushed to GitHub
- **THEN** `.github/workflows/release.yml` enforces tag-to-manifest version parity, executes all six target builds, generates the packaged archives and `SHA256SUMS.txt`, packs and verifies all seven `@token-trace/*` npm tarballs, and publishes both the GitHub Release assets and the seven `@token-trace/*` npm packages

#### Scenario: Manual workflow_dispatch on a branch performs a non-mutating dry-run
- **WHEN** a maintainer manually triggers `.github/workflows/release.yml` via `workflow_dispatch` on a branch or non-`v*` ref
- **THEN** the workflow builds all six targets, generates and validates all seven `@token-trace/*` `.tgz` tarballs alongside the six GitHub Release archives and `SHA256SUMS.txt`, and uploads both asset sets as downloadable GitHub Actions workflow artifacts
- **AND** the workflow MUST NOT create, modify, or upload assets to any GitHub Release and MUST NOT execute `npm publish`

### Requirement: Six-target cross-platform OS and CPU architecture matrix
The release workflow SHALL compile `token-trace` in locked, symbol-stripped release mode (`--release --locked --bin token-trace`) with a stable Rust toolchain (`>= 1.89`) and verified Windows ARM64 `clang.exe` support across `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, and `aarch64-unknown-linux-gnu` on standard GitHub-hosted runners.

#### Scenario: All six OS and CPU targets compile deterministically from Cargo.lock
- **WHEN** the release workflow build matrix runs
- **THEN** Cargo compiles `token-trace` with `--release --locked` for Windows (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Linux (`x86_64`, `aarch64`) without modifying `Cargo.lock` or requiring non-standard runner pools

#### Scenario: Windows ARM64 build verifies LLVM clang.exe on PATH for ring assembly compilation
- **WHEN** the `aarch64-pc-windows-msvc` matrix leg prepares its build environment on `windows-latest`
- **THEN** the workflow verifies or adds LLVM `clang.exe` (such as `C:\Program Files\LLVM\bin` or Visual Studio's bundled LLVM toolchain) to `PATH` alongside `Microsoft.VisualStudio.Component.VC.Tools.ARM64` so `ring` C/assembly cross-compilation succeeds deterministically

#### Scenario: Single target build failure blocks partial GitHub Release publication
- **WHEN** one or more of the six target matrix builds fail during a `v*` tag workflow run
- **THEN** downstream checksum bundling, npm packaging, GitHub Release publication, and npm Registry publication MUST NOT execute and no partial release assets or npm packages are published

### Requirement: Compiled binary architecture and runtime smoke verification
Before packaging any target archive, the workflow MUST inspect the compiled binary's executable header to confirm its machine architecture matches the target triple (`x86_64` vs `aarch64`) and SHALL execute a non-GUI CLI smoke check (`--verify-local --json`) on native host-matching targets (`x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, and whichever macOS target matches the active macOS runner's CPU architecture).

#### Scenario: Binary machine header matches target architecture across native and cross builds
- **WHEN** a matrix leg finishes compiling `token-trace` for its assigned target triple
- **THEN** the workflow verifies the output binary header matches the expected format and CPU architecture (`PE32+` `x86_64` or `ARM64` on Windows, Mach-O `x86_64` or `arm64` on macOS, ELF `x86-64` or `AArch64` on Linux) and fails the build if mismatched

#### Scenario: Native runner binaries pass CLI smoke execution
- **WHEN** `token-trace` is compiled for a target matching the runner's native OS and CPU architecture
- **THEN** invoking `token-trace --verify-local --json` exits with status code `0` and emits valid JSON output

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

### Requirement: Zero-secret least-privilege GitHub Release publication
The workflow MUST operate with zero repository or organization secrets, defaulting workflow permissions to `contents: read`, isolating `id-token: write` exclusively to the `v*`-tag npm OIDC publish job, and granting `contents: write` exclusively to the `v*`-tag GitHub Release job, which SHALL idempotently create or update the GitHub Release with generated notes, all six platform archives, and `SHA256SUMS.txt`.

#### Scenario: Pushing a new version tag creates a GitHub Release with notes and seven assets
- **WHEN** a new `v*` tag is pushed and no GitHub Release exists yet for that tag
- **THEN** the release job creates the GitHub Release for that tag with automatically generated release notes (marking hyphenated tags such as `v0.2.0-rc.1` as pre-releases) and attaches all six platform archives plus `SHA256SUMS.txt`

#### Scenario: Re-running a release tag or uploading to a pre-drafted release updates assets idempotently
- **WHEN** a GitHub Release already exists for the pushed `v*` tag
- **THEN** the release job uploads and replaces (`--clobber`) all six platform archives and `SHA256SUMS.txt` without failing or overwriting existing custom release notes

#### Scenario: Build and bundling jobs run strictly read-only without external secrets
- **WHEN** the build matrix, checksum bundling, and `pack-npm` jobs execute on either public or private repositories
- **THEN** they run with `contents: read` permissions only and require zero repository or organization secrets beyond the automatic `GITHUB_TOKEN`

### Requirement: macOS application bundle, ad-hoc signing, and headless DMG verification
For each macOS target (`x86_64-apple-darwin` and `aarch64-apple-darwin`), the workflow SHALL assemble and ad-hoc sign a single Retina-iconned `Token Trace.app` bundle once, export that exact signed bundle into a mode-preserving `.tar.gz` with zero `._*` sidecars for `@token-trace/darwin-<arch>`, package it into a headless `UDZO` `.dmg` volume `"Token Trace"`, and verify the mounted `.dmg` before detaching.

#### Scenario: Token Trace.app bundle contains synced Info.plist metadata, Retina AppIcon.icns, and executable binary
- **WHEN** the macOS packaging step assembles `Token Trace.app` for `x86_64-apple-darwin` or `aarch64-apple-darwin`
- **THEN** the bundle contains `Contents/Info.plist` with `CFBundleIdentifier` `dev.tokentrace.app`, `CFBundleName` and `CFBundleDisplayName` `Token Trace`, `CFBundleExecutable` `token-trace`, `CFBundleIconFile` `AppIcon`, `CFBundlePackageType` `APPL`, `LSMinimumSystemVersion` `11.0`, `NSHighResolutionCapable` `true`, `NSPrincipalClass` `NSApplication`, `NSSupportsAutomaticGraphicsSwitching` `true`, `LSApplicationCategoryType` `public.app-category.developer-tools`, and `CFBundleShortVersionString` / `CFBundleVersion` synced to `[workspace.package].version`
- **AND** the bundle contains `Contents/PkgInfo` (`APPL????`), `Contents/MacOS/token-trace` with mode `0755`, and `Contents/Resources/AppIcon.icns` compiled from `assets/icon.png` via native `sips` and `iconutil`

#### Scenario: Bundle clears extended attributes and receives valid ad-hoc signature without external secrets
- **WHEN** `Token Trace.app` is finalized prior to disk image creation and npm bundle export
- **THEN** extended attributes are cleared (`xattr -cr`) and the bundle is ad-hoc signed (`codesign --force --deep --sign -`) without requiring Apple Developer certificates or repository secrets

#### Scenario: Assembled and ad-hoc signed Token Trace.app is reused cleanly for darwin npm packaging
- **WHEN** `Token Trace.app` has been assembled, ad-hoc signed, and verified for `x86_64-apple-darwin` or `aarch64-apple-darwin`
- **THEN** the exact same signed `Token Trace.app` directory is exported via `COPYFILE_DISABLE=1 tar -czf` (preserving `0755` permissions on `Contents/MacOS/token-trace` and `_CodeSignature` resources with zero `._*` AppleDouble entries and no top-level `Applications` symlink) for staging `@token-trace/darwin-<arch>`

#### Scenario: Headless UDZO disk image packages Token Trace.app and Applications symlink without GUI dependencies
- **WHEN** the disk image is built on a headless GitHub Actions macOS runner
- **THEN** `hdiutil create` generates a compressed `UDZO` `.dmg` with volume name `"Token Trace"` containing `Token Trace.app` and an `Applications` symlink targeting `/Applications` using zero Finder or AppleScript (`osascript`) GUI calls

#### Scenario: Mounted DMG passes headless integrity, plist, icon, architecture, signature, and smoke checks with guaranteed detach
- **WHEN** CI verifies a generated `token-trace-macos-<arch>.dmg` artifact
- **THEN** the image passes `hdiutil verify`, mounts read-only via `hdiutil attach -readonly -nobrowse`, and passes `plutil -lint` on `Contents/Info.plist`, `icns` magic header check on `Contents/Resources/AppIcon.icns`, `Applications` -> `/Applications` symlink verification, `lipo -archs` architecture match (`x86_64` or `arm64`), `codesign --verify --deep --strict`, and `--verify-local --json` CLI smoke execution on the runner-native bundle
- **AND** the mounted volume is guaranteed to detach via `hdiutil detach` even if a verification check fails

### Requirement: Hard Git tag, Cargo workspace, and npm manifest version enforcement
On `v*` tag workflow runs, the pipeline MUST verify that the tag version (stripped of its leading `v`), `[workspace.package].version` in `Cargo.toml`, and all seven `npm/*/package.json` versions match identically, and MUST fail immediately (`exit 1`) before any GitHub Release or npm publication executes on mismatch.

#### Scenario: Matching tag, Cargo workspace, and npm manifest versions allow release jobs to proceed
- **WHEN** a `v*` tag (such as `v0.2.0` or `v0.2.0-rc.1`) is pushed and `Cargo.toml` `[workspace.package].version` plus all seven `npm/*/package.json` manifests equal the stripped tag version (`0.2.0` or `0.2.0-rc.1`)
- **THEN** version enforcement succeeds and allows downstream GitHub Release and npm publication jobs to proceed

#### Scenario: Mismatched Git tag and Cargo.toml or npm version aborts with hard failure before publishing
- **WHEN** a `v*` tag is pushed whose stripped version differs from `[workspace.package].version` in `Cargo.toml` or any `npm/*/package.json` manifest (including `@token-trace/app` `optionalDependencies`)
- **THEN** the workflow emits an error diagnostic and terminates with a non-zero exit code (`exit 1`) before creating or updating any GitHub Release or running `npm publish`

### Requirement: CI staging, npm pack tarball generation, and offline archive verification
On both `workflow_dispatch` and `v*` tag runs, a read-only `pack-npm` job (`contents: read`) SHALL stage all seven `@token-trace/*` packages from the verified six-target build artifacts, generate `.tgz` tarballs via `npm pack`, validate archive entries, POSIX `0755` executable headers, LF shebangs, zero `._*` sidecars, and manifest invariants, and upload all seven tarballs as workflow artifacts.

#### Scenario: pack-npm stages, packs, validates, and uploads all seven npm tarballs
- **WHEN** all six target builds succeed during either a `workflow_dispatch` dry-run or a `v*` tag run
- **THEN** `pack-npm` stages `@token-trace/app` and all six `@token-trace/<os>-<arch>` packages, runs `npm pack` on each, verifies every `.tgz` tarball's required payload paths, POSIX `0755` mode on Unix executables and `bin/token-trace.js`, LF-only shebang (`#!/usr/bin/env node\n`), zero `._*` AppleDouble entries, and exact `version`/`os`/`cpu`/`optionalDependencies`/`repository`/`publishConfig` metadata, and uploads all seven `.tgz` tarballs as workflow artifacts

#### Scenario: Missing binary, missing 0755 tar permission, CRLF shebang, or sidecar fails pack-npm
- **WHEN** any packed `.tgz` omits an expected native binary, icon, or macOS bundle file, strips `0755` executable permissions on Unix payloads, introduces `\r\n` into `bin/token-trace.js`, or contains a `._*` sidecar entry
- **THEN** `pack-npm` fails with a non-zero exit status and blocks downstream `publish-npm` execution

### Requirement: Zero-secret npm OIDC Trusted Publishing with platform-first ordering and idempotent retry
Exclusively on `v*` tag runs after all six target builds, `bundle`, and `pack-npm` succeed, a `publish-npm` job (`contents: read`, `id-token: write`) SHALL configure `Node.js >= 22.14` and `npm >= 11.5.1` with zero static npm tokens, publish all six `@token-trace/<os>-<arch>` platform packages idempotently first, verify registry availability, and publish `@token-trace/app` strictly last using `--provenance --access public`.

#### Scenario: Stable v* tag publishes six platform packages first and @token-trace/app last to latest with provenance
- **WHEN** a non-hyphenated `v*` tag (such as `v0.2.0`) completes `build`, `bundle`, and `pack-npm`
- **THEN** `publish-npm` verifies `Node.js >= 22.14` and `npm >= 11.5.1` (upgrading `npm` if older) with no `NPM_TOKEN` or `NODE_AUTH_TOKEN`, publishes all six `@token-trace/<os>-<arch>` tarballs via `npm publish <tarball> --provenance --access public --tag latest`, confirms all six platform package versions resolve on `registry.npmjs.org`, and publishes `@token-trace/app` strictly last with `--provenance --access public --tag latest`

#### Scenario: Pre-release v* tag containing hyphen publishes all seven packages under next dist-tag
- **WHEN** a hyphenated pre-release `v*` tag (such as `v0.2.0-rc.1`) runs `publish-npm`
- **THEN** all six platform packages and `@token-trace/app` (last) are published with `--tag next` rather than `latest`

#### Scenario: Re-running publish-npm skips already-published platform packages idempotently and completes publication
- **WHEN** `publish-npm` is retried on a `v*` tag after a subset of `@token-trace/*` packages at that exact version were already published to `registry.npmjs.org`
- **THEN** `publish-npm` detects each already-published `<pkg>@<version>` via `npm view`, skips re-publishing those packages without error, publishes the remaining unpublished packages in platform-first / `@token-trace/app`-last order, and exits `0`
