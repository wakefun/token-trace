# Design

## Context

Change 1 已交付 `1540×920` 默认窗口几何、`TokenPalette` 双主题分层表面与星轨四色棱镜令牌（`prism_cyan`、`prism_blue`、`prism_violet`、`prism_pink`），以及 `crates/token-trace/src/components/` 原生 `cpui 0.4.3` 组件库（`TelemetrySurface`、`SectionHeader`、`StatusCapsule`、`MetricPill`、`MicroBar`、`ShortcutPill`、`CommandPalette`）。当前 `数据概览`（`overview.rs` 与 `charts.rs`）面临以下需要系统性升级的技术约束（动机详见 `proposal.md`）：

1. **多处画布处于只读盲区**：4 张 KPI 卡片的 32 分片微型图、Token 构成比例条、32 分片模型健康度时间轴以及 28 分片项目微缩热力图全部标记了 `.pointer_events_none()`，缺乏坐标命中测试纯函数与悬停状态管理。
2. **核心聚合切片缺少时间跨度与逐片明细导出**：`token-trace-core::snapshot::compute_overview_aggregates` 在内部计算了有效时间跨度 `(span_start, span_end)` 以及模型健康度每个分片的 `slice_ok` / `slice_err` / `slice_retry`，但未将其保存在 `OverviewAggregates` 与 `ModelHealthRow` 中，导致 UI 层无法渲染分片时间区间、逐片请求/错误计数与“模型 + 时间分片”双维交叉下钻；同时 `ScopeFilter` 尚缺 `BufferedTail`（`尾部刷出`）变体，`OverviewAggregates` 也未单独统计与 `ScopeFilter::ErrorOrRetry` 严格对齐的去重请求计数及 `buffered_tail_count`。
3. **既有无头 UI 测试与性能不变量约束**：`crates/token-trace/tests/headless_ui.rs` 对关键无障碍文本（如 `Role::Label` `"请求次数"`、`"累计 Token"`、`"生成速度 & TTFT"`、`"预估等效费用"`、`"Token 构成与缓存效率"`、展开变体行 `"↳ gemini-4-neon-control"` 及点击跳转持久化 `last_active_tab = Requests`）有严格回归断言；同时 `motion == 0.0` 下所有 `ui.animate` 必须单帧立即收敛且 `!frame.repaint`，所有 `.icon_only()` 按钮必须具备非空中文 `.tooltip(...)`。

```mermaid
flowchart TB
    subgraph Core["token-trace-core 聚合与过滤层 (snapshot.rs / filter.rs)"]
        FS["FilterState + ScopeFilter (新增 BufferedTail '尾部刷出')"]
        OA["OverviewAggregates: span_start_ms..span_end_ms + 异常精确计数 + ModelHealthSlice[32]"]
        FS -->|"evaluate_view_slice_with_tz"| OA
    end

    subgraph Dashboard["数据概览 · 星轨遥测驾驶舱 (overview.rs / charts.rs / components/)"]
        Tier1["第一层 · 星轨英雄 KPI 矩阵: 4 张四色棱镜 TelemetrySurface + 交互式 32 分片 Sparkline 组件"]
        Tier2["第二层 · 实时诊断脉冲条: 错误/重试 · 缓存异常 · 路由异动 · 尾部刷出 胶囊 (全零时显示绿色稳态健康徽章)"]
        Tier3["第三层 · 交互式 4 段 Token 构成面板: 比例条分段 <-> 4 项图例双向悬停高亮 + 千分位精确读数"]
        Tier4["第四层 · 时序与日历深度分析: 时序趋势图 (移动平均曲线 + 峰值标记 + 十字准星) & 371 天热力图 (活跃天数/连续活跃/单日峰值)"]
        Tier5["第五层 · 路由健康与分布下钻: 32 分片模型健康时间轴 (双维下钻) + 模型/项目 MicroBar 分布卡片 + 树形引导路由变体明细表"]
        Tier1 --> Tier2 --> Tier3 --> Tier4 --> Tier5
    end

    OA --> Dashboard
    Tier2 -.->|"一键设置 ScopeFilter + set_active_tab(Requests)"| FS
    Tier4 -.->|"点击设置/取消 TimeSliceFilter"| FS
    Tier5 -.->|"点击设置 Model / TimeSlice / Project / Variant"| FS
```

