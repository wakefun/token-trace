# Design

## Context

`.github/workflows/release.yml` 在 `v*` 标签触发构建前会强制执行 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag "${GITHUB_REF_NAME}"` 并以 `--release --locked` 编译 `token-trace`，要求 Git 标签（`v0.5.0`）、`Cargo.toml`、`Cargo.lock` 与全部 7 个 `npm/*/package.json` 清单保持严格一致。

## Goals / Non-Goals

**Goals:**
- 完成 `0.5.0` 全链路版本号同步与 `Cargo.lock` 工作区成员版本更新（不升级任何第三方依赖）。
- 在归档 OpenSpec 变更后离线通过全套 Rust / Node / 打包校验，随后提交并推送 `v0.5.0` 标签触发 CI 双通道零密钥发布。

**Non-Goals:**
- 不在本地手动执行 `npm publish`（统一由 GitHub Actions OIDC Trusted Publishing 发布带 `--provenance` 的官方包）。

## Decisions

1. **锁文件最小化刷新**：仅通过 `cargo check --workspace` 刷新 `Cargo.lock` 中 4 个工作区 crate 的版本号（`0.3.1 -> 0.5.0`），保持全部外部依赖版本零漂移。
2. **先归档后打标**：在创建发布提交与 `v0.5.0` 标签前完成 `release-v0-5-0` 归档与 `openspec validate --specs --strict --no-interactive`，保证 `v0.5.0` 标签指向完整归档与同步后的干净快照。

## Risks / Trade-offs

- **[Risk] 标签与任一 `npm/*/package.json` 或 `optionalDependencies` 不一致导致 CI 阻断** → **Mitigation**：推送前在本地强制执行 `node scripts/verify-npm-packages.mjs --manifests-only --expected-tag v0.5.0` 与 `node --test` 离线 7 包模拟打包校验。
