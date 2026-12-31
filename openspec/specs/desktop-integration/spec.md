# desktop-integration Specification

## Purpose

Defines native OS desktop application installation and uninstallation (`--install`, `--uninstall`), CLI flag dispatch (`--version`, `--help`, `--verify-local`, macOS LaunchServices filtering), pipe-safe Windows console attachment and startup `.exe.old` cleanup under `windows_subsystem = "windows"`, platform npm package identity, `_npx` and unwritable-directory detection, and sandboxed target-override test isolation.

## Requirements

### Requirement: Startup cleanup of residual old executables
At startup, before dispatching CLI commands or initializing the desktop UI, the application SHALL attempt to delete any sibling `<current_exe>.old` backup file left by a prior in-use replacement and MUST ignore missing-file, permission, or file-lock errors.

#### Scenario: Stale old executable is removed on next launch
- **WHEN** `<current_exe>.old` exists next to the running executable and is not locked by another process
- **THEN** the application deletes `<current_exe>.old` at startup and proceeds normally into CLI or GUI execution

#### Scenario: Missing or locked old executable never blocks startup
- **WHEN** `<current_exe>.old` does not exist or cannot be removed due to permissions or an active file lock
- **THEN** the application ignores the cleanup error without panicking or emitting spurious failure output and continues normal startup

### Requirement: CLI flag dispatch, version/help output, and macOS LaunchServices filtering
The binary SHALL support `--install [--quiet]`, `--uninstall [--quiet]`, `--version` (`-V`), `--help` (`-h`), and `--verify-local [--json] [--reset-cache]`, SHALL ignore macOS LaunchServices `-psn_*` arguments when determining GUI versus CLI mode, and MUST exit non-zero with a stderr usage hint on unknown CLI flags.

#### Scenario: Version flag prints SemVer-parseable identifier
- **WHEN** the binary is invoked with `--version` or `-V`
- **THEN** it prints `token-trace <version>` matching the compiled package version to stdout and exits with status code `0`

#### Scenario: Help flag prints supported CLI usage
- **WHEN** the binary is invoked with `--help` or `-h`
- **THEN** it prints concise usage documentation covering `--install`, `--uninstall`, `--quiet`, `--verify-local`, `--json`, `--reset-cache`, `--version`, and `--help` to stdout and exits with status code `0`

#### Scenario: Existing local verification flags remain intact
- **WHEN** the binary is invoked with `--verify-local` (with optional `--json` and `--reset-cache`)
- **THEN** it executes the local telemetry verification report and exits with `0` on success or non-zero with stderr output on failure

#### Scenario: macOS LaunchServices process serial number launches GUI mode
- **WHEN** macOS launches the bundled executable with only a `-psn_*` argument (or zero user arguments)
- **THEN** the binary ignores the `-psn_*` token and enters normal desktop GUI mode rather than failing on an unknown flag

#### Scenario: Unknown CLI argument fails fast with usage hint
- **WHEN** the binary is invoked with an unrecognized flag (such as `--unknown-flag`)
- **THEN** it writes an error message and usage hint to stderr, does not open the GUI window, and exits with a non-zero status code

### Requirement: Pipe-safe Windows CLI output without GUI console flash
Under Windows GUI subsystem builds, launching the application without CLI flags MUST NOT allocate or flash a console window, whereas CLI invocations SHALL attach to the parent console while preserving any pre-existing redirected stdout or stderr pipe and file handles.

#### Scenario: Double-clicked GUI launch produces zero console window flash
- **WHEN** the Windows release executable is launched with no CLI flags (directly or via a `.lnk` shortcut)
- **THEN** the process does not attach or allocate a console and opens only the native desktop window

#### Scenario: Interactive Windows terminal receives CLI output
- **WHEN** the Windows release executable is invoked with CLI flags (such as `--version`, `--help`, or `--install`) from an interactive `pwsh` or `cmd` terminal without stream redirection
- **THEN** stdout and stderr output is written directly to the parent console

#### Scenario: Redirected pipes and files capture full Windows CLI output
- **WHEN** the Windows release executable is invoked with CLI flags while stdout and/or stderr are redirected to a pipe or file (such as `Start-Process -RedirectStandardOutput`, shell `>`, or subprocess pipe capture)
- **THEN** the redirected streams receive the complete stdout and stderr bytes without losing output during parent-console attachment

### Requirement: Platform package identity and ephemeral or unwritable location detection
The system SHALL expose the target platform's canonical `@token-trace/<os>-<arch>` npm package identifier, resolve the canonical installed desktop executable or bundle path, and deterministically detect whether an executable path resides inside an ephemeral `_npx` cache directory or an unwritable parent directory.