## Goals / Non-Goals

**Goals:**
- 在 `token-trace-core` 中以零额外遍历开销补齐 `ScopeFilter::BufferedTail`、切片有效时间边界 `(span_start_ms, span_end_ms)`、精确异常请求计数以及 32 分片模型健康度逐片明细 `ModelHealthSlice`。
- 沉淀符合 `cpui 0.4.3` `Widget` + `Element::with` 规范的交互式 `Sparkline` 组件，并将 `overview.rs` 全部卡片统一构建于 `TelemetrySurface`、`SectionHeader`、`StatusCapsule`、`MetricPill` 与 `MicroBar` 之上。
- 为概览页全部 6 类数据可视化表面提供纯函数几何命中测试、平滑零抖动悬停提示以及精准的交叉筛选/切页下钻闭环。
- 100% 兼容既有 `headless_ui.rs` 全部测试、零动画模式零空闲重绘、窄窗口（`1024×680`）自适应排版与零新增 Cargo 依赖约束。

**Non-Goals:**
- 不修改 `Cargo.toml` 依赖项或 `Cargo.lock`。
- 不在本变更中改造 `请求追踪`（`requests.rs`）的行密度切换、列宽持久化、单元格内嵌微型条或行右键菜单，也不重构 `detail_sheet.rs`、`settings_sheet.rs`、25-Harness 支持列表主体、`update_dialog.rs` 与 `empty_states.rs`（全部保留给 Change 3）。

## Decisions

### 1. `token-trace-core` 聚合模型与 `ScopeFilter::BufferedTail` 扩展

- **选择方案**：
  - **`ScopeFilter` 新增 `BufferedTail`（`crates/token-trace-core/src/filter.rs`）**：
    - `ScopeFilter::ALL` 扩展为 8 项，新增 `ScopeFilter::BufferedTail`，`label_zh()` 返回 `"尾部刷出"`，`matches(req)` 返回 `req.speed.buffered_tail`。
    - 在 `topbar.rs` 的范围下拉框、`范围: 尾部刷出` 可移除筛选标签，以及 `components/command_palette.rs` 的 `范围筛选：尾部刷出` 命令中同步接入，确保从概览诊断脉冲条点击跳转后，用户在筛选栏能直观看到并随时移除该范围约束。
  - **`OverviewAggregates` 零成本字段补齐（`crates/token-trace-core/src/snapshot.rs`）**：
    - 新增 `pub span_start_ms: i64` 与 `pub span_end_ms: i64`（直接保存 `effective_time_bounds` 的计算结果），使所有固定分片条（32 分片 KPI 微型图、32 分片模型健康时间轴、28 分片项目微缩热力图）无需重复推导即可通过统一公式计算任意分片 `i` 的本地起止时间 `[start + i * span / N, start + (i + 1) * span / N)`。
    - 新增 `pub error_or_retry_count: usize`（当 `r.has_error_or_retry()` 为真时递增，避免同一条既报错又重试的请求在 `error_count + retry_request_count` 中被重复累加而与 `ScopeFilter::ErrorOrRetry` 列表行数不一致）与 `pub buffered_tail_count: usize`（当 `r.speed.buffered_tail` 为真时递增）。
  - **`ModelHealthSlice` 逐片明细结构（`crates/token-trace-core/src/snapshot.rs` 并由 `lib.rs` 重导出）**：
    - 定义 `Copy` 值类型 `ModelHealthSlice { pub status: HealthSliceStatus, pub start_ms: i64, pub end_ms: i64, pub total_requests: u32, pub success_count: u32, pub error_count: u32, pub retry_count: u32 }`，提供 `pub fn success_rate(&self) -> Option<f64>`。
    - 在 `ModelHealthRow` 中保留既有 `pub slices: [HealthSliceStatus; 32]` 字段以确保源码向后兼容，同时新增 `pub slice_details: [ModelHealthSlice; 32]`，直接复用 `build_model_health` 内部已有的 `slice_ok` / `slice_err` / `slice_retry` 数组填充。
