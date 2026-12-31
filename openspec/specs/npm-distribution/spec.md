# npm-distribution Specification

## Purpose

Defines the `1+6` `@token-trace/*` npm package topology, provenance and `.tgz` payload contracts, LF shebang and nested ignore hygiene, `@token-trace/app` CLI binary resolution with ephemeral `npx` passthrough and non-`_npx` bidirectional highest-version alignment, guarded fail-open global `postinstall` desktop setup, and hermetic offline Node verification.

## Requirements

### Requirement: Scoped 1+6 npm package topology, provenance metadata, and payload layout
The system SHALL distribute Token Trace through one primary package (`@token-trace/app`) and six platform binary packages (`@token-trace/win32-x64`, `@token-trace/win32-arm64`, `@token-trace/darwin-arm64`, `@token-trace/darwin-x64`, `@token-trace/linux-x64`, and `@token-trace/linux-arm64`) sharing an identical SemVer version synced to `Cargo.toml`, public `Apache-2.0` provenance metadata, and explicit payload whitelists.

#### Scenario: All seven manifests declare synced versions, public access, and provenance repository metadata
- **WHEN** the seven `npm/*/package.json` manifests are inspected or staged for packaging
- **THEN** every manifest declares `"version"` identical to `[workspace.package].version` in `Cargo.toml` (`"0.6.0"`), `"license": "Apache-2.0"`, `"repository": { "type": "git", "url": "git+https://github.com/wakefun/token-trace.git" }`, `"publishConfig": { "access": "public" }`, and an explicit `"files"` whitelist

#### Scenario: Primary package locks exact platform optionalDependencies and single CLI bin entry
- **WHEN** `@token-trace/app`'s `package.json` is inspected
- **THEN** it declares `"bin": { "token-trace": "bin/token-trace.js" }`, `"scripts": { "postinstall": "node scripts/postinstall.js" }`, zero runtime `"dependencies"`, and `"optionalDependencies"` pinning all six `@token-trace/<os>-<arch>` packages to the exact same version string without `^`, `~`, or range operators

#### Scenario: Platform packages enforce os and cpu constraints and self-updater tarball payload contracts
- **WHEN** each `@token-trace/<os>-<arch>` package is staged and packed via `npm pack`
- **THEN** its `package.json` restricts `"os"` and `"cpu"` to single-element arrays matching its target (`win32`/`darwin`/`linux` × `x64`/`arm64`)
- **AND** the resulting `.tgz` contains `package/bin/token-trace.exe` on Windows, `package/Token Trace.app/**` (including `Contents/Info.plist`, `Contents/PkgInfo`, `Contents/Resources/AppIcon.icns`, mode `0755` `Contents/MacOS/token-trace`, and zero `._*` AppleDouble entries) on macOS, or mode `0755` `package/bin/token-trace` plus `package/assets/icon.png` on Linux

### Requirement: LF line-ending enforcement and nested npm repository hygiene
All JavaScript launcher, postinstall, and packaging scripts SHALL preserve LF-only line endings across checkouts and packed tarballs so Unix shebang execution succeeds, and temporary npm staging or pack artifacts SHALL be ignored via a nested `npm/.gitignore` without modifying the root `.gitignore`.

#### Scenario: Unix shebang scripts retain LF line endings on Windows checkouts and tarballs
- **WHEN** the repository is checked out on Windows or `@token-trace/app` is packed into a `.tgz`
- **THEN** `.gitattributes` enforces `eol=lf` on `npm/**/*.js`, `scripts/**/*.js`, and `scripts/**/*.mjs`, and `package/bin/token-trace.js` inside the packed `.tgz` starts with `#!/usr/bin/env node\n` containing zero `\r` bytes and executable mode `0755`

#### Scenario: Nested npm ignore keeps temporary pack and node_modules artifacts out of version control
- **WHEN** local offline staging, `npm pack`, or Node tests run under `npm/`
- **THEN** `npm/.gitignore` ignores `node_modules/`, `*.tgz`, `.stage/`, `dist/`, and staged platform binary payload paths while the root `.gitignore` remains untouched

