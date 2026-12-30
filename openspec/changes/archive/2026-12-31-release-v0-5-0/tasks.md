# Tasks

## 1. 工作区与 1+6 npm 清单版本同步至 `0.5.0`

- [x] 1.1 将 `Cargo.toml` `[workspace.package].version` 升级至 `"0.5.0"` 并刷新 `Cargo.lock` 工作区包版本；同步更新全部 7 个 `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` 的 `"version"` 及 `npm/app/package.json` 的 6 项 `"optionalDependencies"` 为 `"0.5.0"`；同步更新 `README.md` 与 `scripts/__tests__/packaging.test.mjs`。

## 2. 全量离线构建、打包与测试校验

- [x] 2.1 执行 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.5.0`、`node --test`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`、`cargo build --release --locked --bin token-trace` 及 `./target/release/token-trace --version`（确认输出 `token-trace 0.5.0`）。
