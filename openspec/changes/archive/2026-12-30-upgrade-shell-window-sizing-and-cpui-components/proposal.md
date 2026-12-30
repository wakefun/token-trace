# Proposal

## Why

Token Trace 目前硬编码了 `1380×880` 的初始窗口尺寸且未持久化窗口几何与侧边栏折叠状态，导致每次启动时 `请求追踪` 的 10 列最小总宽（加上侧边栏、边距与列间距共 `1426px`）直接超出可用宽度 `46px`，右侧 `预估费用` 列被裁切、`速度 / TTFT` 与 `会话` 列严重截断，且窄窗口下搜索框被挤压至 `1px` 并缺乏横向滚动兜底。借此契机解决首屏裁切缺陷、建立符合 `cpui 0.4.3` 原生范式的 **星轨精密遥测工作台（Orbital Telemetry Workbench）** 设计系统与自定义组件库，并升级桌面端应用外壳，是后续概览仪表盘与请求取证工作台升级的必要基石。

## What Changes

- **宽敞默认窗口几何、屏幕工作区钳制与状态持久化**：将默认启动窗口尺寸从 `1380×880` 升级至 `1540×920`（保持最小窗口尺寸 `1024×680`），在 `AppSettings`（`settings.json`）中向后兼容地新增 `window_width`、`window_height`、`window_maximized` 与 `sidebar_collapsed` 字段，支持启动恢复、显示器工作区（`work_area`）越界安全钳制以及仅在状态变化时落盘。
- **10 列零裁切默认布局与表头/虚拟列表同步横向滚动兜底**：重平衡 `请求追踪` 10 列默认宽度与列间距（扩充 `速度 / TTFT`、`模型`、`缓存命中率`、`预估费用` 及 `会话` 最小宽度），确保在 `1540×920` 默认窗口（即使侧边栏展开）下 10 列完整可读且零裁切；当视口窄于列总宽（如 `1024×680` 或用户拖拽加宽列）时，提供表头与 `50,000+` 行虚拟列表完全同步的横向滚动体验。
- **星轨遥测设计系统（`theme.rs`）与 `cpui 0.4.3` 原生组件库（`crates/token-trace/src/components/`）**：升级深色（深空星轨遥测）与浅色（瓷白实验室）分层色彩令牌及星轨棱镜品牌强调色，补全 macOS / Windows / Linux 全平台中英文 UI 与等宽数字字体栈，并按 `cpui::Widget` + `Element` 链式修饰符与 `#[must_use]` 容器构建器规范创建可复用组件模块（`TelemetrySurface`、`SectionHeader`、`StatusCapsule`、`MicroBar`、`ShortcutPill`、`CommandPalette`）。
- **桌面应用外壳升级（精细化标题栏、动画可折叠侧边栏、自适应筛选栏与全局 `⌘K` 命令面板）**：
  - 在严格保持现有集成标题栏所有控件、`1024×680` 边界约束以及绿色稳态实时监听胶囊零抖动不变量的前提下，新增紧凑全局命令面板触发入口。
  - 为左侧导航栏增加平滑折叠/展开动画（展开约 `204px` ↔ 紧凑图标轨 `56px`）、中文提示折叠按钮与 `⌘B` / `Ctrl+B` 快捷键，并持久化至 `settings.json`。
  - 基于可用宽度实现全局筛选栏自适应布局，保证关键词搜索框在 `1024×680` 最小窗口下仍保持 `>= 140px` 的可用输入宽度。
  - 新增全局 `⌘K` / `Ctrl+K` 命令面板与键盘快捷键（模糊检索并一键执行标签页切换、侧边栏折叠、时间范围与范围筛选、模型/项目过滤、重置筛选、主题/单位切换、增量刷新、导出与打开设置/支持列表，以及非输入焦点下的 `1`/`2` 与 `⌘1`/`⌘2` 快速切页）。

| 路线图阶段 | 变更标识 | 本次范围归属 |
| --- | --- | --- |
| Change 1（当前） | `upgrade-shell-window-sizing-and-cpui-components` | **包含**：窗口几何与持久化、10 列零裁切与横向滚动兜底、`theme.rs` 与 `components/` 组件库、可折叠侧边栏、自适应筛选栏、全局 `⌘K` 命令面板 |
| Change 2（后续） | `redesign-overview-telemetry-dashboard` | **不包含**：`overview.rs` 与 `charts.rs` 的深度图表交互重设计（悬停 KPI 微型图、异常脉冲诊断条、移动平均趋势图、热力图连击统计等） |
| Change 3（后续） | `redesign-request-workbench-and-forensics-inspector` | **不包含**：表格行密度切换、自定义列宽持久化、单元格内嵌微型条、行右键菜单，以及详情抽屉、设置抽屉、更新弹窗与空状态主体的全面视觉重构 |

## Capabilities

### New Capabilities
<!-- 本次变更在既有 `desktop-ui` 能力边界内演进桌面外壳、窗口生命周期与表格布局，无需拆分新的顶层 capability 目录。 -->

### Modified Capabilities
- `desktop-ui`: 扩展桌面外壳规格以覆盖 `1540×920` 默认窗口与几何状态持久化、动画可折叠多 Harness 侧边栏、窄视口自适应全局筛选栏、全局 `⌘K` 命令面板与快捷键，以及 `请求追踪` 10 列首屏零裁切与表头/虚拟行同步横向滚动兜底。

## Impact

- **受影响模块**：
  - `crates/token-trace-engine/src/settings.rs`：向后兼容扩展 `AppSettings`（窗口宽高、最大化与侧边栏折叠字段及边界清洗辅助函数）。
  - `crates/token-trace/src/main.rs`、`app.rs`、`state.rs`、`lib.rs`：启动窗口尺寸与最大化配置、运行时窗口尺寸/显示器工作区钳制与按需持久化、全局快捷键与命令面板调度。
  - `crates/token-trace/src/theme.rs`：分层星轨遥测色彩令牌与跨平台（Windows / macOS / Linux）字体栈。
  - `crates/token-trace/src/components/`（新增模块树）：`cpui 0.4.3` 原生风格自定义组件库与命令面板。
  - `crates/token-trace/src/topbar.rs`、`sidebar.rs`、`requests.rs`：标题栏命令面板入口与窄窗适配、可折叠侧边栏、自适应筛选栏、10 列宽度重平衡与同步横向滚动容器。
  - `crates/token-trace/tests/headless_ui.rs`：回归验证既有 UI 不变量，并新增窗口几何持久化、10 列零裁切与窄窗横向滚动同步、侧边栏折叠、筛选栏窄窗搜索框宽度及命令面板端到端测试。
- **依赖与构建约束**：零新增 Cargo 依赖，`Cargo.lock` 保持完全不变，确保 `--locked` 跨平台发布构建零破坏；`settings.json` 保持 100% 向后兼容反序列化。
