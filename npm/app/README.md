# @token-trace/app

Local-first, zero-intrusion AI Harness request tracer and token analytics desktop tool built with Rust and `cpui`.

## Quick Start

### Install Native Desktop App (Recommended)

```bash
npx @token-trace/app@latest --install
```

Creates native OS desktop integration (Start Menu & Desktop shortcuts on Windows, `Token Trace.app` in `/Applications` or `~/Applications` on macOS, XDG `.desktop` entry on Linux).

### Try Without Installing

```bash
npx @token-trace/app
```

Runs Token Trace directly from the ephemeral `npx` cache with zero desktop shortcuts or system modifications.

### Global CLI + Desktop Installation

```bash
npm install -g @token-trace/app
token-trace
```

To skip automatic desktop shortcut creation during global install:

```bash
TOKEN_TRACE_NO_DESKTOP=1 npm install -g @token-trace/app
```

### Uninstall Native Desktop App

```bash
npx @token-trace/app --uninstall
# or if installed globally:
token-trace --uninstall
```

## Supported Platforms

- Windows (`x64`, `arm64`)
- macOS (`arm64`, `x64`)
- Linux (`x64`, `arm64`)

## Links

- Repository: https://github.com/wakefun/token-trace
- Releases: https://github.com/wakefun/token-trace/releases
- License: Apache-2.0
