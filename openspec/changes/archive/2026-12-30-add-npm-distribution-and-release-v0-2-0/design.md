# Design

## Context

See `proposal.md` (`## Why`) for motivation and `specs/npm-distribution/spec.md` plus `specs/release-automation/spec.md` for behavioral contracts.

Six existing repository and ecosystem facts shape the implementation:
1. **Upstream Rust CLI and Self-Updater Contracts (Archived Changes 1 & 2)**:
   - `crates/token-trace/src/cli.rs` & `desktop_install.rs` already implement `token-trace --version` (`token-trace <CARGO_PKG_VERSION>`), `token-trace --install [--quiet]`, `token-trace --uninstall [--quiet]`, and `is_npx_cache_path` (`_npx` path segment detection).
   - `crates/token-trace/src/updater.rs::validate_staged_payload` expects platform `.tgz` tarballs downloaded from `registry.npmjs.org` / `registry.npmmirror.com` to unpack into:
     - Windows (`@token-trace/win32-{x64,arm64}`): `package/bin/token-trace.exe`
     - macOS (`@token-trace/darwin-{arm64,x64}`): `package/Token Trace.app/**` containing `Contents/Info.plist` and mode `0755` `Contents/MacOS/token-trace` (with `._*` AppleDouble entries omitted)
     - Linux (`@token-trace/linux-{x64,arm64}`): mode `0755` `package/bin/token-trace` (plus `package/assets/icon.png` per the npm distribution topology)
2. **Pre-Configured npm OIDC Trusted Publishing Baseline (`tmp/npm-bootstrap/`)**:
   - All 7 `@token-trace/*` packages are already published at placeholder `0.0.0` on `npmjs.com` with public access and OIDC Trusted Publisher bindings fixed to `wakefun/token-trace` and workflow filename `.github/workflows/release.yml` (empty Environment, `Allow npm publish` + `Allow npm dist-tag`). Consequently, `.github/workflows/release.yml` MUST remain the single release workflow file and every `package.json` MUST preserve `"repository": { "type": "git", "url": "git+https://github.com/wakefun/token-trace.git" }`, `"license": "Apache-2.0"`, and `"publishConfig": { "access": "public" }`.
3. **Existing `bundle` Job Strict Archive Count in `.github/workflows/release.yml`**:
   - The `bundle` job downloads `pattern: release-*` into `dist/` and asserts that **exact** 6 files (`token-trace-linux-{aarch64,x86_64}.tar.gz`, `token-trace-macos-{aarch64,x86_64}.dmg`, `token-trace-windows-{aarch64,x86_64}.zip`) exist in `dist/`. Adding npm staging files inside `release-*` would break `bundle`.
4. **GitHub Actions `upload-artifact@v4` Strips Unix File Permissions**:
   - `actions/upload-artifact@v4` packages files into a flat zip that discards POSIX `0755` executable bits and symlinks unless Unix payloads are wrapped inside a `.tar.gz` before upload or explicitly `chmod 0755`'d on a Linux runner prior to `npm pack`.
5. **Windows ARM64 `ring 0.17` Cross-Compilation**:
   - Change 2 introduced `rustls` backed by `ring 0.17`. When cross-compiling `ring 0.17` for `aarch64-pc-windows-msvc` on `windows-latest`, `ring`'s `build.rs` invokes `clang.exe` (`--target=aarch64-pc-windows-msvc`) to assemble ARM64 crypto routines. On `windows-latest`, LLVM is preinstalled (`C:\Program Files\LLVM\bin\clang.exe` or Visual Studio's `VC\Tools\Llvm\x64\bin`) but is not guaranteed to be on the default `pwsh` `PATH`.
6. **Dirty-Tree Hygiene Constraint**:
   - Root `.gitignore` has pre-existing local modifications and MUST NOT be touched; all npm ignores must live in `npm/.gitignore`, and `.gitattributes` currently only normalizes `*.sh text eol=lf`.

## Goals / Non-Goals

