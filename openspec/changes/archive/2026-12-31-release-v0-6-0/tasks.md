# Tasks

## 1. 工作区与 1+6 npm 清单版本同步至 `0.6.0`

- [x] 1.1 将 `Cargo.toml` `[workspace.package].version` 从 `"0.5.0"` 升级至 `"0.6.0"`，仅刷新 `Cargo.lock` 中 4 个工作区 crate（`token-trace-core`、`token-trace-providers`、`token-trace-engine`、`token-trace`）的版本号（不升级任何外部依赖）；将全部 7 个 `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` 的 `"version"` 及 `npm/app/package.json` 中 6 项精确 `"optionalDependencies"` 同步至 `"0.6.0"`；同步更新 `README.md`（简明补充内存驻留优化、流式增量刷新与 Unix `mimalloc` 低碎片运行亮点，并将发版标签示例更新至 `v0.6.0` / `v0.6.0-rc.1`）以及 `scripts/__tests__/packaging.test.mjs` 中对当前活跃版本号的断言（`'0.6.0'` / `'v0.6.0'`），并通过 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.6.0` 与 `node --test` 校验清单一致性与离线 7 包模拟打包。

## 2. 全量离线构建、打包与测试校验

- [x] 2.1 执行全套离线构建与回归校验：`node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.6.0`、`node --test`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`、`MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --bin token-trace` 及 `./target/release/token-trace --version`（确认输出 `token-trace 0.6.0`），并通过 `git status -s` 与 `git tag -l v0.6.0` 确认在 OpenSpec 归档前未执行 `git commit`、`git tag`、`git push` 或本地 `npm publish`。

## Workflow follow-up

- 在全部实施与离线校验任务完成并通过 Gate 2 预归档审计后，将 `release-v0-6-0` 归档（`openspec archive`）并同步至 `openspec/specs/npm-distribution/spec.md`，执行 `openspec validate --specs --strict --no-interactive` 确认主规格零错误。
- 严格遵循“先归档后打标”顺序：在 OpenSpec 归档完成后，统一创建包含归档目录与主规格更新的干净发布 commit，打 `v0.6.0` 标签并推送远端（`git push` 及 `git push origin v0.6.0`），触发 `.github/workflows/release.yml` 执行 6 平台 `--release --locked` 构建、GitHub Release 归档发布与 7 个 `@token-trace/*` npm OIDC Trusted Publishing。
