# Proposal

## Why

在 Change 1（桌面外壳、`1540×920` 默认窗口几何、10 列零裁切布局与 `crates/token-trace/src/components/` 原生 `cpui 0.4.3` 组件库）与 Change 2（`数据概览` 星轨遥测驾驶舱）相继归档后，工作台的第二核心主视图 `请求追踪`（`requests.rs`）、右侧滑出式取证面板 `请求详情检查器`（`detail_sheet.rs`）以及全部次级抽屉、弹窗与空状态页面（`sidebar.rs` 25-Harness 支持列表、`settings_sheet.rs`、`update_dialog.rs`、`empty_states.rs`）仍停留在早期朴素样式且缺少高频取证交互：`请求追踪` 缺少行密度切换、列宽落盘记忆、单元格内嵌比例微条与原生行右键快捷菜单；详情检查器中的时延面板仅有静态数字块而缺少直观的首字等待（`TTFT`）对流式生成（`Streaming`）与尾部刷出（`Buffered Tail Flush`）时序瀑布图及 `[`/`]` 键盘快速步进；25-Harness 目录缺少即时关键词检索。完成本变更作为三阶段路线图的收官里程碑，将使整个 Token Trace 桌面应用达成从宏观概览到单次请求级深度取证的完整 **星轨遥测工作台（Orbital Telemetry Workbench）** 体验闭环。

## What Changes

- **`请求追踪` 星轨工作台工具栏、行密度切换与列宽持久化（`requests.rs`、`settings.rs`、`command_palette.rs`）**：
  - 将 `请求追踪` 顶部纯文本摘要栏升级为星轨工作台工具栏，集成实时切片 `MetricPill` 指标胶囊（`请求数`、`累计 Token`、`命中率`、`预估费用` 与当前排序状态）、**行密度分段切换器（`紧凑` / `舒适` — `TableDensity::Compact` 与 `TableDensity::Comfortable`）** 以及 **`重置列宽` 快捷按钮**（同时完整保留双击任意列分隔条 `Role::Splitter` 重置列宽的交互）。
  - 在 `AppSettings`（`settings.json`）中以 `#[serde(default)]` 100% 向后兼容方式持久化 `request_table_density`（默认 `Compact`）与自定义列宽 `request_column_widths`（对异常极小/极大值执行安全钳制，重置列宽或双击恢复全部默认列宽时清理回 `None`）。
  - 严格保持 `紧凑` 与 `舒适` 两种密度下的可变行高与零裁切不变量：`Matched` 普通行始终保持单行紧凑高度（`matched_h < variant_h`），仅 `Variant` 与 `Mismatch` 行展开为双行展示 `↳ <responseModel>` / `异族返回`；默认列宽下全部 10 列在 `1540×920` 展开侧边栏视口内 100% 零水平裁切，窄视口或拉宽列时表头与 `50,000+` 虚拟列表像素级同步横向滚动。
- **单行单元格内嵌 `2px` 比例微条、星轨选中指示条与原生行右键菜单（`requests.rs`）**：
  - 在不增加 `Matched` 行高、不引入第二行文本的前提下，为 `缓存命中率`（存在有效命中率时）与 `输出(含思考)`（`output_tokens > 0` 时，按可见输出与紫色 `thinking_tokens` 思考占比分段着色）单元格底部内嵌纤细清晰的 `2px` `MicroBar` 比例条，严格保留表头紫色 `含思考` 与单元格 `<output>/<thinking>` 紫色像素渲染（`thinking_tokens == 0` 时省略 `/`）；并为选中行叠加左侧星轨强调色竖向指示条与平滑悬停高亮。
  - 基于 `cpui 0.4.3` 原生 `ui.context_menu` 为请求行接入中文右键快捷取证菜单，提供一键动作：`查看请求详情`、`仅看此会话`、`过滤父会话`（仅当该请求存在父会话/子代理归属时展示）、`按此模型筛选`、`复制 Event ID` 与 `复制完整 JSON`。
  - 在全局命令面板（`⌘K` / `Ctrl+K`）中同步注册 `表格密度：紧凑`、`表格密度：舒适` 与 `重置请求列表列宽` 命令。
