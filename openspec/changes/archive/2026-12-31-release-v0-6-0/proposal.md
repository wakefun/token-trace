# Proposal

## Why

在完成并归档两阶段内存占用与热路径性能升级——`optimize-telemetry-memory-and-hotpaths`（全链路紧凑字符串驻留与 `StringPool` 引用计数回收、`Arc<RawRequestRecord>` 零拷贝共享、SQLite `step_payload` 条件投影与流式解码、流式缓存水合与后台写盘节流、快照记忆化与 UI 每帧零克隆渲染）以及 `adopt-unix-mimalloc-allocator`（Unix 平台 `mimalloc` 全局分配器接入，消除跨线程生产者-消费者页碎片，实测桌面端 GUI `phys_footprint` 从 `237 MB` 降至 `150 MB`、扣除固定 `65 MB` Retina `IOSurface` 后的净内存占用下降超 `50%`）后，需要将工作区与 `1+6` `@token-trace/*` npm 分发包同步升级并正式发布为 `v0.6.0`。

## What Changes

- 将 `Cargo.toml`（`[workspace.package].version`）从 `"0.5.0"` 升级至 `"0.6.0"`，仅刷新 `Cargo.lock` 中 4 个工作区 crate（`token-trace-core`、`token-trace-providers`、`token-trace-engine`、`token-trace`）的版本号，不升级任何外部第三方依赖。
- 将全部 7 个 `npm/{app,win32-x64,win32-arm64,darwin-arm64,darwin-x64,linux-x64,linux-arm64}/package.json` 的 `"version"` 及 `npm/app/package.json` 中的 6 项精确 `"optionalDependencies"` 同步至 `"0.6.0"`。
- 更新 `README.md`（在核心特性摘要中简明补充紧凑内存驻留、流式增量刷新与 Unix `mimalloc` 低碎片运行亮点，并将发版标签示例更新至 `v0.6.0` / `v0.6.0-rc.1`），同时将 `scripts/__tests__/packaging.test.mjs` 中对当前活跃版本号的断言同步更新至 `'0.6.0'` / `'v0.6.0'`。

## Capabilities

### New Capabilities
<!-- 本次发版仅涉及既有 `npm-distribution` 清单版本与发布文档同步，无需新增顶层 capability。 -->

### Modified Capabilities
- `npm-distribution`: 将工作区、`Cargo.lock`、全部 7 个 `npm/*/package.json` 清单及 `README.md` 的活动发布版本号同步至 `0.6.0` / `v0.6.0`。

## Impact

- **受影响文件**：`Cargo.toml`、`Cargo.lock`、`npm/*/package.json`（共 7 个）、`README.md`、`scripts/__tests__/packaging.test.mjs`、`openspec/specs/npm-distribution/spec.md`。
- **发布流水线**：遵循“先归档后打标”流程，在 `release-v0-6-0` 完成全套离线校验并通过 `openspec archive` 归档至主规格后，统一提交包含归档目录的干净发布 commit、创建 `v0.6.0` 标签并推送远端，触发 `.github/workflows/release.yml` 执行 6 平台 `--release --locked` 构建、GitHub Release 归档发布及 7 个 `@token-trace/*` npm OIDC Trusted Publishing。
