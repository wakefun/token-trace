# desktop-integration Spec Delta

## ADDED Requirements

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