- **请求详情取证检查器升级与 `TimingWaterfall` 时序瀑布组件（`detail_sheet.rs`、`components/timing_waterfall.rs`）**：
  - 新增符合 `cpui 0.4.3` `Widget` + `Element::with` 规范的 `TimingWaterfall` 组件（通过 `TokenUiExt::timing_waterfall` 暴露）并嵌入 `时延与吞吐量诊断` 卡片：按真实耗时比例可视化 **`TTFT`（首字等待）** 与 **`Streaming`（流式生成）** 在总耗时中的分布，在 `speed.buffered_tail` 为真时高亮琥珀色 **`Buffered Tail Flush`（`尾部刷出`）** 末端脉冲标记，支持分段悬停详情提示与无障碍角色暴露。
  - 将详情检查器全部取证卡片（摘要、`Token 精确明细`、`上下文窗口占用 (Context Window)`、`时延与吞吐量诊断`、`异常与路由诊断`、`会话与工作区溯源`）迁移至 `TelemetrySurface`、`SectionHeader` 与 `MicroBar`（为非零上下文窗口分类补充比例 `MicroBar` 计量条），**严格保留所有既有中文标签名称并严格省略所有零值字段、零 Token 上下文分类及全零空卡片**。
  - 支持详情检查器打开状态下（且无更高层弹窗或聚焦文本输入框时）按 **`[` 步进至 `上一条`**、按 **`]` 步进至 `下一条`**，并在头部 `上一条` / `下一条` 按钮旁展示 `[` / `]` `ShortcutPill` 键帽提示。
- **次级抽屉、更新确认弹窗与四大空状态的星轨视觉统一（`sidebar.rs`、`settings_sheet.rs`、`update_dialog.rs`、`empty_states.rs`）**：
  - **25-Harness 支持列表抽屉（`sidebar.rs`）**：迁移至 `TelemetrySurface` 卡片与 `StatusCapsule` 状态汇总胶囊（`已支持 1` / `规划中 24`），并在抽屉顶部新增 **即时关键词搜索框**（按名称、厂商、标识、默认路径与定位描述实时过滤 25 个 Harness；搜索词为空时完整呈现 `CLI 与终端 AI Harness (14)`、`AI IDE 与桌面客户端 (6)` 与 `IDE 扩展与插件 Harness (5)` 三大分组）。
  - **设置抽屉（`settings_sheet.rs`）**：全部设置分区迁移至 `TelemetrySurface` + `SectionHeader`，新增 `请求列表密度`（`紧凑` / `舒适`）分段切换与 `重置窗口与列宽布局` 便捷动作，100% 保留既有主题、单位、默认时间范围、自动检查更新开关与 `立即检查更新`、自定义扫描目录及索引缓存重置行为。
  - **软件更新确认弹窗（`update_dialog.rs`）**：采用 `TelemetrySurface` 与 `StatusCapsule` 升级版本对比卡片、实时下载进度面板、`SHA-512` 完整性校验反馈与失败重试面板，严格维持显式点击 `下载并重启更新` 后才开始下载的零静默下载保证。
  - **四大可执行空状态与索引加载态（`empty_states.rs`）**：将 4 类专用状态（后台初次索引进度、未检测到 Harness、当前时间范围无记录、筛选条件无匹配及零请求目录兜底态）统一升级为居中的星轨 `TelemetrySurface` 英雄卡片，绘制纯 Rust `Canvas` 星轨雷达同心环视觉图形并保留全部一键恢复按钮。