### Requirement: Platform binary resolution and actionable launcher diagnostics
The `@token-trace/app` CLI launcher (`bin/token-trace.js`) SHALL map `(process.platform, process.arch)` to the corresponding `@token-trace/<os>-<arch>` package and bundled native executable, and MUST exit with status code `1` and an actionable `stderr` message on unsupported platforms or missing optional platform packages.

#### Scenario: Supported six-platform matrix resolves the bundled native executable
- **WHEN** `bin/token-trace.js` resolves the runtime binary across `win32` (`x64`, `arm64`), `darwin` (`arm64`, `x64`), and `linux` (`x64`, `arm64`)
- **THEN** it locates `bin/token-trace.exe` inside `@token-trace/win32-<arch>`, `Token Trace.app/Contents/MacOS/token-trace` inside `@token-trace/darwin-<arch>`, or `bin/token-trace` inside `@token-trace/linux-<arch>`

#### Scenario: Unsupported OS or CPU architecture fails cleanly with supported-target guidance
- **WHEN** `bin/token-trace.js` runs on an unsupported `(process.platform, process.arch)` combination (such as `freebsd/x64` or `linux/ia32`)
- **THEN** it writes an actionable diagnostic to `stderr` listing the six supported targets and the GitHub Releases / Cargo source build URL and exits with code `1`

#### Scenario: Missing optional platform dependency prints actionable reinstall hint
- **WHEN** `bin/token-trace.js` runs on a supported platform whose `@token-trace/<os>-<arch>` package or binary is absent (for example after `npm install --omit=optional`)
- **THEN** it writes a clear `stderr` hint instructing the user to reinstall `@token-trace/app` without `--omit=optional` / `--no-optional` and exits with code `1`

