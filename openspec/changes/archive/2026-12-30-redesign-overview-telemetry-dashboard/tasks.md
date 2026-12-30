# Tasks

## 1. 核心聚合切片扩展与 `尾部刷出` 全局范围过滤同步

- [x] 1.1 在 `crates/token-trace-core/src/filter.rs`、`snapshot.rs` 与 `lib.rs` 中新增 `ScopeFilter::BufferedTail`（`label_zh` 为 `"尾部刷出"`，匹配 `req.speed.buffered_tail`），在 `OverviewAggregates` 中暴露当前切片有效时间跨度 `(span_start_ms, span_end_ms)` 以及精确去重的 `error_or_retry_count` 和 `buffered_tail_count`，并新增 `ModelHealthSlice` 结构及 `ModelHealthRow::slice_details: [ModelHealthSlice; 32]`（保留既有 `slices` 字段兼容），编写 `token-trace-core` 单元测试验证 `BufferedTail` 过滤、异常请求计数对齐及 32 分片起止时间与分片成功率计算（`cargo test -p token-trace-core` 通过）。
- [x] 1.2 在 `crates/token-trace/src/topbar.rs`、`components/command_palette.rs` 与 `state.rs` 中同步接入 `ScopeFilter::BufferedTail`（覆盖筛选栏范围下拉框、`范围: 尾部刷出` 可移除筛选标签以及命令面板 `范围筛选：尾部刷出` 检索项），并在 `TokenTraceApp` 中新增概览交互悬停状态字段（`hovered_token_segment`、`hovered_health_cell`、`hovered_project_bucket`），运行 `cargo test -p token-trace --lib` 验证编译与命令面板单元检查通过。

## 2. 交互式 32 分片 `Sparkline` 组件与图表几何/统计算法升级

- [x] 2.1 创建 `crates/token-trace/src/components/sparkline.rs` 并在 `components/mod.rs`（`TokenUiExt::sparkline`）中导出，遵循 `cpui 0.4.3` `Widget` + `Element::with` 链式修饰符规范实现交互式 32 分片微型趋势图组件（绘制平滑面积渐变、圆角折线、峰值高亮锚点与末端圆点，支持 `sparkline_bucket_at_x` 指针悬停纵向准星及零高度抖动的画布内时段/指标预览浮层），在组件无头单元测试中验证浅色/深色渲染、悬停分片命中与 `motion == 0.0` 下零空闲重绘（`cargo test -p token-trace --lib` 通过）。
- [x] 2.2 升级 `crates/token-trace/src/charts.rs`，实现并导出共享几何命中测试与统计纯函数（`token_segment_at_x`、`compute_moving_average`、`compute_heatmap_vitals`、`health_slice_at_x`、`micro_heatmap_bucket_at_x` 及四向边界钳制画布浮层），升级 4 段 Token 构成条活跃分段聚焦绘制、时序趋势图移动平均平滑曲线叠加与峰值桶标记及十字准星多指标占比浮层、371 天热力图双环高亮、32 分片模型健康时间轴分片高亮环与 28 分片项目微缩热力图分片高亮，并在 `charts.rs` 单元测试中验证各画布边界命中测试、移动平均序列以及热力图活跃天数/当前与最长连续活跃/单日峰值计算（`cargo test -p token-trace --lib` 通过）。

## 3. 星轨遥测驾驶舱（`overview.rs`）分层重构与全表面交互闭环

- [x] 3.1 重构 `crates/token-trace/src/overview.rs` 上半区（英雄 KPI 矩阵、实时诊断脉冲条与交互式 Token 构成面板）：（a）基于 `TelemetrySurface` 四色星轨棱镜顶部导轨（`prism_cyan`、`prism_blue`、`prism_violet`、`prism_pink`）、`MetricPill`/`StatusCapsule` 及交互式 `Sparkline` 升级 4 张 KPI 卡片（严格保留 `"请求次数"`、`"累计 Token"`、`"生成速度 & TTFT"`、`"预估等效费用"` 无障碍标签及窄视口响应式列数降级）；（b）新增实时诊断脉冲条，按需渲染 `错误/重试`、`缓存异常`、`路由异动`、`尾部刷出` 可点击胶囊一键跳转 `请求追踪` 并持久化 `last_active_tab`，全零异常时渲染绿色稳态徽章 `遥测链路健康 · 无异常告警`；（c）打通 `Token 构成与缓存效率` 比例条分段与 4 项图例的双向指针悬停、`ui.animate` 零动画安全高亮及千分位精确数值/占比读数，并在 `crates/token-trace/tests/headless_ui.rs` 中新增无头测试验证微型图悬停零布局位移、脉冲条异常跳转与全零健康态徽章以及 Token 构成条悬停读数（`cargo test -p token-trace --test headless_ui` 通过）。
- [x] 3.2 重构 `crates/token-trace/src/overview.rs` 下半区（时序与热力分析、全交互模型健康时间轴、分布卡片与路由变体明细表）：（a）接入移动平均/峰值增强版趋势图，并在 371 天热力图头部呈现 `活跃天数`、`连续活跃`、`单日峰值` `MetricPill` 与 `少 → 多` 5 阶图例；（b）升级 32 分片模型健康度时间轴支持分片悬停详情浮层、点击模型名筛选模型、点击分片同时应用模型过滤与该分片 `TimeSliceFilter` 双维交叉筛选；（c）使用 `TelemetrySurface`、`SectionHeader` 与 `MicroBar` 升级 `模型占比分布`、带可悬停 28 分片微缩热力图的 `项目 / 工作区分布` 以及带内嵌 `MicroBar`、变体计数展开胶囊与星轨强调色树形引导线的 `模型统计明细` 8 列表格（严格保留 `"↳ <responseModel>"` 子行标签与点击下钻），并在 `headless_ui.rs` 中新增测试验证热力图活跃体征、模型健康分片双维下钻、项目微缩热力图悬停、`1024×680` 窄窗口概览零溢出渲染及全部既有概览回归断言（`cargo test -p token-trace --test headless_ui` 通过）。

## 4. 全工作区回归与零依赖变更门禁校验

- [x] 4.1 执行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 以及 `git diff --exit-code Cargo.lock`，确认全工作区零编译/Clippy 告警、全部单元与无头 UI 集成测试 100% 通过且 `Cargo.lock` 保持零改动。
