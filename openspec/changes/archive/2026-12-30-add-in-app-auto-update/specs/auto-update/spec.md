# auto-update Specification

## Purpose

Defines pure-Rust npm Registry update checking with automatic mirror fallback, warm-startup-deferred background scheduling, explicit user-confirmed `.tgz` downloading with mandatory pre-extraction `SHA-512` `dist.integrity` verification and tar-slip-safe payload staging, per-OS atomic hot-swap with `_npx`/read-only fallback to native desktop installation, and hermetic offline test isolation.

## ADDED Requirements

### Requirement: Platform npm Registry update check with mirror fallback and zero telemetry
The application SHALL query the npm Registry `/latest` metadata endpoint for the compiled target platform's `@token-trace/<os>-<arch>` package using `https://registry.npmjs.org` as primary and `https://registry.npmmirror.com` as automatic fallback on network, TLS, timeout, or non-200 HTTP failures, compare versions using Semantic Versioning, and transmit zero user telemetry.

#### Scenario: Primary registry returns newer stable version
- **WHEN** the running version is `0.1.1` and `https://registry.npmjs.org/<package>/latest` returns HTTP `200` with `version` `"0.2.0"`, a valid `dist.tarball` URL, and `dist.integrity` `"sha512-<base64>"`
- **THEN** the update check reports version `0.2.0` as available along with its tarball URL and `SHA-512` integrity metadata without querying the fallback mirror or transmitting any user analytics data

#### Scenario: Primary registry failure falls back automatically to mirror registry
- **WHEN** the primary `registry.npmjs.org` request fails due to connection refusal, DNS/TLS error, timeout, or a non-200 HTTP status and `https://registry.npmmirror.com/<package>/latest` returns valid JSON for a newer version
- **THEN** the updater seamlessly resolves the update metadata from the fallback mirror

#### Scenario: Remote version equal to or older than running version reports up to date
- **WHEN** the resolved registry `version` is equal to or lower than the running application's compiled SemVer version
- **THEN** the update check reports that the application is already up to date and surfaces no update notification badge

#### Scenario: Both primary and mirror endpoints fail without disrupting the application
- **WHEN** both `registry.npmjs.org` and `registry.npmmirror.com` fail or return malformed metadata
- **THEN** the update check records a non-fatal error state without panicking, blocking UI rendering, or altering local telemetry files

### Requirement: Deferred post-snapshot automatic update scheduling and persisted cooldown
Automatic update checks SHALL run asynchronously only after the initial analytics snapshot has been loaded and rendered in live desktop mode, MUST respect the persisted automatic-check preference (enabled by default) and a 6-hour (`21,600,000 ms`) cooldown timestamp, and MUST NOT run automatically during headless UI tests.

#### Scenario: Warm startup completes initial snapshot before spawning automatic update check
- **WHEN** the desktop application launches with automatic update checks enabled and an expired or absent last-check timestamp
- **THEN** no update network request is started before the initial analytics snapshot arrives, preserving the `< 300ms` warm-startup path, and the background check runs asynchronously afterward while persisting the new `last_update_check_ms` timestamp

#### Scenario: Recent check within six-hour cooldown skips automatic network request
- **WHEN** the desktop application finishes loading its initial snapshot and `last_update_check_ms` is less than `21,600,000 ms` behind the current clock
- **THEN** the automatic startup update check is skipped without making any HTTP request

#### Scenario: Disabled automatic check preference suppresses background startup polling
- **WHEN** `auto_check_updates` is set to `false` in persisted settings
- **THEN** the application performs zero automatic background update checks after startup

#### Scenario: Manual check bypasses cooldown and disabled automatic-check toggle
- **WHEN** the user explicitly triggers a manual update check from Settings regardless of `auto_check_updates` or `last_update_check_ms`
- **THEN** the application immediately executes an asynchronous update check, updates `last_update_check_ms`, and displays the resulting status

### Requirement: Explicit user-confirmed bounded download with tarball mirror fallback
The application MUST NOT download update `.tgz` archives silently in the background; downloading SHALL begin only after explicit user confirmation, enforce a `64 MiB` response size cap while streaming byte progress, and fall back to the mirror registry's tarball URL if downloading from the primary tarball URL fails.

#### Scenario: Update detection never downloads tarball before user confirmation
- **WHEN** an automatic or manual check detects a newer remote version
- **THEN** the updater stores only the lightweight release metadata and initiates zero `.tgz` download requests until the user clicks to confirm downloading the update

#### Scenario: Confirmed download streams bounded progress and falls back to mirror tarball on primary failure
- **WHEN** the user confirms downloading an update and the primary `dist.tarball` transfer fails mid-connection or returns a non-200 HTTP status
- **THEN** the updater fetches the mirror metadata's `dist.tarball` for the same target version, streams download progress `(downloaded_bytes, total_bytes)` to the UI, and enforces the exact `SHA-512` integrity check on the mirror tarball bytes

#### Scenario: Oversized tarball response above safety cap aborts cleanly
- **WHEN** a remote tarball Content-Length or streamed body exceeds `64 MiB`
- **THEN** the updater aborts the download immediately without exhausting memory or writing extracted files and reports a clear error

### Requirement: Mandatory pre-extraction SHA-512 integrity verification
Before decompressing gzip data or writing any extracted payload entry to disk, the updater MUST compute the `SHA-512` digest of the complete downloaded `.tgz` bytes in memory and verify an exact match against the metadata `dist.integrity` (`sha512-<base64>`) value, aborting immediately on any missing, unsupported, or mismatched digest.