- **备选方案对比**：
  - *在 UI 渲染帧中重新扫描 `view.filtered_indices` 计算分片明细与尾部刷出数*：破坏了“单次切片评估、每帧零分配渲染”的架构不变量，在 `50,000` 条记录下会引入不必要的帧延迟，因此在 `compute_overview_aggregates` 单次遍历中一并产出是最优方案。
  - *点击 `尾部刷出` 仅用关键词搜索模拟*：关键词无法匹配数值速度特征 `req.speed.buffered_tail`；扩展 `ScopeFilter::BufferedTail` 能实现 100% 精确过滤与统一的芯片移除体验。

### 2. `cpui 0.4.3` 原生交互式 `Sparkline` 组件与星轨英雄 KPI 卡片

- **选择方案**：
  - 创建 `crates/token-trace/src/components/sparkline.rs` 并在 `components/mod.rs` 的 `TokenUiExt` 中暴露 `fn sparkline(&mut self, values: &'a [f64], color: Color, palette: &TokenPalette) -> Element<'_, 'a, Sparkline<'a>>`（或持有轻量切片/Arc）。
  - **`Sparkline` 组件行为与链式修饰符（`SparklineExt`）**：
    - 支持 `.h(f32)`（默认 `36.0`）、`.span_bounds(start_ms, end_ms)`、`.value_kind(SparklineValueKind)`（`Requests(UnitMode)` / `Tokens(UnitMode)` / `ThroughputTps` / `CostUsd`）等修饰符。
    - 内部通过 `ui.canvas(Sizing::FILL, height).track_pointer()` 绘制：平滑线性渐变填充区、圆角折线、**全局峰值桶实心高亮锚点**与末端锚点。
    - **零布局抖动悬停探查**：当 `resp.hovered()` 且 `ui.pointer()` 落在画布内时，调用纯函数 `sparkline_bucket_at_x(local_x, width, values.len()) -> Option<usize>` 计算命中分片 `idx`，绘制垂直细准星线与命中数据点双环圆点，并在画布顶部安全边界内绘制紧凑胶囊浮层（显示该分片本地时间段与格式化数值），卡片总高度保持恒定不变。
  - **4 张星轨英雄 KPI 卡片升级（`overview.rs`）**：
    - 响应式列数：当 `ui.available_width() >= 920.0`（含 `1540×920` 默认窗口）时采用 `ui.grid_cols(4)`，窄视口（如 `1024×680` 展开侧边栏下 `~784px`）自动切换为 `ui.grid_cols(2)`，彻底杜绝窄窗下子指标挤压截断。
    - 四张卡片分别绑定星轨四色顶部导轨并严格保留既有标题 `Role::Label`：

| 卡片标题 (`Role::Label`) | 顶部棱镜导轨 | 主指标 (Tabular Mono) | 交互式 32 分片序列 | 底部语义子指标 (`MetricPill` / `StatusCapsule`) |
| --- | --- | --- | --- | --- |
| `请求次数` | `prism_cyan` | `total_requests` | `kpi_sparklines.requests` | `成功 <N>`（绿）、`错误 <N>`（非零时可点击跳至 `错误/重试`）、`重试 <N>`（琥珀） |
| `累计 Token` | `prism_blue` | `total_tokens` | `kpi_sparklines.tokens` | `入 <In> · 出 <Out>` 拆分 + `命中 <Rate>` 语义着色胶囊 |
| `生成速度 & TTFT` | `prism_violet` | `avg_tps` (`tok/s`) | `kpi_sparklines.avg_tps` | `峰值 <Peak>` + `P50 <ms>` + `P90 <ms>` 紧凑指标读数 |
| `预估等效费用` | `prism_pink` | `estimated_cost_usd` | `kpi_sparklines.cost_usd` | `缓存省 <USD>`（正值绿色高亮，否则 `缓存省 —`）+ `<S> 会话 · <A> 子代理` |

