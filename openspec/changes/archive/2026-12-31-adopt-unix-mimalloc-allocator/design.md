# Design

## Context

See `proposal.md` for user-facing motivation and `specs/desktop-integration/spec.md` for behavioral requirements. Four technical constraints in the current post-Change-1 workspace (`v0.5.0`, Rust `edition = "2024"`, `rust-version = "1.89"`, `cpui = "0.4.3"`) shape this implementation:

1. **Post-Change-1 producer-consumer heap lifecycle**:
   - Change 1 (`optimize-telemetry-memory-and-hotpaths`) reduced `size_of::<RequestRecord>()` to `256 B`, interned low-cardinality strings in `ScanCoordinator`'s `StringPool`, and shared `Arc<RawRequestRecord>` and `Arc<OverviewAggregates>` zero-copy between background indexing and foreground rendering (single-shot CLI `--verify-local --json` warm scan: `29 ms`, `28.1 MiB` peak physical footprint).
   - However, a long-running desktop GUI process (`1540×920` logical / `3080×1840` Retina window with ~`65.4 MB` fixed Metal `IOSurface` triple buffers) continuously executes a **cross-thread producer-consumer memory pattern**: `rayon` parallel scan workers and the background `EngineHandle` watcher thread allocate new records, `AnalyticsSnapshot` vectors, and `ViewSlice` aggregates, while the foreground `cpui` main thread drops superseded snapshots and filtered view slices on every live WAL refresh. Under Apple Silicon's `16 KB` physical pages, macOS `libmalloc` suffered `58%` (`64.0 MB`) internal page fragmentation in `MallocHelperZone` and retained `96 MB` of `MADV_FREE_REUSABLE` pages on the baseline `PID 6146` process (`237 MB` Dirty + `96 MB` Reclaimable + `26 MB` Clean = `359 MB`).
2. **Six-target CI build matrix and Windows ARM64 cross-compilation safety**:
   - `.github/workflows/release.yml` builds six targets with `cargo build --release --locked --bin token-trace`: `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, and `aarch64-unknown-linux-gnu`.
   - Crucially, `aarch64-pc-windows-msvc` cross-compiles on an `x86_64` `windows-latest` runner with `native: false` (no runtime CLI smoke check in CI), and Windows 10/11 already enables the native Segment Heap for Win32 executables. Compiling C11 atomics and custom Windows TLS callbacks from `libmimalloc-sys` on `aarch64-pc-windows-msvc` would add unverified cross-compilation risk for negligible allocator benefit.
3. **macOS deployment target and symbol-stripped release profile**:
   - macOS release binaries compile with `MACOSX_DEPLOYMENT_TARGET="11.0"` across both `x86_64-apple-darwin` and `aarch64-apple-darwin`.
   - Root `Cargo.toml` configures `[profile.release]` with `lto = "thin"`, `codegen-units = 1`, and `strip = "symbols"`. Because `strip = "symbols"` removes local static symbol-table entries from the final `target/release/token-trace` executable, verification of `mimalloc` linkage must rely on target dependency graphs, pre-strip `.rlib` object archives / `__TEXT,__cstring` constants / `MIMALLOC_SHOW_STATS` runtime diagnostics, binary unit tests, and live `vmmap` / `footprint` region inspection rather than naive `nm` queries on the stripped binary.
4. **Frozen `0.5.0` version and non-destructive local verification**:
   - Workspace `Cargo.toml` and all seven `npm/*/package.json` manifests MUST remain at version `0.5.0` (verified by `node scripts/verify-npm-packages.mjs` and `node --test`); upgrading to `0.6.0` belongs strictly to Change 3 (`release-v0-6-0`).
   - Live GUI memory measurements MUST run `./target/release/token-trace` directly as an isolated child process without overwriting `/Applications/Token Trace.app`.

## Goals / Non-Goals

**Goals:**
- Configure `mimalloc` (`version = "0.1"`, `default-features = false`) as the process-wide `#[global_allocator]` exclusively on `#[cfg(unix)]` builds of the `token-trace` binary crate, keeping `Cargo.lock` deterministically locked for `--release --locked` builds.
- Guarantee zero `mimalloc` / `libmimalloc-sys` dependency resolution or C compilation on `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`, and keep all workspace library crates (`token-trace-core`, `token-trace-providers`, `token-trace-engine`) 100% allocator-agnostic.
- Quantitatively verify Unix `mimalloc` activation, cross-thread allocation/deallocation safety, `MACOSX_DEPLOYMENT_TARGET=11.0` compatibility, and live Release GUI `footprint` / `vmmap` improvements against the `PID 6146` baseline (`237 MB` Dirty / `96 MB` Reclaimable / `359 MB` total).

**Non-Goals:**
- Modifying `Cargo.toml` or `npm/*/package.json` version strings (`0.5.0`), `.github/workflows/release.yml`, packaging scripts, or `/Applications/Token Trace.app`.
- Enabling `mimalloc`'s `override`, `secure`, or `extended` features to interpose C `malloc`/`free` symbols inside AppKit, Metal, CoreText, or bundled SQLite.

## Decisions

### Decision 1: Target-Scoped Dependency Isolation (`[target.'cfg(unix)'.dependencies]`) & Minimal Feature Set (`default-features = false`)

We declare `mimalloc = { version = "0.1", default-features = false }` in root `[workspace.dependencies]` and reference `mimalloc.workspace = true` exclusively under `[target.'cfg(unix)'.dependencies]` in `crates/token-trace/Cargo.toml`, paired with `#[cfg(unix)] #[global_allocator] static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;` at the top of `crates/token-trace/src/main.rs`.

