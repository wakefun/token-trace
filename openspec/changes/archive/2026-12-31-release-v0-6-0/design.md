# Design

## Context

`.github/workflows/release.yml` 在 `v*` 标签触发构建前会强制执行 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag "${GITHUB_REF_NAME}"`，并在全部 6 个目标平台以 `--release --locked` 编译 `token-trace`（其中 macOS 双架构构建显式指定 `MACOSX_DEPLOYMENT_TARGET="11.0"` 编译静态链接 `mimalloc` / `libmimalloc-sys` 的原生二进制），要求 Git 标签（`v0.6.0`）、`Cargo.toml`、`Cargo.lock` 与全部 7 个 `npm/*/package.json` 清单保持严格一致。发版背景与动机详见 `proposal.md`。

## Goals / Non-Goals

**Goals:**
- 完成 `0.6.0` 全链路版本号同步与 `Cargo.lock` 中 4 个工作区成员 crate 版本刷新（不升级任何第三方依赖）。
- 在本地通过含 `MACOSX_DEPLOYMENT_TARGET=11.0` 的 `--release --locked` 构建及全套 Rust / Node / 7 包离线模拟打包校验；待 OpenSpec 变更归档后，再提交发布快照并推送 `v0.6.0` 标签触发 CI 双通道零密钥发布。

**Non-Goals:**
- 不修改任何遥测解析、分析引擎、桌面 UI 业务逻辑或 `.github/workflows/release.yml` 工作流定义。
- 不在本地手动执行 `npm publish`（统一由 GitHub Actions OIDC Trusted Publishing 发布带 `--provenance` 的官方包）。

## Decisions

1. **锁文件最小化刷新（零外部依赖漂移）**：将 `Cargo.toml` `[workspace.package].version` 更新为 `"0.6.0"` 后，仅通过 `cargo check --workspace` 刷新 `Cargo.lock` 中 `token-trace-core`、`token-trace-providers`、`token-trace-engine`、`token-trace` 4 个工作区 crate 的版本号（`0.5.0 -> 0.6.0`），保持全部第三方外部依赖锁版本零漂移，排除全量 `cargo update` 带来的未验证依赖变动风险。
2. **对齐 CI macOS 部署目标的本地锁定构建验证**：因 Unix 目标已接入 `mimalloc` 全局分配器，本地 Release 构建校验显式携带 `MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --bin token-trace` 并校验 `./target/release/token-trace --version` 输出 `token-trace 0.6.0`，保证 C/Rust 编译参数与 CI 发布矩阵一致。
3. **先归档后打标（Archive-before-Tag）**：`tasks.md` 中的实施任务仅覆盖版本/文档/测试同步与全套离线构建校验，严禁在归档前执行 `git commit`、`git tag` 或 `git push`；必须在 `release-v0-6-0` 通过审计并完成 `openspec archive` 与 `openspec validate --specs --strict --no-interactive` 后，再统一创建包含归档目录的干净发布提交、打 `v0.6.0` 标签并推送远端。

## Risks / Trade-offs

- **[Risk] 标签与任一 `npm/*/package.json` 或 `optionalDependencies` 不一致导致 CI 阻断** → **Mitigation**：归档与推送前在本地强制执行 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.6.0` 与 `node --test` 离线 7 包模拟打包校验。
- **[Risk] `Cargo.lock` 混入外部依赖漂移或漏刷工作区版本导致 `--locked` 构建失败** → **Mitigation**：全程使用 `--locked` 执行 `cargo test` 与 `cargo build --release`，并核对 `Cargo.lock` 变更仅限 4 个工作区 crate。