- **备选方案对比**：
  - *悬停微型图时在卡片下方动态插入一行 DOM 文本*：会导致整页概览瀑布流发生垂直跳动（Layout Shift）；采用画布内界限钳制浮层（辅以卡片头部右侧固定宽度预览槽）实现 `0.0px` 高度抖动。

### 3. 可执行实时诊断脉冲条（实时异常分诊中心）

- **选择方案**：
  - 紧随英雄 KPI 矩阵下方放置基于 `TelemetrySurface` 的紧凑单行/自适应流式 **实时诊断脉冲条**（标题/前缀标识 `实时诊断脉冲`）：
    - 检查当前 `OverviewAggregates` 的四项精确异常计数：
      1. `错误/重试`：`ov.error_or_retry_count` → 对应 `ScopeFilter::ErrorOrRetry`（色彩 `palette.danger`）
      2. `缓存异常`：`ov.cache_anomaly_count` → 对应 `ScopeFilter::CacheAnomaly`（色彩 `palette.warning`）
      3. `路由异动`：`ov.routing_change_count` → 对应 `ScopeFilter::RoutingChange`（色彩 `palette.prism_violet`）
      4. `尾部刷出`：`ov.buffered_tail_count` → 对应 `ScopeFilter::BufferedTail`（色彩 `palette.info`）
    - **全零稳态**：当四项计数全部为 `0` 时，渲染带绿色圆点的非交互稳态 `StatusCapsule`：`遥测链路健康 · 无异常告警`，并展示当前切片总请求与全局缓存命中率简报。
    - **异常分诊态**：仅渲染计数 `> 0` 的可交互 `StatusCapsule`（`.interactive(true)`，暴露 `Role::Button`、`CursorIcon::Pointer` 及中文 `.tooltip("点击跳转至请求追踪并筛选...")`）。点击任一胶囊立即执行 `app.filter.scope = target_scope; app.set_active_tab(ActiveTab::Requests); app.rebuild_view_slice();`，确保自动切换至 `请求追踪` 并持久化 `last_active_tab` 至 `settings.json`。
- **备选方案对比**：
  - *始终展示全部 4 个按钮并将 0 计数置灰禁用*：在健康切片下增加视觉噪音；按需呈现非零异常并在全零时切换为沉稳绿色健康徽章，信噪比显著更高。

### 4. 全画布几何命中测试、零动画安全悬停与深度图表增强

```mermaid
sequenceDiagram
    participant P as 用户指针 (Hover / Click)
    participant O as overview.rs 视图容器
    participant C as charts.rs 纯函数命中与绘制
    participant S as TokenTraceApp 状态 (state.rs)

    P->>O: 指针移入图表画布 / 图例项
    O->>C: 调用纯函数 hit_test(local_pos, rect_size, count)
    C-->>O: 返回命中索引 Some(idx)
    O->>S: 更新 hovered_* 状态并设置 CursorIcon::Pointer
    O->>C: paint_*(..., hovered_idx) 绘制高亮环 / 十字准星 / 边界钳制浮层

    P->>O: 点击 32 分片模型健康时间轴的第 k 分片
    O->>S: 同时写入 filter.model = Some(model) 与 filter.time_slice = Some(slice_k)
    S->>S: rebuild_view_slice() 同步刷新全局筛选标签与概览数据
```