| Release Target Triple | `cfg(unix)` | Rust `#[global_allocator]` | CI C Toolchain (`.github/workflows/release.yml`) | Platform Memory & Risk Rationale |
| :--- | :---: | :--- | :--- | :--- |
| `aarch64-apple-darwin` | Yes | `mimalloc::MiMalloc` | Apple Clang (`MACOSX_DEPLOYMENT_TARGET=11.0`) | Eliminates `16 KB`-page `libmalloc` `MallocHelperZone` (`58%` frag) and `96 MB` `MADV_FREE_REUSABLE` hoarding |
| `x86_64-apple-darwin` | Yes | `mimalloc::MiMalloc` | Apple Clang (`MACOSX_DEPLOYMENT_TARGET=11.0`) | Eliminates Intel macOS `libmalloc` zone fragmentation and retains unified macOS behavior |
| `x86_64-unknown-linux-gnu` | Yes | `mimalloc::MiMalloc` | Ubuntu `gcc` (`libc6-dev`) | Prevents `glibc` `ptmalloc2` per-thread `rayon` arena retention and fragmentation |
| `aarch64-unknown-linux-gnu` | Yes | `mimalloc::MiMalloc` | `aarch64-linux-gnu-gcc` (`CC_aarch64_unknown_linux_gnu`) | Cross-compiles pure POSIX C11 `mimalloc` cleanly using existing workflow `CC`/`AR` env vars |
| `x86_64-pc-windows-msvc` | No | `std::alloc::System` (Win32 Segment Heap) | None invoked for allocator (`libmimalloc-sys` skipped) | Uses native Windows 10/11 Segment Heap with zero C allocator dependency |
| `aarch64-pc-windows-msvc` | No | `std::alloc::System` (Win32 Segment Heap) | None invoked for allocator (`libmimalloc-sys` skipped) | 100% eliminates unverified ARM64 Windows C11 atomics / TLS cross-compilation risk |

