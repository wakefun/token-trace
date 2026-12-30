# Proposal

## Why

在 Change 1 完成桌面外壳（`1540×920` 宽敞窗口几何、分层星轨色彩令牌与 `crates/token-trace/src/components/` 原生 `cpui 0.4.3` 组件库）升级后，首屏核心视图 `数据概览`（`overview.rs` 与 `charts.rs`）仍停留在早期的静态卡片与基础画布阶段：多处关键图表（4 张 KPI 的 32 分片微型趋势图、Token 构成比例条、32 分片模型健康度时间轴、28 分片项目活跃度微缩条）均被硬编码为 `.pointer_events_none()` 被动绘制而无法悬停探查或直接点击交叉下钻，异常跳转入口零散分布在卡片角落缺乏全局诊断汇总，且时序趋势图与 371 天热力图缺少移动平均包络、峰值锚点与连续活跃度统计。将 `数据概览` 重塑为叙事清晰、处处可交互的 **星轨遥测驾驶舱（Orbital Telemetry Dashboard）**，能让开发者在零新增外部依赖的前提下完成“核心体征扫视 → 实时异常脉冲分诊 → 时序与构成深度探查 → 模型与项目多维下钻”的一站式闭环。

## What Changes

- **星轨英雄 KPI 卡片与可交互 32 分片 `Sparkline` 组件**：
  - 将 4 张核心 KPI 卡片（`请求次数`、`累计 Token`、`生成速度 & TTFT`、`预估等效费用`）全面迁移至 `TelemetrySurface`，分别赋予四色星轨棱镜顶部导轨（`prism_cyan`、`prism_blue`、`prism_violet`、`prism_pink`）、主次分明的等宽数字层级以及 `MetricPill` / `StatusCapsule` 语义子指标（完整保留成功/错误/重试计数、输入/输出拆分与缓存命中率、平均/峰值 `tok/s` 与 `P50`/`P90` TTFT、缓存节省金额与活跃会话/子代理计数）。
  - 新增符合 `cpui 0.4.3` `Widget` + `Element::with` 规范的可复用交互式 `Sparkline` 组件（通过 `TokenUiExt` 暴露）：绘制平滑面积渐变、圆角折线、峰值高亮圆点与终点圆点；指针悬停时显示纵向追踪标尺与分片高亮圆环，并在固定高度槽位内实时预览该时间分片的时段与格式化指标值，全程零布局抖动。
- **可执行实时诊断脉冲条（Actionable Telemetry Anomaly Pulse Bar）**：
  - 在英雄 KPI 下方新增全局实时诊断脉冲条，自动聚合当前筛选切片内的四类可执行遥测异常——`错误/重试`（`ScopeFilter::ErrorOrRetry`）、`缓存异常`（`ScopeFilter::CacheAnomaly`）、`路由异动`（`ScopeFilter::RoutingChange`）以及非零时的 `尾部刷出`（新增 `ScopeFilter::BufferedTail` 范围过滤并在全局筛选栏、可移除筛选标签与命令面板中同步支持）。
  - 存在异常时渲染带精确计数的可点击语义诊断胶囊，一键跳转至 `请求追踪` 并自动挂载对应范围过滤（同时将 `last_active_tab = Requests` 持久化至 `settings.json`）；当当前切片四类异常均为零时，渲染沉稳的绿色健康态徽章 `遥测链路健康 · 无异常告警`。
- **交互式 4 段 Token 构成比例条**：
  - 升级 `Token 构成与缓存效率` 面板（严格维持 `缓存读取`、`未缓存输入`、`思考 Token`、`可见输出` 四段总和等于 `100%` `total_tokens` 且绝不重复计入思考链），打通比例条画布分段与底部 4 项图例的双向指针悬停命中测试：悬停任一分段或图例项时通过兼容零动画模式（`motion == 0.0`）的 `ui.animate` 聚焦高亮对应分段，并展示包含精确千分位原始 Token 数、紧凑单位数值与精确百分比占比的详情读数。
- **增强型时序趋势分析图（`Token` / `请求` / `费用`）**：
  - 在保留指标维度分段切换、悬停提示与点击柱体时间切片下钻的基础上，升级渐变柱体与水平参考网格线，叠加平滑 **移动平均趋势曲线（Moving Average Overlay）** 与 **峰值桶标记（Peak Bucket Marker）**，并在悬停时绘制垂直十字准星及多维指标浮层（展示本地时段、精确主指标与三维指标明细、占窗口总量/峰值的百分比及点击下钻提示）。
- **增强型 371 天年度活跃热力图**：
  - 在保留指标联动、周一对齐本地日历网格、悬停提示与点击单日下钻的基础上，在头部新增实时计算的三大活跃体征胶囊——**活跃天数（`Active Days`）**、**连续活跃（`Current / Max Streak`）** 与 **单日峰值（`Peak Day`）**，升级 5 阶星轨强度图例（`少 → 多`）与悬停/选中双环高亮框。
- **全交互式 32 分片模型健康度时间轴**：
  - 扩展 `token-trace-core` 中的 `ModelHealthRow` 以携带每个时间分片的精确起止时间戳、请求总数、成功/错误/重试计数与状态，将 32 分片健康度条从静态只读画布升级为完整指针交互组件：悬停任一分片弹出包含本地时间范围、请求数、成功/错误数及分片成功率 `%` 的浮层；点击左侧模型名按该模型交叉过滤，点击具体分片则 **同时应用该模型过滤与该分片的时间窗口过滤**。