**Goals:**
- Provide a zero-runtime-dependency `1+6` `@token-trace/*` npm package tree under `npm/` whose packed `.tgz` tarballs satisfy both npm CLI installation (`npx` / `npm i -g`) and Change 2's pure-Rust `SHA-512` in-app self-updater.
- Guarantee deterministic LF shebangs (`#!/usr/bin/env node\n`), POSIX `0755` tar permissions on Unix executables and `bin/token-trace.js`, zero `._*` AppleDouble entries, and byte-identical reuse of the ad-hoc signed macOS `Token Trace.app` across `.dmg` and `@token-trace/darwin-<arch>`.
- Upgrade `.github/workflows/release.yml` into a zero-secret dual-channel release pipeline with hard tag-version enforcement, offline `pack-npm` tarball verification on both `workflow_dispatch` and `v*` tags, and platform-first / `@token-trace/app`-last idempotent OIDC Trusted Publishing on `v*` tags.
- Make every JS launcher, `postinstall`, staging, and `.tgz` verification path 100% testable offline via `node --test` inside temporary directories on Windows, macOS, and Linux.

**Non-Goals:**
- Downloading native binaries over HTTP during `postinstall` (all binaries ship directly inside the 6 platform `.tgz` tarballs).
- Introducing third-party npm dependencies (`node_modules`) into `@token-trace/app` or repository build scripts.
- Running `npm publish`, touching real host desktop folders, or creating Git commits/tags during local development and verification.

## Decisions

### 1. Out-of-Tree Staged `1+6` Package Topology, Nested `npm/.gitignore`, and `.gitattributes` LF Rules
- **Choice**:
  - Track clean source templates under `npm/`:
    - `npm/.gitignore`: ignores `node_modules/`, `*.tgz`, `.stage/`, `dist/`, `win32-*/bin/`, `linux-*/bin/`, `linux-*/assets/`, and `darwin-*/Token Trace.app/` while keeping `npm/app/bin/token-trace.js`, `npm/app/scripts/postinstall.js`, `npm/*/package.json`, `npm/*/index.js`, and `npm/*/README.md` tracked. Root `.gitignore` is untouched.
    - `npm/app/`: `package.json`, `README.md`, `bin/token-trace.js`, `scripts/postinstall.js`.
    - `npm/{win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/`: `package.json`, `index.js`, `README.md`.
  - Extend `.gitattributes` with `npm/**/*.js text eol=lf`, `scripts/**/*.js text eol=lf`, and `scripts/**/*.mjs text eol=lf` (alongside `*.sh text eol=lf`).
  - Perform all binary injection and `npm pack` calls in an **out-of-tree temporary/staging directory** via `scripts/stage-npm-packages.mjs` (`--source-dir npm --payloads-dir <dir> --stage-dir <tmp> --out-dir <tarballs>`), copying the tracked templates into `<stage-dir>/<pkg>` before placing binaries/bundles and invoking `npm pack --pack-destination <out-dir>`.
- **Rationale**: Out-of-tree staging keeps the git working tree completely clean during both local `node --test` runs and CI `pack-npm`, while explicit `"files"` whitelists in each `package.json` (`["bin/token-trace.js", "scripts/postinstall.js", "README.md"]` for `app`; `["index.js", "bin/token-trace.exe", "README.md"]` for `win32-*`; `["index.js", "Token Trace.app", "README.md"]` for `darwin-*`; `["index.js", "bin/token-trace", "assets/icon.png", "README.md"]` for `linux-*`) guarantee `npm pack` fails or gets caught immediately by `verify-npm-packages.mjs` if any payload is missing.
- **Alternatives considered**:
  - *Mutating `npm/<pkg>/` directories in-place before `npm pack`*: Leaves untracked binaries in the workspace during local test runs and risks accidental stale-binary packaging across architectures.