- **选择方案**：在 `TokenTraceApp`（`state.rs`）中维护轻量悬停焦点状态，并在 `charts.rs` 中将每类图表的布局几何提取为绘制与命中测试共享的纯函数（100% 可单元测试）：

| 图表表面 | 共享命中测试纯函数 (`charts.rs`) | `TokenTraceApp` 悬停状态 | 视觉增强与点击交互行为 |
| --- | --- | --- | --- |
| KPI 32 分片微型图 | `sparkline_bucket_at_x(x, w, n)` | 组件局部帧指针读取（无全局状态污染） | 平滑面积渐变 + 峰值点 + 悬停纵向准星与时段/数值紧凑浮层 |
| 4 段 Token 构成条 + 图例 | `token_segment_at_x(x, w, &comp)` | `hovered_token_segment: Option<usize>` | 比例条分段与 4 项图例双向悬停联动；`ui.animate` 高亮活跃分段；展示千分位精确 Token、紧凑单位值与精确占比 `%` |
| 时序趋势分析图 | `trend_bucket_at_x(x, w, n)`（保留兼容） | `hovered_trend_idx: Option<usize>` | 渐变柱体 + **自适应窗口移动平均平滑折线** (`compute_moving_average`) + **峰值桶高亮标记** + 悬停十字准星与多指标占比浮层；点击切换 `TimeSliceFilter` |
| 371 天年度活跃热力图 | `heatmap_cell_at_pos(...)`（保留兼容） | `hovered_heatmap_idx: Option<usize>` | 头部新增 `compute_heatmap_vitals` 计算的 **活跃天数**、**连续活跃（当前/最长）**、**单日峰值** `MetricPill` + `少 → 多` 5 阶图例 + 双环高亮框；点击切换单日 `TimeSliceFilter` |
| 32 分片模型健康时间轴 | `health_slice_at_x(x, w, 32)` | `hovered_health_cell: Option<(usize, usize)>` | 悬停分片显示本地时段、请求数、成功/错误数与成功率 `%`；点击模型名筛选模型；**点击分片同时应用 `filter.model` 与该分片 `filter.time_slice`**（再次点击同一模型+分片可切换解除时间分片） |
| 28 分片项目微缩热力图 | `micro_heatmap_bucket_at_x(x, w, 28)` | `hovered_project_bucket: Option<(usize, usize)>` | 悬停高亮单格并弹出该分片时段与 Token 用量浮层；点击项目行筛选项目，点击 `请求` 按钮筛选项目并跳至 `请求追踪` |

- **关键算法细节**：
  - **趋势图移动平均（`compute_moving_average`）**：对非空桶序列采用窗口半径 `r = 1`（当桶数 `<= 12` 时 3 点窗口）或 `r = 2`（当桶数 `> 12` 时 5 点中心/因果平滑窗口，边界按实际有效邻居均值归一化，不向零填充越界项），使用高对比强调色半透明描边与数据点微锚点叠加在柱体上方，使脉冲峰值与基底趋势一目了然。
  - **371 天热力图活跃体征（`compute_heatmap_vitals`）**：
    - `active_days`：`cells.iter().filter(|c| c.requests > 0).count()`。
    - `max_streak`：遍历 `cells` 统计连续 `requests > 0` 的最大天数。
    - `current_streak`：从 `cells.last()`（今日）向前统计连续活跃天数；若今日尚未产生请求（`today.requests == 0`）但昨日活跃，则从昨日起向前累计当前未断连周期（常见开发者日历惯例，若今日与昨日均为 0 则为 `0`）。
    - `peak_day`：按当前选中 `ChartMetric`（`Token` / `请求` / `费用`）选取最大值大于 `0` 的日期与格式化指标字符串。

### 5. 模型/项目分布卡片与带树形引导线的路由变体明细表