Key configuration details:
- **`default-features = false`**: Disables `override` (C `malloc`/`free` symbol interposition), `secure` (guard pages and pointer encryption that increase virtual/physical page overhead), and `extended` APIs. `heap -s 6146` proved that `96.2%` (`78.3 MB` of `81.4 MB`) of live heap bytes were Rust `non-object` allocations while AppKit/ObjC/CoreText occupied only `~3.1 MB` (and `rusqlite` opens short-lived read-only connections whose `~2 MB` page cache closes immediately after `open_and_query`). Scoping `mimalloc` to Rust's `#[global_allocator]` captures virtually the entire dynamic heap without interfering with macOS Objective-C `malloc_zone_t` introspection or Metal driver allocations.
- **Binary-crate-only registration (`crates/token-trace/src/main.rs`)**: Rust permits only one `#[global_allocator]` per linked binary. Placing `GLOBAL` in `main.rs` routes every Rust allocation across `token-trace-core`, `token-trace-providers`, `token-trace-engine`, `token-trace`, `rayon`, `cpui`, `bincode`, and `serde_json` through `mimalloc`, while keeping the workspace library crates free of global allocator side effects.

*Alternatives considered*:
- *Enabling `mimalloc` unconditionally across all platforms (including Windows)*: Rejected because `aarch64-pc-windows-msvc` is cross-compiled without native CI execution (`native: false`), and `libmimalloc-sys` relies on MSVC/Clang C11 atomic headers and `.CRT$XL*` TLS callbacks that carry non-trivial cross-target risk where Windows Segment Heap already performs well.
- *Using `tikv-jemallocator` (`jemalloc`)*: Rejected because `jemalloc-sys` invokes `autoconf`/`make` shell builds that complicate macOS dual-architecture and Linux ARM64 cross-compilation and incur higher baseline metadata overhead on `16 KB` Apple Silicon pages than `mimalloc`.

### Decision 2: Sharded Cross-Thread Free-List Reclamation for Producer-Consumer Snapshots

```mermaid
flowchart LR
    Rayon["rayon Workers & EngineHandle Thread"] -->|"mi_malloc in 32 MiB VM_ALLOCATE Segments"| Shared["Arc RawRequestRecord + AnalyticsSnapshot + ViewSlice"]
    Shared -->|"Channel publish to foreground"| UI["cpui Main UI Thread (1540x920 Retina)"]
    UI -->|"Live WAL refresh drops superseded snapshot"| TFree["mimalloc Lock-Free thread_free List"]
    TFree -->|"Batch collect on owning page"| Purge["Empty 64 KiB / 16 KiB Pages Purged to OS Kernel"]
```

- Unlike macOS `libmalloc`—where freeing buffers on the main UI thread that were allocated on `rayon` worker threads contends on `MallocHelperZone` locks, scatters surviving objects across `16 KB` pages (`58%` fragmentation), and parks freed multi-megabyte buffers inside `MALLOC_LARGE_REUSABLE` (`49 MB`) and `MALLOC_MEDIUM` (`31 MB`)—`mimalloc` partitions each page by exact size class and gives every page a dedicated atomic `thread_free` linked list for cross-thread deallocations.
- When the `cpui` main thread drops a superseded `AnalyticsSnapshot` or `ViewSlice`, cross-thread frees push onto the originating page's lock-free `thread_free` list without global zone contention; once a page or segment empties, `mimalloc` purges physical pages back to the OS (`madvise`), keeping Reclaimable / Dirty slack bounded to a few megabytes across hours of active WAL updates.

### Decision 3: Multi-Layer Verification Under `strip = "symbols"` and Non-Destructive Live GUI Benchmarking

Because `[profile.release]` sets `strip = "symbols"`, `nm target/release/token-trace` intentionally lacks local static symbol names. We therefore verify allocator integration and real-world memory impact across four deterministic layers:

1. **Cross-Target Dependency Graph Verification (`cargo tree`)**:
   - Confirm `cargo tree -e normal -p token-trace --target aarch64-apple-darwin` (and `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) resolves `mimalloc v0.1.x` -> `libmimalloc-sys v0.1.x`.
   - Confirm `cargo tree -e normal -p token-trace --target x86_64-pc-windows-msvc` and `cargo tree -e normal -p token-trace --target aarch64-pc-windows-msvc` output zero `mimalloc` or `libmimalloc-sys` entries.
2. **In-Binary Unit Tests (`crates/token-trace/src/main.rs`)**:
   - Add a `#[cfg(test)] mod tests` block inside `crates/token-trace/src/main.rs` (which compiles as a binary test harness with `GLOBAL` active on Unix):
     - `#[cfg(unix)]` direct `std::alloc::GlobalAlloc` test against `&GLOBAL`: allocate, write/verify byte patterns, and deallocate layouts across small (`32 B`, align `8`), cache-line (`256 B`, align `64`), page (`16 KiB`, align `4096`), and large (`512 KiB`, align `64`) classes.
     - Cross-thread producer-consumer test: spawn multiple producer threads that allocate batches of `Arc<str>`, `Vec<u8>`, and `Box<[u64; 128]>` values and send them over `std::sync::mpsc::channel` to a consumer thread that validates contents and drops them across repeated waves, exercising `mimalloc`'s `thread_free` cross-thread reclamation path under `cargo test --workspace --locked`.
3. **Locked Release Compilation & Stripped-Binary Linkage Proof**:
   - Build with `MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --bin token-trace` (zero warnings).
   - Verify unstripped static library symbols (`_mi_malloc`, `_mi_free`) in `target/release/deps/liblibmimalloc_sys-*.rlib` AND confirm runtime activation in the stripped binary via `MIMALLOC_VERBOSE=1 ./target/release/token-trace --version` (inspecting stderr for `mimalloc:` initialization banner while confirming normal `./target/release/token-trace --verify-local --json` emits zero stderr and valid stdout JSON).
4. **Non-Destructive Live GUI `footprint` & `vmmap` Benchmark**:
   - Launch `./target/release/token-trace` directly as a background child process (never running `--install` and never touching `/Applications/Token Trace.app`).
   - Allow ~6–8 seconds for warm `index-v1.bin` hydration (~1,112 sources / ~14.5k requests) and `1540×920` Retina Metal swapchain (`IOSurface`) stabilization.
   - Capture `footprint <pid>`, `vmmap -summary <pid>`, and `ps -o rss= -p <pid>`:
     - Verify `VM_ALLOCATE` (`mimalloc` segments) replaces `libmalloc` `MallocHelperZone` / `MALLOC_SMALL` / `MALLOC_NANO` / `MALLOC_LARGE_REUSABLE` heap regions.
     - Record quantitative delta against the initial `PID 6146` baseline (`237 MB` Dirty, `96 MB` Reclaimable, `26 MB` Clean, `359 MB` total; `64.0 MB` / `58%` `MallocHelperZone` fragmentation).
   - Cleanly terminate the child GUI process (`kill -TERM <pid>` and verify exit) immediately after sampling.

## Risks / Trade-offs

- **[Risk] Incomplete target metadata in `Cargo.lock` causing `--locked` failure on Linux or Windows CI runners** → **Mitigation**: Cargo resolves platform-conditional `[target.'cfg(unix)'.dependencies]` into `Cargo.lock` unconditionally across all targets during lockfile generation; verify locally with `cargo build --release --locked --bin token-trace`, `cargo test --workspace --locked`, and `cargo tree --locked --target <triple>` across all 6 release target triples.
- **[Risk] Apple Clang deployment-target warnings or symbol availability issues under `MACOSX_DEPLOYMENT_TARGET=11.0`** → **Mitigation**: `libmimalloc-sys` uses standard macOS 10.12+ Mach/POSIX VM primitives (`mmap`, `madvise`, `os_unfair_lock` / `pthread`); explicitly run `MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --bin token-trace` and confirm zero warnings.
- **[Risk] Diagnostic `MIMALLOC_*` environment variables polluting CLI stdout/stderr if set globally** → **Mitigation**: `mimalloc` is completely silent by default; pass `MIMALLOC_VERBOSE=1` strictly as a one-shot prefix during linkage verification on `--version`, and verify default `./target/release/token-trace --verify-local --json` parses cleanly as JSON with empty stderr.
- **[Risk] Live GUI benchmark leaving an orphaned window process or mutating `/Applications/Token Trace.app`** → **Mitigation**: Invoke `./target/release/token-trace` directly without `--install`, guard execution with a shell `trap` that sends `SIGTERM` to the spawned PID, verify `/Applications/Token Trace.app` modification time is untouched, and confirm the test PID has exited.