### 2. Zero-Dependency CommonJS `bin/token-trace.js` with `_npx` Detection, Bidirectional SemVer Alignment, and Test Seams
- **Choice**:
  - Implement `npm/app/bin/token-trace.js` in strict CommonJS (`#!/usr/bin/env node\n'use strict';`) using only Node built-ins (`node:fs`, `node:path`, `node:os`, `node:child_process`, `node:module`).
  - **Platform resolution**: Map `(platform, arch)` to:
    - `win32/x64` -> `@token-trace/win32-x64` (`bin/token-trace.exe`)
    - `win32/arm64` -> `@token-trace/win32-arm64` (`bin/token-trace.exe`)
    - `darwin/arm64` -> `@token-trace/darwin-arm64` (`Token Trace.app/Contents/MacOS/token-trace`)
    - `darwin/x64` -> `@token-trace/darwin-x64` (`Token Trace.app/Contents/MacOS/token-trace`)
    - `linux/x64` -> `@token-trace/linux-x64` (`bin/token-trace`)
    - `linux/arm64` -> `@token-trace/linux-arm64` (`bin/token-trace`)
    Resolve `<pkg>/package.json` via `require.resolve` (with sibling `../../<dir>/package.json` fallback for non-hoisted layouts). On Unix, best-effort `fs.chmodSync(bundledBin, 0o755)` if the file lacks execute permission. Emit clear `stderr` instructions and exit `1` on unsupported `(platform, arch)` or missing optional package/binary.
  - **`_npx` detection**: Classify execution as ephemeral `npx` when the launcher path (`TOKEN_TRACE_TEST_LAUNCHER_PATH` override, else `__dirname` or `fs.realpathSync(__dirname)`) or resolved binary path contains a path segment matching `_npx` case-insensitively (`split(/[\\/]+/)`), matching Rust's `desktop_install::is_npx_cache_path`.
  - **Bidirectional highest-version alignment (only when `!isNpx` and `!args.includes('--install')` and `!args.includes('--uninstall')`)**:
    1. Resolve canonical OS desktop executable candidate paths (or `TOKEN_TRACE_TEST_DESKTOP_PATHS` JSON/delimiter override in tests so tests never inspect real host paths):
       - `win32`: `%LOCALAPPDATA%\Programs\Token Trace\token-trace.exe` (falling back to `%USERPROFILE%\AppData\Local\Programs\Token Trace\token-trace.exe`).
       - `darwin`: both `/Applications/Token Trace.app/Contents/MacOS/token-trace` and `~/Applications/Token Trace.app/Contents/MacOS/token-trace`.
       - `linux`: `${XDG_DATA_HOME || ~/.local/share}/token-trace/token-trace`.
    2. Filter to existing files; if none exist, execute `<bundled_bin>` directly with `args` (preserving user opt-out after `TOKEN_TRACE_NO_DESKTOP=1` or `--uninstall`).
    3. For existing desktop candidate(s), probe `spawnSync(candidate, ['--version'], { encoding: 'utf8', timeout: 3000, windowsHide: true })`, parse `token-trace <semver>`, and pick the candidate with the highest valid SemVer 2.0.0 version (ignoring broken/unparseable candidates safely).
    4. Compare `bundledVersion` (from `package.json` `version`, or `TOKEN_TRACE_TEST_BUNDLED_VERSION` / `--version` fallback) against `desktopVersion` using a built-in SemVer 2.0.0 comparator (`major`, `minor`, `patch`, and pre-release identifier precedence where `0.2.0 > 0.2.0-rc.1`):
       - `bundledVersion > desktopVersion`: if `env.TOKEN_TRACE_NO_DESKTOP !== '1'`, invoke `spawnSync(bundledBin, ['--install', '--quiet'], { stdio: 'ignore', timeout: 15000, windowsHide: true })` inside `try / catch`, then execute `<bundled_bin>` with `args`.
       - `desktopVersion > bundledVersion`: execute `<desktop_bin>` with `args`.
       - `desktopVersion === bundledVersion`: execute `<bundled_bin>` with `args`.
  - **Execution & exit propagation**: Run `spawnSync(targetBin, args, { stdio: 'inherit', windowsHide: false })` and propagate `result.status` (or signal exit code `1`) via `process.exit(...)`. Export pure helper functions (`resolvePlatformTarget`, `isNpxPath`, `parseSemver`, `compareSemver`, `selectExecutionPlan`, `runCli`) when `require.main !== module`.
- **Rationale**: Zero npm runtime dependencies keep `@token-trace/app` tiny (~4 KB), immune to third-party supply-chain breakage, and instant to start under `npx`, while test environment overrides and module exports allow `node --test` to test every branch across all 3 simulated OSes on any developer machine.
- **Alternatives considered**:
  - *Adding the `semver` npm package to `"dependencies"`*: Introduces external transitive dependency resolution on every `npx @token-trace/app` run for ~40 lines of standard SemVer 2.0.0 comparison logic.
  - *Detaching GUI spawns asynchronously in `bin/token-trace.js`*: Breaks exit-code forwarding for CLI invocations and can allow `npx` to terminate or clean up ephemeral context prematurely.