### Requirement: Ephemeral npx execution with zero unrequested desktop side effects
When invoked from an ephemeral `_npx` cache directory (`/_npx/` or `\_npx\`), `bin/token-trace.js` SHALL execute the bundled native binary directly while forwarding all CLI arguments, standard streams, and the child exit status, and MUST perform zero implicit desktop installation or version-alignment mutations.

#### Scenario: Default npx invocation launches bundled binary with zero desktop mutations
- **WHEN** `bin/token-trace.js` runs from a path containing an `_npx` directory component without `--install` or `--uninstall`
- **THEN** it spawns the bundled native binary directly with the user's arguments, creates zero desktop shortcuts, menu entries, or `/Applications` bundles, and exits with the child process's exit code

#### Scenario: Explicit npx --install or --uninstall forwards lifecycle flag to bundled binary
- **WHEN** `bin/token-trace.js` runs from an `_npx` cache path with `--install` (with or without `--quiet`) or `--uninstall`
- **THEN** it invokes the bundled native binary directly with those exact arguments and propagates its stdout, stderr, and exit code

### Requirement: Global CLI bidirectional highest-version alignment with installed desktop copy
When invoked from a non-`_npx` path without `--install` or `--uninstall`, `bin/token-trace.js` SHALL inspect the canonical OS desktop install location(s) and compare SemVer versions: silently upgrading an older installed desktop copy when `node_modules` is newer (unless `TOKEN_TRACE_NO_DESKTOP=1`), forwarding execution to a newer self-updated desktop copy, and creating zero shortcuts when no desktop copy exists.

#### Scenario: Newer global node_modules version silently upgrades existing desktop installation
- **WHEN** `bin/token-trace.js` runs outside `_npx` without `--install` or `--uninstall`, an installed desktop copy exists with a lower SemVer version than `node_modules`, and `TOKEN_TRACE_NO_DESKTOP` is not `"1"`
- **THEN** the launcher runs `<bundled_bin> --install --quiet` (treating any upgrade error as non-fatal) and proceeds to execute the `node_modules` binary with the user's arguments

#### Scenario: TOKEN_TRACE_NO_DESKTOP=1 suppresses silent desktop upgrade when node_modules is newer
- **WHEN** `bin/token-trace.js` runs outside `_npx` with `TOKEN_TRACE_NO_DESKTOP=1` while an older desktop copy exists
- **THEN** the launcher skips `--install --quiet` and executes the `node_modules` binary directly with the user's arguments

#### Scenario: Newer self-updated desktop installation receives forwarded CLI execution
- **WHEN** `bin/token-trace.js` runs outside `_npx` without `--install` or `--uninstall` and an installed desktop copy (checking both `/Applications/Token Trace.app` and `~/Applications/Token Trace.app` on macOS) reports a higher SemVer version via `--version` than `node_modules`
- **THEN** the launcher forwards execution, all CLI arguments, standard streams, and the exit code directly to that newer installed desktop executable

#### Scenario: Absent desktop installation or equal versions run node_modules binary without shortcut creation
- **WHEN** `bin/token-trace.js` runs outside `_npx` without `--install` or `--uninstall` and either no installed desktop copy exists or its SemVer version equals the `node_modules` version
- **THEN** the launcher executes the `node_modules` binary directly without invoking `--install` or creating shortcuts

#### Scenario: Explicit --install or --uninstall on global CLI always executes bundled binary directly
- **WHEN** `bin/token-trace.js` runs outside `_npx` with `--install` or `--uninstall`
- **THEN** it bypasses desktop version forwarding and executes the `node_modules` binary directly with the user's arguments

### Requirement: Guarded fail-open global postinstall desktop integration
The `@token-trace/app` `scripts/postinstall.js` hook SHALL invoke `<bundled_bin> --install --quiet` exclusively when `npm_config_global === "true"`, no CI environment indicator is active, `TOKEN_TRACE_NO_DESKTOP !== "1"`, and the package path is outside `_npx`, and MUST catch all errors and exit with status code `0`.

#### Scenario: Interactive global npm install triggers quiet native desktop installation
- **WHEN** `scripts/postinstall.js` runs with `npm_config_global=true`, no CI environment variable set, `TOKEN_TRACE_NO_DESKTOP` not equal to `"1"`, and a non-`_npx` package path
- **THEN** it invokes `<bundled_bin> --install --quiet` and exits with status code `0`

#### Scenario: Local install, CI environment, npx cache, or TOKEN_TRACE_NO_DESKTOP=1 skips desktop setup
- **WHEN** `scripts/postinstall.js` runs with `npm_config_global` unset or `"false"`, an active CI environment variable (such as `CI=true` or `GITHUB_ACTIONS=true`), `TOKEN_TRACE_NO_DESKTOP=1`, or an `_npx` package path
- **THEN** it spawns zero `--install` child processes and exits with status code `0`

#### Scenario: Missing binary or failing --install during postinstall logs non-blocking hint and exits zero
- **WHEN** `scripts/postinstall.js` qualifies for global desktop setup but the platform binary is missing or `--install --quiet` returns non-zero or throws an error
- **THEN** it prints at most a concise non-blocking hint suggesting `token-trace --install` and exits with status code `0`

### Requirement: Hermetic offline Node testability and synced npm release documentation
The npm launcher, `postinstall` hook, and staging/verification scripts SHALL support explicit path and environment overrides so automated `node --test` suites and `npm pack` checks execute strictly offline inside temporary directories, and `README.md` SHALL document npm as the primary installation channel with workspace and all seven `npm/*/package.json` manifests synchronized to the active release SemVer (`0.6.0` / `v0.6.0`).

#### Scenario: Automated Node test suite validates launcher, postinstall, and packed tarballs offline in temp directories
- **WHEN** `node --test` runs locally or in CI
- **THEN** it verifies `_npx` zero-side-effect passthrough, `node_modules > desktop` silent upgrade, `desktop > node_modules` forwarding, `postinstall.js` guards and fail-open exit `0`, and offline 7-package staging plus `npm pack` `.tgz` validation strictly inside temporary directories with zero network calls and zero host desktop mutations

#### Scenario: README documents npm primary workflows alongside GitHub Releases fallback and synced workspace release version
- **WHEN** user documentation and workspace versions are prepared for release `v0.6.0`
- **THEN** `README.md` presents `npx @token-trace/app@latest --install`, `npx @token-trace/app`, `npm i -g @token-trace/app`, `--uninstall`, `TOKEN_TRACE_NO_DESKTOP=1`, and in-app auto-update ahead of GitHub Releases offline archives, and `[workspace.package].version`, `Cargo.lock`, and all seven `npm/*/package.json` manifests report version `0.6.0`
