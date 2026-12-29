# release-automation Specification

## Purpose

Defines automated multi-platform release compilation, binary architecture and runtime smoke verification, deterministic archive and SHA-256 checksum packaging, read-only manual dry-run validation, and zero-secret GitHub Release publication for Token Trace across Windows, macOS, and Linux (`x86_64` and `aarch64`).

## Requirements

### Requirement: Single release workflow for version tags and manual dry-runs
The repository SHALL define its GitHub Actions release pipeline in a single workflow file at `.github/workflows/release.yml` without adding auxiliary workflow files, supporting automatic execution on Git tag pushes matching `v*` and manual dry-run execution via `workflow_dispatch`.

#### Scenario: Pushing a version tag runs full build, checksum, and release pipeline
- **WHEN** a commit tag matching `v*` (such as `v0.1.0`) is pushed to GitHub
- **THEN** `.github/workflows/release.yml` executes all six target builds, generates the packaged archives and `SHA256SUMS.txt`, and publishes them to the corresponding GitHub Release

#### Scenario: Manual workflow_dispatch on a branch performs a non-mutating dry-run
- **WHEN** a maintainer manually triggers `.github/workflows/release.yml` via `workflow_dispatch` on a branch or non-`v*` ref
- **THEN** the workflow builds all six targets and uploads the six packaged archives plus `SHA256SUMS.txt` as downloadable GitHub Actions workflow artifacts
- **AND** the workflow MUST NOT create, modify, or upload assets to any GitHub Release

### Requirement: Six-target cross-platform OS and CPU architecture matrix
The release workflow SHALL compile the `token-trace` binary in locked, symbol-stripped release mode (`--release --locked --bin token-trace`) using a stable Rust toolchain satisfying MSRV `>= 1.89` across all six required targets (`x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, and `aarch64-unknown-linux-gnu`) on standard GitHub-hosted runners compatible with both public and private repositories.

#### Scenario: All six OS and CPU targets compile deterministically from Cargo.lock
- **WHEN** the release workflow build matrix runs
- **THEN** Cargo compiles `token-trace` with `--release --locked` for Windows (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Linux (`x86_64`, `aarch64`) without modifying `Cargo.lock` or requiring non-standard runner pools

#### Scenario: Single target build failure blocks partial GitHub Release publication
- **WHEN** one or more of the six target matrix builds fail during a `v*` tag workflow run
- **THEN** downstream bundling and GitHub Release publication MUST NOT execute and no partial release assets are published

### Requirement: Compiled binary architecture and runtime smoke verification
Before packaging any target archive, the workflow MUST inspect the compiled binary's executable header to confirm its machine architecture matches the target triple (`x86_64` vs `aarch64`) and SHALL execute a non-GUI CLI smoke check (`--verify-local --json`) on native host-matching targets (`x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, and whichever macOS target matches the active macOS runner's CPU architecture).

#### Scenario: Binary machine header matches target architecture across native and cross builds
- **WHEN** a matrix leg finishes compiling `token-trace` for its assigned target triple
- **THEN** the workflow verifies the output binary header matches the expected format and CPU architecture (`PE32+` `x86_64` or `ARM64` on Windows, Mach-O `x86_64` or `arm64` on macOS, ELF `x86-64` or `AArch64` on Linux) and fails the build if mismatched

#### Scenario: Native runner binaries pass CLI smoke execution
- **WHEN** `token-trace` is compiled for a target matching the runner's native OS and CPU architecture
- **THEN** invoking `token-trace --verify-local --json` exits with status code `0` and emits valid JSON output

### Requirement: Platform-native release archives and SHA-256 checksum manifest
The workflow SHALL package each verified binary into a deterministic flat archive named `token-trace-<os>-<arch>.zip` on Windows (containing `token-trace.exe`) and `token-trace-<os>-<arch>.tar.gz` on macOS and Linux (containing executable `token-trace` with mode `0755` and zero `._*` sidecar entries), and SHALL generate a verified `SHA256SUMS.txt` checksum manifest covering all six archives.

#### Scenario: Windows targets package flat zip archives containing token-trace.exe
- **WHEN** the Windows `x86_64` and `aarch64` builds complete verification
- **THEN** the workflow produces `token-trace-windows-x86_64.zip` and `token-trace-windows-aarch64.zip` each containing `token-trace.exe` at the archive root

#### Scenario: macOS and Linux targets package clean executable tar.gz archives
- **WHEN** the macOS and Linux `x86_64` and `aarch64` builds complete verification
- **THEN** the workflow produces `token-trace-macos-x86_64.tar.gz`, `token-trace-macos-aarch64.tar.gz`, `token-trace-linux-x86_64.tar.gz`, and `token-trace-linux-aarch64.tar.gz` each containing `token-trace` at the archive root with executable permissions preserved and zero `._*` sidecar entries

#### Scenario: SHA256SUMS.txt lists and validates all six archives
- **WHEN** the bundling stage consolidates artifacts from all six matrix legs
- **THEN** it verifies all six expected archive files are present, generates `SHA256SUMS.txt` sorted lexicographically by filename in standard two-space `sha256sum` format, and passes `sha256sum -c SHA256SUMS.txt`

### Requirement: Zero-secret least-privilege GitHub Release publication
The workflow MUST succeed using only GitHub's built-in `GITHUB_TOKEN` with zero external secrets, defaulting workflow permissions to `contents: read` and granting `contents: write` exclusively to the `v*`-tag release job, which SHALL idempotently create or update the GitHub Release with generated release notes and all six platform archives plus `SHA256SUMS.txt`.

#### Scenario: Pushing a new version tag creates a GitHub Release with notes and seven assets
- **WHEN** a new `v*` tag is pushed and no GitHub Release exists yet for that tag
- **THEN** the release job creates the GitHub Release for that tag with automatically generated release notes (marking hyphenated tags such as `v0.1.0-rc.1` as pre-releases) and attaches all six platform archives plus `SHA256SUMS.txt`

#### Scenario: Re-running a release tag or uploading to a pre-drafted release updates assets idempotently
- **WHEN** a GitHub Release already exists for the pushed `v*` tag
- **THEN** the release job uploads and replaces (`--clobber`) all six platform archives and `SHA256SUMS.txt` without failing or overwriting existing custom release notes

#### Scenario: Build and bundling jobs run strictly read-only without external secrets
- **WHEN** the build matrix and checksum bundling jobs execute on either public or private repositories
- **THEN** they run with `contents: read` permissions only and require zero repository or organization secrets beyond the automatic `GITHUB_TOKEN`