### 3. Guarded Fail-Open `scripts/postinstall.js`
- **Choice**:
  - Implement `npm/app/scripts/postinstall.js` checking four mandatory preconditions before doing any work:
    1. `env.npm_config_global === 'true'`
    2. `!isCiEnv(env)` (detecting `CI` not `'false'`/`'0'`, `GITHUB_ACTIONS`, `CONTINUOUS_INTEGRATION`, `GITLAB_CI`, `CIRCLECI`, `BUILDKITE`, `TF_BUILD`, `JENKINS_URL`, `BUILD_NUMBER`)
    3. `env.TOKEN_TRACE_NO_DESKTOP !== '1'`
    4. `!isNpxPath(launcherPath)`
  - When all four pass, resolve `<bundled_bin>` and execute `spawnSync(bundledBin, ['--install', '--quiet'], { stdio: 'ignore', timeout: 20000, windowsHide: true })`.
  - Wrap the entire script in `try / catch`, emit at most a single-line non-blocking `console.warn` hint (`Run "token-trace --install" manually to create desktop shortcuts.`) if the binary is absent or exits non-zero, and unconditionally exit with code `0`.
- **Rationale**: Global interactive `npm i -g @token-trace/app` users immediately get native Start Menu / Desktop shortcuts or `/Applications/Token Trace.app`, while CI caches, local project `node_modules`, `npx`, and `TOKEN_TRACE_NO_DESKTOP=1` environments experience zero side effects and `npm install` can never fail on desktop permission quirks.
- **Alternatives considered**:
  - *Shelling out to `powershell.exe` / `osascript` in `postinstall.js`*: Duplicates Rust `desktop_install` logic and triggers Windows Defender script-persistence heuristics.

### 4. Shared macOS `Token Trace.app` Builder (`scripts/build-macos-app.sh`) & Separate `npm-payload-*` CI Artifact Namespace
- **Choice**:
  - Extract `Token Trace.app` assembly, `Info.plist` generation (`plutil -lint`), 10-slice Retina `AppIcon.icns` compilation (`sips` + `iconutil`), `xattr -cr`, `codesign --force --deep --sign -`, `codesign --verify --deep --strict`, and zero-`._*` assertion from `scripts/package-macos-dmg.sh` into `scripts/build-macos-app.sh <target-triple> <expected-lipo-arch> <binary-path> <output-app-path>`.
  - Refactor `scripts/package-macos-dmg.sh` to accept `<target-triple> <expected-lipo-arch> <binary-path> <output-dmg-path> [optional-output-app-tar-gz]`:
    1. Calls `scripts/build-macos-app.sh` once to build and ad-hoc sign `${dmg_stage}/Token Trace.app`.
    2. When the 5th argument `[optional-output-app-tar-gz]` is provided, archives `${dmg_stage}/Token Trace.app` immediately—**before** `ln -s /Applications "${dmg_stage}/Applications"`—via `COPYFILE_DISABLE=1 tar -C "${dmg_stage}" -czf "${output_app_tgz}" "Token Trace.app"`, and verifies `tar -tzf` contains `Token Trace.app/Contents/MacOS/token-trace`, zero `._*` entries, and no `Applications` symlink.
    3. Adds `ln -s /Applications "${dmg_stage}/Applications"`, builds the `UDZO` `.dmg`, mounts read-only, runs all existing DMG checks + native `--verify-local --json` smoke test, and detaches cleanly.
  - In `.github/workflows/release.yml` `build`:
    - Keep `dist/*` uploaded to `release-*` strictly unchanged so `bundle` continues verifying the exact 6 GitHub Release archives.
    - Stage and upload a separate `npm-payload-${{ matrix.label }}` artifact from each `build` leg containing:
      - Windows: `npm-payload/win32-x64/token-trace.exe` and `npm-payload/win32-arm64/token-trace.exe`
      - macOS: `npm-payload/darwin-x64/Token-Trace-app.tar.gz` and `npm-payload/darwin-arm64/Token-Trace-app.tar.gz` (preserving `0755` permissions and `_CodeSignature/CodeResources`)
      - Linux: `npm-payload/linux-x64/token-trace.tar.gz` and `npm-payload/linux-arm64/token-trace.tar.gz` (preserving `0755` permissions)