- **精细化模型占比、28 分片项目分布卡片与可展开路由变体统计表**：
  - 采用 `TelemetrySurface`、`SectionHeader` 与 `MicroBar` 比例计量条重构 `模型占比分布` 与 `项目 / 工作区分布` 卡片；为项目的 28 分片活跃度微缩热力图补齐指针悬停分片时段与 Token 用量提示，保留 `parent/name` 同名工作区消歧与一键筛选/跳转 `请求追踪` 能力。
  - 升级 `模型统计明细` 8 列表格（`模型`、`请求数`、`总 Token`、`缓存命中率`、`预估费用`、`平均 TTFT`、`平均速度`、`峰值速度`）：加入内嵌份额/命中率 `MicroBar` 视觉修饰、清晰的路由变体计数展开/收起胶囊徽章，以及展开态 `↳ <responseModel>` 子行左侧的星轨强调色树形引导线。

| 路线图阶段 | 变更标识 | 本次范围归属 |
| --- | --- | --- |
| Change 1（已归档） | `upgrade-shell-window-sizing-and-cpui-components` | **已完成底座**：`1540×920` 默认窗口与几何持久化、10 列零裁切与横向滚动、`TokenPalette` 星轨令牌与 `components/` 基础组件库、可折叠侧边栏、全局命令面板 |
| Change 2（当前） | `redesign-overview-telemetry-dashboard` | **包含**：星轨英雄 KPI 与交互式 32 分片 `Sparkline`、实时诊断脉冲条（含 `尾部刷出` 范围联动）、交互式 4 段 Token 构成条、带移动平均与峰值的趋势图、带活跃体征的 371 天热力图、全交互 32 分片模型健康时间轴、升级版模型/项目卡片与带树形引导线的路由变体明细表 |
| Change 3（后续） | `redesign-request-workbench-and-forensics-inspector` | **不包含**：`请求追踪` 行密度切换、自定义列宽持久化、表格单元格内嵌微型条、行右键菜单，以及详情抽屉时序瀑布图/上下文微型条/`[`/`]` 步进和设置/支持列表/更新弹窗/空状态的视觉重构 |

## Capabilities

### New Capabilities
<!-- 本次变更聚焦于桌面端 `数据概览` 驾驶舱、图表交互与全局范围筛选联动，全部归属于既有 `desktop-ui` 能力边界，无需新增独立顶层 capability。 -->

### Modified Capabilities
- `desktop-ui`: 升级 `数据概览` 仪表盘的英雄 KPI 与交互式 32 分片微型趋势图、新增可执行实时诊断脉冲条（及同步的 `尾部刷出` 范围过滤）、升级交互式 4 段 Token 构成比例条、带移动平均线与峰值标记的时序趋势图、带活跃天数/连续活跃/单日峰值统计的 371 天热力图、可悬停与双维下钻的 32 分片模型健康度时间轴，以及采用 `MicroBar` 与树形引导线强化的模型/项目分布卡片和路由变体明细表。

## Impact

- **受影响模块**：
  - `crates/token-trace-core/src/filter.rs`、`snapshot.rs`、`lib.rs`：在 `ScopeFilter` 中扩展 `BufferedTail`（`尾部刷出`），在 `OverviewAggregates` 中暴露当前切片有效时间跨度 `(span_start_ms, span_end_ms)` 及精确的 `error_or_retry_count` / `buffered_tail_count`，并在 `ModelHealthRow` 中补充 32 个时间分片的逐片明细结构 `ModelHealthSlice`。
  - `crates/token-trace/src/components/`（新增 `sparkline.rs` 并更新 `mod.rs`、`command_palette.rs`）：新增实现 `cpui::Widget` 的交互式 `Sparkline` 组件与 `TokenUiExt::sparkline` 链式 API，并在命令面板范围筛选中同步注册 `尾部刷出`。
  - `crates/token-trace/src/topbar.rs`、`state.rs`：在全局筛选栏下拉框与可移除筛选标签中同步支持 `尾部刷出`，并在 `TokenTraceApp` 中维护概览图表悬停焦点状态（Token 分段、健康时间轴分片、项目微缩热力图分片）。
  - `crates/token-trace/src/charts.rs`、`overview.rs`：重构全部概览图表绘制、命中测试纯函数与星轨遥测驾驶舱分层布局及下钻交互。
  - `crates/token-trace/tests/headless_ui.rs`：完整保留既有概览、主题/单位切换、标签页持久化与交叉筛选回归断言，并新增 KPI 微型图悬停、异常脉冲条跳转与健康稳态、Token 构成条悬停、趋势图移动平均与峰值、热力图活跃体征、模型健康分片双维下钻及项目微缩热力图交互无头测试。
- **依赖与兼容约束**：零新增 Cargo 依赖（`Cargo.lock` 保持零改动），所有 `.icon_only()` 控件均配备非空中文 `.tooltip(...)`，所有 `ui.animate` 过渡在 `motion == 0.0` 下立即收敛零空闲重绘，`settings.json` 与磁盘索引缓存格式保持 100% 兼容。