#### Scenario: Supported six-target matrix maps to canonical npm platform package names
- **WHEN** the platform package identifier is resolved for Windows, macOS, or Linux across `x86_64` and `aarch64`
- **THEN** it returns `@token-trace/win32-x64`, `@token-trace/win32-arm64`, `@token-trace/darwin-x64`, `@token-trace/darwin-arm64`, `@token-trace/linux-x64`, or `@token-trace/linux-arm64` respectively

#### Scenario: Ephemeral npx cache path is flagged for desktop install fallback
- **WHEN** an executable path contains an `/_npx/` or `\_npx\` directory component
- **THEN** the location detector classifies the executable as running from an ephemeral `_npx` cache location

#### Scenario: Unwritable parent directory is flagged while normal install directory is writable
- **WHEN** an executable resides in a directory lacking user write permission versus a user-writable application directory
- **THEN** the location detector classifies the read-only location as requiring desktop install fallback and the user-writable location as in-place updatable

### Requirement: Native Windows user-level installation and dual shortcut creation
On Windows, `--install` SHALL copy the executable to `%LOCALAPPDATA%\Programs\Token Trace\token-trace.exe` without UAC elevation, tolerate locked running targets via `.exe.old` fallback and self-path no-op copy handling, and create both Start Menu and Desktop `Token Trace.lnk` shortcuts natively without spawning external shell or script interpreters.

#### Scenario: Fresh Windows install copies executable and creates Start Menu and Desktop shortcuts
- **WHEN** `token-trace --install` runs on Windows from a staging or `_npx` executable
- **THEN** `%LOCALAPPDATA%\Programs\Token Trace\token-trace.exe` is written, both Start Menu `Token Trace.lnk` and Desktop `Token Trace.lnk` (honoring OS Known Folder and OneDrive Desktop redirection) are created natively without spawning `powershell.exe`, `cmd.exe`, or `WScript.Shell`, an install summary is printed to stdout, and the process exits with code `0`

#### Scenario: Quiet install suppresses stdout summary
- **WHEN** `--install --quiet` runs and succeeds
- **THEN** installation and shortcut or menu creation complete normally with zero stdout summary output and exit code `0`

#### Scenario: Running target executable is upgraded via old-file rename fallback
- **WHEN** `token-trace --install` runs on Windows while the destination `token-trace.exe` is locked by a running process
- **THEN** the installer renames the locked destination to `token-trace.exe.old`, writes the new `token-trace.exe`, refreshes both `.lnk` shortcuts, and exits with code `0`

#### Scenario: Running install from the already-installed executable refreshes shortcuts safely
- **WHEN** `%LOCALAPPDATA%\Programs\Token Trace\token-trace.exe --install` is invoked directly from the canonical installed executable path
- **THEN** the installer treats the binary copy as a no-op without truncating or corrupting the running executable, refreshes both `.lnk` shortcuts, and exits with code `0`

### Requirement: Native macOS application bundle installation with fallback and ad-hoc re-signing
On macOS, `--install` SHALL locate the enclosing `Token Trace.app` bundle, install it to `/Applications/Token Trace.app` when `/Applications` is user-writable or automatically fall back to `~/Applications/Token Trace.app` otherwise, omit `._*` sidecars, clear extended attributes, and refresh the bundle's ad-hoc code signature.

#### Scenario: Writable /Applications installs bundle system-wide with refreshed ad-hoc signature
- **WHEN** `token-trace --install` runs from inside a `Token Trace.app` bundle and `/Applications` passes a write-permission probe
- **THEN** `Token Trace.app` is installed cleanly to `/Applications/Token Trace.app` preserving executable permissions and symlinks with zero `._*` AppleDouble files, scrubbed via `xattr -cr`, re-signed via `/usr/bin/codesign --force --deep --sign -`, and exits with code `0`

#### Scenario: Unwritable /Applications automatically falls back to user Applications directory
- **WHEN** `token-trace --install` runs from inside a `Token Trace.app` bundle and `/Applications` is not writable by the current user
- **THEN** the installer creates `~/Applications` if absent, installs and ad-hoc re-signs `~/Applications/Token Trace.app`, reports the fallback destination unless `--quiet` is set, and exits with code `0`

### Requirement: Native Linux XDG desktop installation and menu entry generation
On Linux, `--install` SHALL install the executable with mode `0755` and the application PNG icon into `$XDG_DATA_HOME/token-trace/` (falling back to `~/.local/share/token-trace/`) and write a valid freedesktop entry at `$XDG_DATA_HOME/applications/token-trace.desktop` (falling back to `~/.local/share/applications/token-trace.desktop`).

#### Scenario: Linux install populates XDG data directory and desktop entry
- **WHEN** `token-trace --install` runs on Linux
- **THEN** `token-trace` (`0755`) and `icon.png` are installed under `$XDG_DATA_HOME/token-trace/` (or `~/.local/share/token-trace/` when `XDG_DATA_HOME` is unset), and `applications/token-trace.desktop` is written with `Type=Application`, `Name=Token Trace`, valid `Exec` and `Icon` paths, `Categories=Development;Utility;`, and `StartupWMClass=token-trace`

### Requirement: Idempotent cross-platform native uninstallation
Across Windows, macOS, and Linux, `--uninstall [--quiet]` SHALL remove the installed desktop application files and shortcuts or menu entries created by `--install` and MUST succeed idempotently with exit code `0` even when the application is already partially or completely uninstalled.

#### Scenario: Uninstall removes installed artefacts cleanly on each OS
- **WHEN** `token-trace --uninstall` runs after a desktop installation
- **THEN** it removes Start Menu and Desktop `Token Trace.lnk` plus `%LOCALAPPDATA%\Programs\Token Trace\` on Windows (handling locked self-executables gracefully when run in place), removes `/Applications/Token Trace.app` and `~/Applications/Token Trace.app` on macOS, or removes `applications/token-trace.desktop` and `token-trace/` under `$XDG_DATA_HOME` / `~/.local/share` on Linux, and exits with code `0`

#### Scenario: Repeated uninstall on an already clean system succeeds idempotently
- **WHEN** `token-trace --uninstall` (with or without `--quiet`) runs when no installed desktop files or shortcuts exist
- **THEN** it completes without error and exits with status code `0`

### Requirement: Directory-overridable isolation for automated install and uninstall testing
All desktop installation, path detection, and uninstallation operations SHALL accept explicit target-directory overrides so automated test suites execute strictly within temporary directories and MUST NEVER create, modify, or delete files in real host user or system application paths.

#### Scenario: Automated test suite runs install and uninstall strictly inside temporary roots
- **WHEN** unit or integration tests execute desktop install, running-binary replacement, shortcut or desktop-entry generation, and uninstall flows using overridden target paths
- **THEN** all filesystem mutations stay strictly inside temporary test directories and zero files in the host's real Start Menu, Desktop, `%LOCALAPPDATA%\Programs\Token Trace`, `/Applications`, `~/Applications`, or `~/.local/share` are touched

### Requirement: Compact cross-thread global allocator on Unix desktop targets
On Unix desktop targets (macOS and Linux), the `token-trace` executable SHALL configure `mimalloc` (with default features disabled) as the global Rust allocator for compact cross-thread page management and active free-segment reclamation under locked release builds and `MACOSX_DEPLOYMENT_TARGET=11.0`, while Windows targets SHALL retain the OS default allocator without C allocator dependencies.

#### Scenario: Unix executable routes cross-thread Rust allocations through mimalloc
- **WHEN** `token-trace` is compiled for a Unix target (`macOS` or `Linux` across `x86_64` or `aarch64`) and background worker threads allocate heap values across small, medium, and large size classes that are transferred to and dropped on another thread
- **THEN** all Rust global heap allocations and cross-thread deallocations execute cleanly through the configured `mimalloc` global allocator with compact segment management and active reclamation of freed pages

#### Scenario: Unix release builds compile deterministically with locked manifest and macOS 11.0 deployment baseline
- **WHEN** `token-trace` is compiled in locked release mode (`--release --locked --bin token-trace`) on macOS (with `MACOSX_DEPLOYMENT_TARGET=11.0` for `x86_64-apple-darwin` or `aarch64-apple-darwin`) or Linux (`x86_64-unknown-linux-gnu` or `aarch64-unknown-linux-gnu`)
- **THEN** compilation succeeds deterministically from `Cargo.lock` without modifying lockfile entries or requiring non-system dynamic libraries, and CLI smoke verification (`--verify-local --json`) exits with status code `0` and valid JSON output

#### Scenario: Windows targets retain the OS default allocator without C allocator compilation
- **WHEN** `token-trace` is compiled or dependency-resolved for `x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`
- **THEN** `mimalloc` and its underlying C bindings are excluded from the Windows target dependency graph and the executable uses the operating system default allocator