- **Rationale**: Wrapping macOS `Token Trace.app` and Linux `token-trace` in `COPYFILE_DISABLE=1 tar -czf` before `actions/upload-artifact@v4` preserves POSIX `0755` executable bits and macOS ad-hoc `_CodeSignature` resources across GitHub Actions zip artifact transport, while keeping `npm-payload-*` separate from `release-*` preserves 100% compatibility with `bundle`.
- **Alternatives considered**:
  - *Uploading raw `Token Trace.app` directory via `actions/upload-artifact@v4`*: `upload-artifact` zips files without Unix mode bits, turning `Contents/MacOS/token-trace` into `0644` and invalidating or breaking execution on unpack.
  - *Extracting `Token Trace.app` from `.dmg` in `pack-npm`*: `pack-npm` runs on `ubuntu-latest` where `hdiutil` is unavailable.

### 5. Windows ARM64 `ring 0.17` `clang.exe` Cross-Compilation Step
- **Choice**:
  - Add an explicit `Ensure LLVM clang.exe is on PATH for ARM64 ring build` step (`if: matrix.target == 'aarch64-pc-windows-msvc'`) in `.github/workflows/release.yml` right after verifying `Microsoft.VisualStudio.Component.VC.Tools.ARM64`:
    - Check `Get-Command clang.exe -ErrorAction SilentlyContinue`.
    - If not on `PATH`, probe `C:\Program Files\LLVM\bin\clang.exe` and Visual Studio's `$vsInstallPath\VC\Tools\Llvm\x64\bin\clang.exe` (falling back to `choco install llvm --no-progress -y` only if neither preinstalled path exists), append the directory to `$env:GITHUB_PATH` and `$env:PATH`, and assert `& clang.exe --version` exits `0`.
- **Rationale**: `ring 0.17` requires `clang.exe` to assemble ARM64 routines when targeting `aarch64-pc-windows-msvc`; verifying and exporting `C:\Program Files\LLVM\bin` to `GITHUB_PATH` uses the preinstalled runner toolchain in `< 1s` without flaky network installs.
- **Alternatives considered**:
  - *Switching `rustls` from `ring` to `aws-lc-rs`*: Explicitly prohibited by `auto-update` spec because `aws-lc-sys` pulls CMake + NASM across cross targets.