#### Scenario: Matching SHA-512 integrity permits archive extraction
- **WHEN** the complete `.tgz` byte buffer's computed `SHA-512` digest matches the decoded `sha512-<base64>` value in `dist.integrity`
- **THEN** integrity verification succeeds and the updater proceeds to decompress and stage the archive payload

#### Scenario: Tampered tarball failing SHA-512 check aborts before extraction
- **WHEN** one or more bytes in the downloaded `.tgz` do not match `dist.integrity`
- **THEN** the updater rejects the payload in memory before gzip decompression or tar extraction, removes any temporary staging directory, leaves the existing installation untouched, and surfaces an integrity verification failure message

#### Scenario: Missing or non-sha512 integrity metadata is rejected before extraction
- **WHEN** registry metadata omits `dist.integrity`, uses an unsupported hash prefix (such as `sha1-`), or contains invalid Base64
- **THEN** the updater refuses to download or extract the archive and reports an integrity metadata error

### Requirement: Hardened tar extraction and platform payload validation
Archive extraction SHALL unpack exclusively inside an isolated temporary staging directory, MUST reject entries containing parent-directory traversal (`..`), absolute or prefix paths, hardlinks, device nodes, or symlinks escaping the staging root, and SHALL validate the expected per-OS executable or macOS `.app` bundle payload (omitting `._*` sidecars).

#### Scenario: Path traversal or escaping symlink entry aborts and cleans up staging directory
- **WHEN** a verified `.tgz` contains a tar entry with `..` components, a leading `/` or Windows drive prefix, a hardlink, or a symlink resolving outside the staging root
- **THEN** extraction aborts immediately, deletes the temporary staging directory completely, and writes zero files outside the staging directory

#### Scenario: Valid platform archive extracts verified executable or app bundle
- **WHEN** a verified `.tgz` contains `package/bin/token-trace.exe` on Windows, `package/Token Trace.app/**` on macOS, or `package/bin/token-trace` on Linux
- **THEN** the updater extracts the platform payload into the isolated staging directory, omits any `._*` AppleDouble sidecars on macOS while preserving bundle permissions and internal relative symlinks, and sets mode `0755` on Unix executables

### Requirement: Cross-platform atomic hot-swap, ephemeral fallback, and restart
After verification and staging, the updater SHALL replace writable Windows executables via `.old` rotation, replace writable macOS `.app` bundles via sibling staging with extended-attribute cleanup and ad-hoc code signing before relaunching via `open -n`, replace writable Linux binaries via mode `0755` atomic sibling rename, and fall back to full native desktop installation when running from `_npx` or an unwritable directory.

#### Scenario: Writable Windows installation rotates running executable to .old and relaunches
- **WHEN** an update is applied from a writable Windows directory (not inside `_npx`)
- **THEN** the updater removes any stale `<current_exe>.old`, renames the running `<current_exe>` to `<current_exe>.old`, moves the verified new `token-trace.exe` to `<current_exe>` (rolling back `<current_exe>.old` if the move fails), spawns the updated `<current_exe>`, and terminates the current process

#### Scenario: Writable macOS app bundle refreshes ad-hoc signature, swaps bundle, and relaunches
- **WHEN** an update is applied from a writable macOS `Token Trace.app` bundle location (not inside `_npx`)
- **THEN** the updater stages `Token Trace.app` in a sibling temporary directory, executes `/usr/bin/xattr -cr` and `/usr/bin/codesign --force --deep --sign -`, replaces the target `Token Trace.app` with backup rollback on failure, launches the new instance via `/usr/bin/open -n <bundle_path>`, and terminates the current process

#### Scenario: Writable Linux installation atomically renames mode 0755 executable and relaunches
- **WHEN** an update is applied from a writable Linux directory (not inside `_npx`)
- **THEN** the updater stages the verified executable with mode `0755` in a sibling temporary file in `<current_exe>`'s parent directory, atomically `rename()`s it over `<current_exe>`, spawns the updated executable, and terminates the current process

#### Scenario: Ephemeral _npx cache or unwritable location falls back to native desktop installation
- **WHEN** the running executable resides inside an `_npx` cache directory or an unwritable parent directory
- **THEN** applying the update installs the verified payload into the canonical per-OS user/system desktop application location (creating Windows Start Menu and Desktop `.lnk` shortcuts, installing `Token Trace.app` to `/Applications` or `~/Applications` on macOS, or writing the XDG binary and `.desktop` entry on Linux), launches the newly installed desktop copy, and terminates the current process

### Requirement: Pure-Rust TLS cross-compilation compatibility and hermetic test isolation
The update subsystem MUST compile across all six supported Windows, macOS, and Linux (`x64` and `arm64`) release targets without system OpenSSL or CMake/NASM native crypto build dependencies, and all automated update tests MUST run strictly against loopback mock servers, temporary directories, and injected relaunch hooks without touching host desktop paths.

#### Scenario: Cross-platform dependency graph avoids OpenSSL and CMake/NASM crypto build dependencies
- **WHEN** the workspace dependency tree is resolved for `x86_64` and `aarch64` across Windows, macOS, and Linux under `rust-version = "1.89"`
- **THEN** neither `openssl-sys` nor `aws-lc-sys` is present in the dependency graph and locked builds succeed without external OpenSSL headers, CMake, or NASM

#### Scenario: Automated update tests execute hermetically with loopback HTTP and isolated paths
- **WHEN** automated unit and integration tests exercise update checks, mirror fallback, `SHA-512` verification, tar extraction, hot-swap replacement, `_npx` fallback installation, and restart triggers
- **THEN** all HTTP traffic binds exclusively to `127.0.0.1:0` loopback mock listeners, all filesystem mutations occur strictly inside temporary directories and overridden install roots, and process relaunch uses an injected test callback that spawns zero real GUI windows
