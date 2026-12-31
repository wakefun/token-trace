# Proposal

## Why

Even after Change 1 (`optimize-telemetry-memory-and-hotpaths`) compressed in-memory telemetry structures via `Arc<str>`/`StringPool` and zero-copy `Arc<RawRequestRecord>` sharing (`size_of::<RequestRecord>() == 256 B`), long-running desktop GUI sessions still exercise a cross-thread producer-consumer heap pattern—where `rayon` parallel scan workers and the background `EngineHandle` file-watcher thread allocate records and view slices that are subsequently freed on the foreground `cpui` UI thread during live WAL refreshes—causing OS default allocators to accumulate severe page fragmentation and unreturned free pages. On Apple Silicon's `16 KB` physical pages, macOS `libmalloc` exhibited `58%` (`64.0 MB`) internal fragmentation in `MallocHelperZone` plus `96 MB` of retained `MADV_FREE_REUSABLE` pages on the baseline `v0.5.0` GUI process (`PID 6146`: `237 MB` Dirty + `96 MB` Reclaimable + `26 MB` Clean = `359 MB`), while Linux `glibc` `ptmalloc2` retains per-thread arenas across background scan bursts; adopting `mimalloc` (`default-features = false`) strictly on Unix targets (`#[cfg(unix)]`) eliminates cross-thread page fragmentation and actively returns idle segments to the OS while 100% isolating Windows (`x86_64-pc-windows-msvc` and cross-compiled `aarch64-pc-windows-msvc`) from C11 atomics/TLS compilation risk.

## What Changes

- **Platform-gated `mimalloc` workspace dependency (`Cargo.toml`, `Cargo.lock`, `crates/token-trace/Cargo.toml`)**:
  - Declare `mimalloc = { version = "0.1", default-features = false }` in root `[workspace.dependencies]` (disabling non-essential features and locking the latest stable `0.1.x` patch release in `Cargo.lock` for deterministic `--release --locked` builds).
  - Gate `mimalloc.workspace = true` under `[target.'cfg(unix)'.dependencies]` in `crates/token-trace/Cargo.toml` so `mimalloc` and `libmimalloc-sys` compile exclusively on Unix targets (`x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) using the C toolchains already provisioned in `.github/workflows/release.yml` (Apple Clang with `MACOSX_DEPLOYMENT_TARGET=11.0`, Linux `gcc`, and `gcc-aarch64-linux-gnu`), while Windows targets (`x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`) skip `libmimalloc-sys` entirely and continue using the native Windows 10/11 Segment Heap.
- **Unix global allocator configuration and cross-thread allocator verification (`crates/token-trace/src/main.rs`)**:
  - Register `mimalloc::MiMalloc` as the process-wide Rust `#[global_allocator]` under `#[cfg(unix)]` at the top of `crates/token-trace/src/main.rs`:
    ```rust
    #[cfg(unix)]
    #[global_allocator]
    static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
    ```
  - Add binary unit tests in `crates/token-trace/src/main.rs` verifying that the Unix `GLOBAL` allocator satisfies direct `GlobalAlloc` aligned allocation/deallocation invariants and handles multi-threaded producer-consumer cross-thread allocation and drop workloads cleanly across small, medium, and large size classes.
- **Release build compatibility, linkage verification, and non-destructive live GUI `footprint` benchmarking**:
  - Verify `MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --bin token-trace` compiles cleanly with zero warnings, confirm `mimalloc` linkage on Unix targets and complete absence from Windows target dependency trees, verify all Rust and Node packaging test suites pass with version `0.5.0` intact, and measure live Release GUI `footprint` / `vmmap -summary` memory residency on the local ~1,112-source / ~14.5k-request corpus in a child `./target/release/token-trace` process (without modifying `/Applications/Token Trace.app`) against the `PID 6146` baseline.
  - Explicitly exclude Cargo/npm version bumps from `0.5.0` to `0.6.0` (deferred to Change 3 `release-v0-6-0`), `.github/workflows/release.yml` edits, and `/Applications/Token Trace.app` installation overwrites.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `desktop-integration`: Add `Compact cross-thread global allocator on Unix desktop targets` specifying that Unix builds (`macOS` and `Linux`) of the `token-trace` binary configure `mimalloc` as the Rust global allocator—sustaining compact page utilization and active free-segment reclamation across multi-threaded producer-consumer scan/UI workloads while supporting `--release --locked` compilation and `MACOSX_DEPLOYMENT_TARGET=11.0`—whereas Windows builds (`x86_64` and `aarch64`) retain the OS default allocator with zero `libmimalloc-sys` C dependency.

## Impact

- **`Cargo.toml` & `Cargo.lock`**: Adds `mimalloc = { version = "0.1", default-features = false }` to `[workspace.dependencies]` and locks `mimalloc` / `libmimalloc-sys` (plus `cc` build dependency if not already locked) in `Cargo.lock`; `[workspace.package].version` remains `"0.5.0"`.
- **`crates/token-trace/Cargo.toml`**: Adds `[target.'cfg(unix)'.dependencies] mimalloc.workspace = true`, leaving `token-trace-core`, `token-trace-providers`, `token-trace-engine`, and `[target.'cfg(windows)'.dependencies]` allocator-agnostic.
- **`crates/token-trace/src/main.rs`**: Registers `#[cfg(unix)] #[global_allocator] static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;` and adds Unix cross-thread allocator unit tests.
- **CI & Release Packaging (`.github/workflows/release.yml`, `npm/*/package.json`, `scripts/*`)**: Zero file changes required; 100% compatible with existing 6-target `--release --locked` build matrix, `MACOSX_DEPLOYMENT_TARGET=11.0`, `strip = "symbols"`, and version `0.5.0` manifest checks.