| 路线图阶段 | 变更标识 | 本次范围归属 |
| --- | --- | --- |
| Change 1（已归档） | `upgrade-shell-window-sizing-and-cpui-components` | **已完成底座**：`1540×920` 默认窗口与几何持久化、10 列零裁切与横向滚动、`TokenPalette` 星轨令牌与 `components/` 基础组件库、可折叠侧边栏、`⌘K` 命令面板 |
| Change 2（已归档） | `redesign-overview-telemetry-dashboard` | **已完成驾驶舱**：星轨英雄 KPI 与交互式 32 分片 `Sparkline`、实时诊断脉冲条与 `尾部刷出` 范围过滤、交互式图表与模型/项目多维下钻 |
| Change 3（当前收官） | `redesign-request-workbench-and-forensics-inspector` | **包含**：`请求追踪` 工具栏/行密度切换/列宽持久化/单元格内嵌 `2px` 微条/原生行右键菜单、详情检查器 `TimingWaterfall` 时序瀑布图/上下文比例微条/`[`与`]`键盘步进，以及 25-Harness 即时检索抽屉、设置抽屉、更新弹窗与四大空状态的星轨视觉收官 |

## Capabilities

### New Capabilities
<!-- 本次变更聚焦于桌面端 `请求追踪` 工作台、请求详情取证抽屉、全局命令面板扩展以及支持列表/设置/更新弹窗/空状态的交互与视觉升级，全部归属于既有 `desktop-ui` 能力边界，无需新增独立顶层 capability。 -->

### Modified Capabilities
- `desktop-ui`: 升级 `请求追踪` 工作台（行密度切换与列宽持久化、单元格内嵌 `2px` 比例微条、原生行右键取证菜单及命令面板动作）、升级滑出式请求详情检查器（`TimingWaterfall` 时序瀑布组件、上下文窗口分类比例微条与 `[`/`]` 快捷键步进）、为 25-Harness 支持列表抽屉新增即时关键词检索，并统一升级设置抽屉、更新确认弹窗与四大可执行空状态的星轨遥测视觉层次。

## Impact

- **受影响模块**：
  - `crates/token-trace-engine/src/settings.rs`、`lib.rs`：新增 `TableDensity`（`Compact` / `Comfortable`）枚举以及 `AppSettings::request_table_density` 与 `AppSettings::request_column_widths` 字段和列宽安全清洗/恢复辅助函数，保持 `#[serde(default)]` 与 `Eq` 派生 100% 向后兼容。
  - `crates/token-trace/src/components/`（新增 `timing_waterfall.rs` 并更新 `mod.rs`、`command_palette.rs`、`lib.rs`）：新增实现 `cpui::Widget` 的 `TimingWaterfall` 时序瀑布组件与 `TokenUiExt::timing_waterfall` 扩展方法；在 `CommandPalette` 中注册行密度切换与重置列宽命令。
  - `crates/token-trace/src/state.rs`、`requests.rs`：维护列宽落盘同步、行密度切换、25-Harness 目录搜索词状态，重构 `请求追踪` 工具栏、单行内嵌 `2px` `MicroBar`、左侧星轨选中指示条与 `ui.context_menu` 右键取证菜单。
  - `crates/token-trace/src/detail_sheet.rs`：迁移全部取证卡片至 `TelemetrySurface` / `SectionHeader` / `MicroBar`，嵌入 `TimingWaterfall` 并支持 `[` / `]` 键盘步进与 `ShortcutPill` 提示。
  - `crates/token-trace/src/sidebar.rs`、`settings_sheet.rs`、`update_dialog.rs`、`empty_states.rs`：完成 25-Harness 即时检索与星轨卡片升级、设置抽屉表格布局控制扩展、更新弹窗星轨状态面板与四大空状态星轨雷达英雄卡片升级。
  - `crates/token-trace/tests/headless_ui.rs`：完整保留全部既有无头回归测试，并新增行密度切换与列宽持久化、单元格微条与行高不变量、原生行右键菜单动作、`TimingWaterfall` 与 `[`/`]` 步进、25-Harness 即时搜索以及设置/更新/空状态星轨升级测试。
- **依赖与性能门禁约束**：零新增 Cargo 依赖（`Cargo.lock` 保持零改动），`50,000` 行虚拟滚动维持 `< 120` 实例化行与毫秒级帧渲染，所有 `.icon_only()` 按钮均携带非空中文 `.tooltip(...)`，且在 `motion == 0.0` 下零空闲重绘。