- **选择方案**：
  - **`模型占比分布` 与 `项目 / 工作区分布`**：均升级为 `TelemetrySurface` + `SectionHeader`，采用 `ui.micro_bar(share, color, palette.surface_sunken)`（自动暴露 `Role::Meter`）替代旧手绘进度条，保留同名工作区 `parent/name` 消歧标签、活跃筛选高亮底色以及行尾 `请求` 快捷下钻按钮。
  - **`模型统计明细` 8 列表格**：
    - 保持 8 列列头与右对齐等宽数字排版（`模型`、`请求数`、`总 Token`、`缓存命中率`、`预估费用`、`平均 TTFT`、`平均速度`、`峰值速度`），在 `总 Token` 与 `缓存命中率` 单元格内嵌入紧凑 `MicroBar`（宽度 `44~56px`、高度 `4px`）直观呈现跨模型体量与命中率水位。
    - 多变体父行渲染清晰的变体计数展开胶囊（如 `2 变体` + 旋转箭头图标按钮，保留非空中文 `.tooltip("展开路由变体")` / `.tooltip("收起路由变体")`）。
    - 展开后的子行左侧缩进槽（`28px`）使用 `ui.canvas` 绘制 `2px` 星轨强调色 **树形连接引导线**（中间子项绘制垂直贯穿干线加水平分支短线，末尾子项闭合为圆角折角连接线），子行标题文本严格保持 `format!("↳ {}", variant.response_model)`，确保 `h.find(Role::Label, "↳ gemini-4-neon-control")` 与点击子行跳转 `请求追踪`（同时设置 `filter.model` + `filter.response_model` 并持久化 `last_active_tab`）100% 兼容。

## Risks / Trade-offs

- **[Risk] Token 构成条 `ui.animate` 在 `cpui-test` 无头模式下若持续请求重绘会导致 `motion == 0.0` 稳态检查失败** → **Mitigation**：严格使用 `cpui` 原生 `ui.animate(id, target)`（在 `theme.motion == 0.0` 时首帧直接返回 `target` 且不置位 `repaint`），绝不编写基于帧计时器的手写循环动画，并在无头测试中显式断言 `!h.frame().repaint`。
- **[Risk] 在 `1024×680` 最小窗口（展开侧边栏可用宽约 `784px`）下，4 列 KPI 卡片或两栏分布卡片发生文字重叠或水平溢出** → **Mitigation**：根据 `ui.available_width()` 对 KPI 矩阵（`< 920px` 切 2 列）、Token 构成 4 项图例（`< 880px` 切 2 列）与模型/项目双栏卡片（`< 860px` 切单列堆叠）实施响应式网格降级，并在 `1024×680` 无头测试中断言全屏非空且关键控件完整落于视口内。
- **[Risk] 画布悬停浮层靠近右边缘或底边缘时被画布裁剪** → **Mitigation**：统一升级 `charts.rs` 中的 `paint_canvas_tooltip` 支持多行文本测量与四向边界钳制（自动在锚点左/右、上/下翻转），保证任何边缘分片的提示框 100% 完整可读。
- **[Risk] 修改卡片标题或变体子行文本破坏既有 `headless_ui.rs` 选择器** → **Mitigation**：严格锁定 `"请求次数"`、`"累计 Token"`、`"生成速度 & TTFT"`、`"预估等效费用"`、`"Token 构成与缓存效率"` 及 `"↳ <responseModel>"` 的精确无障碍标签名称。

## Migration Plan

1. **零状态迁移成本**：本变更不修改 `index-v1.bin` 磁盘缓存结构，也不破坏 `settings.json` 既有字段（`ScopeFilter` 仅作为运行时内存筛选状态，不落盘到 `settings.json`）。
2. **验证与回滚**：所有新增纯函数算法（分片命中测试、移动平均、热力图活跃体征、32 分片健康明细）均在 `token-trace-core` 与 `token-trace` 单元测试中独立锁定，若需回滚可直接还原 UI 与聚合扩展而不影响用户本地任何历史数据或配置文件。