### 6. Pure-Node `.tgz` Tar Header Verifier (`scripts/verify-npm-packages.mjs`) & Ordered Idempotent `publish-npm` OIDC Job
- **Choice**:
  - Implement `scripts/verify-npm-packages.mjs` using Node built-in `node:zlib` (`gunzipSync`) and a built-in POSIX USTAR/PAX 512-byte tar block parser (zero external npm packages and zero reliance on platform-specific BSD vs. GNU vs. Windows `tar.exe` `-tvf` output formatting):
    - Decompresses all 7 `.tgz` tarballs in memory and inspects every tar entry's path, octal `mode` field, type flag, and file byte contents.
    - Asserts:
      1. Exact version parity across `Cargo.toml` `[workspace.package].version`, all 7 packed `package/package.json` manifests, `@token-trace/app` `optionalDependencies` (exact version strings, zero `^`/`~`), and `GITHUB_REF_NAME` (`${tag#v}`) when `--tag` / `refs/tags/v*` is active.
      2. Required provenance & access fields on all 7 packages: `license === "Apache-2.0"`, `repository.type === "git"`, `repository.url === "git+https://github.com/wakefun/token-trace.git"`, `publishConfig.access === "public"`, and exact single-element `os` / `cpu` arrays on the 6 platform packages.
      3. Zero `._*` AppleDouble entries and zero paths outside `package/` across all 7 tarballs.
      4. `package/bin/token-trace.js` in `@token-trace/app` starts with `#!/usr/bin/env node\n`, contains **zero `\r` (`0x0D`) bytes**, and carries executable mode (`(mode & 0o111) !== 0` on POSIX pack hosts).
      5. Platform payload presence and permissions:
         - `win32-{x64,arm64}`: non-empty `package/bin/token-trace.exe`
         - `darwin-{arm64,x64}`: `package/Token Trace.app/Contents/Info.plist`, `PkgInfo`, `Resources/AppIcon.icns`, and non-empty `Contents/MacOS/token-trace` (plus `Contents/_CodeSignature/CodeResources` in CI builds) with mode `0755` (`(mode & 0o777) === 0o755` on POSIX pack hosts)
         - `linux-{x64,arm64}`: non-empty `package/bin/token-trace` with mode `0755` and `package/assets/icon.png` (valid PNG header)
  - Structure `.github/workflows/release.yml` downstream jobs:
    - Hard version gate: check `tag_version == cargo_version == all 7 npm package.json versions` with `exit 1` on `refs/tags/v*` in `build` (fail-fast), `pack-npm`, `publish`, and `publish-npm`.
    - `pack-npm` (`needs: build`, `runs-on: ubuntu-latest`, `permissions: { contents: read }`): runs on **both** `workflow_dispatch` and `v*` tags; stages all 7 packages in `$RUNNER_TEMP`, sets `chmod 0755` on Unix executables and `bin/token-trace.js`, runs `npm pack`, runs `node scripts/verify-npm-packages.mjs --require-posix-modes`, and uploads the 7 `.tgz` files + `pack-manifest.json` as workflow artifact `token-trace-npm-tarballs`.
    - `publish` (`needs: [bundle, pack-npm]`, `if: startsWith(github.ref, 'refs/tags/v')`, `permissions: { contents: write }`): publishes GitHub Release archives + `SHA256SUMS.txt`.
    - `publish-npm` (`needs: [build, bundle, pack-npm]`, `if: startsWith(github.ref, 'refs/tags/v')`, `runs-on: ubuntu-latest`, `permissions: { contents: read, id-token: write }`):
      - Runs `actions/checkout@v4` (required by `npm publish --provenance` to verify git remote/SHA metadata) and `actions/setup-node@v4` with `node-version: '22.14.0'` (**without** `registry-url`, preventing `setup-node` from writing a placeholder `_authToken=${NODE_AUTH_TOKEN}` `.npmrc` line that overrides native npm OIDC exchange).
      - Verifies `Node.js >= 22.14` and upgrades global `npm` via `npm install -g "npm@>=11.5.1"` if the runner's bundled `npm` is `< 11.5.1`, explicitly unsetting `NPM_TOKEN` and `NODE_AUTH_TOKEN`.
      - Downloads `token-trace-npm-tarballs`, re-runs `node scripts/verify-npm-packages.mjs --require-posix-modes --expected-tag "${GITHUB_REF_NAME}"`, and computes `dist_tag` (`next` if version contains `-`, else `latest`).
      - Loops over the **6 platform tarballs first**: checks `npm view "${pkg}@${version}" version --registry https://registry.npmjs.org`; if equal to `${version}`, logs and skips idempotently; else runs `npm publish "${tarball}" --provenance --access public --tag "${dist_tag}" --registry https://registry.npmjs.org`.
      - Polls `npm view "${pkg}@${version}" version --registry https://registry.npmjs.org` across all 6 platform packages (up to 6 attempts × 5s backoff) to confirm registry replication before publishing `@token-trace/app`.
      - Publishes `@token-trace/app` **strictly last** (with the same `npm view` idempotency guard).
- **Rationale**: Parsing USTAR/PAX headers directly in Node makes `.tgz` mode, shebang, and payload assertions identical across Windows local R&D and Linux CI. Omitting `setup-node`'s `registry-url` `.npmrc` token stub avoids the well-known OIDC authentication collision in `npm >= 11.5.1`, and the platform-first + availability-poll barrier prevents transient `ETARGET` 404s on `optionalDependencies` immediately after release.
- **Alternatives considered**:
  - *Publishing all 7 packages in parallel*: Can expose `@token-trace/app@0.2.0` before one of its 6 `optionalDependencies` finishes publishing, or leave `@token-trace/app` live if a platform publish fails mid-way.

