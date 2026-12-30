# Proposal

## Why

在完成三阶段 **星轨精密遥测工作台（Orbital Telemetry Workbench）** 升级（`1540×920` 默认窗口几何与持久化、`cpui 0.4.3` 原生自定义组件库、可折叠侧栏与 `⌘K` 全局命令面板、全交互 `数据概览` 驾驶舱、`请求追踪` 密度/列宽持久化与右键取证菜单，以及 `TimingWaterfall` 时延瀑布流详情检查器）后，需要将工作区与 `1+6` `@token-trace/*` npm 包同步升级并正式发布为 `v0.5.0`。

## What Changes

- 将 `Cargo.toml`（`[workspace.package].version`）与 `Cargo.lock` 中 4 个工作区 crate 版本号从 `0.3.1` 升级至 `0.5.0`。
- 将全部 7 个 `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` 的 `"version"` 及 `npm/app/package.json` 中的 6 项精确 `"optionalDependencies"` 同步至 `"0.5.0"`。
- 更新 `README.md` 核心特性摘要与 `v0.5.0` 标签发布示例，同步更新 `scripts/__tests__/packaging.test.mjs` 中的活动版本断言至 `'0.5.0'` / `'v0.5.0'`。

## Capabilities

### New Capabilities
<!-- 本次发版仅涉及既有 `npm-distribution` 清单版本与发布文档同步，无需新增顶层 capability。 -->

### Modified Capabilities
- `npm-distribution`: 将工作区、`Cargo.lock`、全部 7 个 `npm/*/package.json` 清单及 `README.md` 的活动发布版本号同步至 `0.5.0` / `v0.5.0`。

## Impact

- **受影响文件**：`Cargo.toml`、`Cargo.lock`、`npm/*/package.json`（共 7 个）、`README.md`、`scripts/__tests__/packaging.test.mjs`、`openspec/specs/npm-distribution/spec.md`。
- **发布流水线**：推送 `main` 与 `v0.5.0` 标签后，触发 `.github/workflows/release.yml` 执行 6 平台 `--release --locked` 构建、GitHub Release 归档发布及 7 个 `@token-trace/*` npm OIDC Trusted Publishing。