### 7. Workspace `0.2.0` Version Bump, `README.md` Restructure, and Strict Local Safety Boundary
- **Choice**:
  - Bump `[workspace.package].version` in `Cargo.toml` from `"0.1.1"` to `"0.2.0"`, refresh workspace package entries in `Cargo.lock` via `cargo check --workspace` / `cargo test --workspace --locked`, and set `"version": "0.2.0"` across all 7 `npm/*/package.json` files (and `@token-trace/app`'s 6 `optionalDependencies`).
  - Restructure `README.md`'s installation and release sections so npm (`npx @token-trace/app@latest --install`, `npx @token-trace/app`, `npm install -g @token-trace/app`, `npx @token-trace/app --uninstall` / `token-trace --uninstall`, `TOKEN_TRACE_NO_DESKTOP=1`, and in-app auto-update) is presented first as the primary recommended workflow, followed by GitHub Releases offline archives and dual-channel CI release documentation.
- **Rationale**: Aligning `Cargo.toml`, `Cargo.lock`, and `npm/*/package.json` at `0.2.0` makes the repository immediately ready for the maintainer to tag `v0.2.0` after archiving Change 3 while keeping Change 2's `0.1.1 -> 0.2.0` unit test fixtures meaningful and verifying `token-trace --version` outputs `token-trace 0.2.0`.

## Risks / Trade-offs

- **[`actions/setup-node` injecting empty `_authToken` into `.npmrc` and breaking OIDC]** → Omit `registry-url` on `actions/setup-node@v4`, explicitly pass `--registry https://registry.npmjs.org` on `npm view` / `npm publish`, and assert neither `NPM_TOKEN` nor `NODE_AUTH_TOKEN` is set in `publish-npm`.
- **[GitHub-hosted `ubuntu-latest` Node 22 shipping `npm 10.x` (< `11.5.1` required for OIDC Trusted Publishing)]** → Explicitly inspect `npm --version` in `publish-npm` and upgrade via `npm install -g "npm@^11.5.1"` (or `npm@latest`) when `< 11.5.1`, asserting `npm >= 11.5.1` before publishing.
- **[Windows checkout or local `npm pack` introducing CRLF into `bin/token-trace.js` or `0666` Windows tar modes]** → Enforce `eol=lf` in `.gitattributes`, verify zero `\r` bytes inside `package/bin/token-trace.js` in `scripts/verify-npm-packages.mjs` on every OS, and run CI `pack-npm` on `ubuntu-latest` with `--require-posix-modes` enforcing `0755` tar headers.
- **[Registry CDN replication delay between platform packages and `@token-trace/app`]** → Publish all 6 platform packages first, poll `npm view <pkg>@<version> version` with bounded retry backoff until all 6 resolve, and publish `@token-trace/app` strictly last.
- **[Accidental host desktop pollution during local Node testing]** → Require `TOKEN_TRACE_TEST_*` overrides in `bin/token-trace.js` and `scripts/postinstall.js` and drive all `node --test` suites exclusively with mock binaries in `os.tmpdir()` sandboxes.

## Migration Plan

1. Add `.gitattributes` LF rules, `npm/.gitignore`, and the 7 `npm/*` package source directories at version `0.2.0` alongside `bin/token-trace.js` and `scripts/postinstall.js`.
2. Add `scripts/build-macos-app.sh` (refactoring `scripts/package-macos-dmg.sh` to reuse it), `scripts/stage-npm-packages.mjs`, `scripts/verify-npm-packages.mjs`, and the hermetic `node --test` verification suite.
3. Update `.github/workflows/release.yml` with Windows ARM64 `clang.exe` `PATH` setup, `npm-payload-*` artifact uploads, hard `v*` version parity failure, `pack-npm`, and `publish-npm`.
4. Bump `Cargo.toml` `[workspace.package].version` to `"0.2.0"`, update `Cargo.lock`, update `README.md`, and run full offline verification (`node --test`, temp-dir 7-package staging + `npm pack` + `verify-npm-packages.mjs`, and `cargo test --workspace --locked`).
5. **Rollback**: Prior to pushing any `v0.2.0` tag, all changes are purely additive/declarative in Git; if an issue arises during a post-archive `workflow_dispatch` dry-run on GitHub Actions, maintainers can adjust `.github/workflows/release.yml` or `scripts/*.mjs` before pushing the `v0.2.0` release tag without affecting existing `0.0.0` npm placeholders or `v0.1.x` GitHub Releases.
