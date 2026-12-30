# Design

## Context

Change 1（桌面外壳、`1540×920` 默认窗口几何、10 列零裁切布局与 `crates/token-trace/src/components/` 原生组件库）与 Change 2（`数据概览` 星轨遥测驾驶舱）已完成并归档。作为三阶段路线图的收官变更，本设计聚焦于 `请求追踪`（`requests.rs`）、滑出式取证面板 `请求详情检查器`（`detail_sheet.rs`）以及全部次级抽屉、更新弹窗与空状态页面（`sidebar.rs`、`settings_sheet.rs`、`update_dialog.rs`、`empty_states.rs`）的工程落地（变更动机详见 `proposal.md` - Why，行为契约详见 `specs/desktop-ui/spec.md`）：

1. **`AppSettings` 序列化与 `Eq` 派生约束**：`crates/token-trace-engine/src/settings.rs` 中的 `AppSettings` 派了 `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]` 并标注 `#[serde(default)]`，且既有测试依赖 `assert_eq!(loaded, s)` 与缺失字段的旧版 `settings.json` 无损反序列化。新增的列表密度与列宽持久化字段必须完全兼容 `Eq` 且能安全抵御手动篡改的极端数值（如 `0`、负数或超大像素值）。
2. **`请求追踪` 虚拟化性能与像素级几何回归不变量**：`crates/token-trace/tests/headless_ui.rs` 严格断言了以下几何与渲染不变量：
   - `1540×920` 默认窗口且展开侧边栏（`204px`）时，10 列列头与数据单元格必须 `100%` 无裁切落于视口内，且最右列 `预估费用` 数据单元格右边界与列头右边界误差 `< 2.0px`。
   - 所有 `Matched` 普通行（即便同时携带 `thinking_tokens > 0`、`ttft_ms > 0` 与 `缓存清空` 异常徽章）高度必须保持一致的单行紧凑高度（`(matched_rich_rect.h - no_think_rect.h).abs() < 1.5`），且严格小于 `Variant` 与 `Mismatch` 的双行高度（`matched_h < variant_h`、`matched_h < mismatch_h`）。
   - `输出(含思考)` 列头中的 `含思考` 与单元格中的思考数值（如 `100/80` 中的 `80`）必须通过紫色像素断言（`b - g >= 24 && r - g >= 8`），`thinking_tokens == 0` 时不得输出 `/`。
   - `50,000` 行压测必须维持 `< 120` 个实例化 `Role::Row` 并在无头渲染下毫秒级完成；`cpui-test` 的 `Harness::find(role, name)` 在存在多个同名同角色无障碍节点时会触发 `panic!`，因此虚拟列表行内新增的 `MicroBar`（`Role::Meter`）绝不能使用跨行重复的静态 `aria_label`。
3. **`请求详情检查器` 与次级抽屉的无障碍选择器兼容**：既有测试依赖精确的 `Role::Label`（`"Token 精确明细"`、`"上下文窗口占用 (Context Window)"`、`"时延与吞吐量诊断"`、`"会话与工作区溯源"`、`"项目"`、`"工作区路径"`、`"CLI 与终端 AI Harness (14)"` 等）、精确的按钮名（`"上一条"`、`"下一条"`、`"过滤父会话"`、`"关闭 (Esc)"`、`"下载并重启更新"` 等）、严格的零值省略规则（如 `ttft_ms == Some(0)` 时 `Role::Label` `"首字延迟 (TTFT)"` 必须为 `None`，全零取消请求隐藏 Token/上下文/时延三张卡片），以及关闭次级抽屉时主界面 `h.only(Role::TextInput)` 仅匹配全局筛选栏搜索框。

```mermaid
flowchart TB
    subgraph EngineSettings["token-trace-engine 持久化配置层 (settings.rs)"]
        AS["AppSettings (#[serde(default)], Eq)"]
        TD["TableDensity: Compact '紧凑' (默认) | Comfortable '舒适'"]
        CW["request_column_widths: Option<Vec<Option<u16>>> (48..=1200px 安全钳制)"]
        AS --> TD
        AS --> CW
    end

    subgraph Workbench["Tab 2 · 请求追踪工作台 (requests.rs / command_palette.rs)"]
        TB["星轨工作台工具栏: 请求数/累计 Token/命中率/预估费用 MetricPill + 紧凑/舒适切换 + 重置列宽"]
        VR["虚拟化 10 列行 (TraceRowWidget): 绝对定位左侧 3px 星轨选中条 + 底部 2px 内嵌 MicroBar"]
        CM["原生行右键菜单 (ui.context_menu): 查看请求详情 · 仅看此会话 · 过滤父会话 · 按此模型筛选 · 复制 ID/JSON"]
        TB --> VR --> CM
    end

    subgraph Forensics["右侧滑出 · 请求详情取证检查器 (detail_sheet.rs / timing_waterfall.rs)"]
        NAV["头部步进栏: 上一条 '[' / 下一条 ']' ShortcutPill + 键盘无冲突步进"]
        TW["TimingWaterfall (cpui::Widget): TTFT 首字等待 vs Streaming 流式生成 + 琥珀色尾部刷出脉冲标记"]
        CW_BAR["上下文窗口与 Token 卡片: TelemetrySurface + SectionHeader + 正值分类比例 MicroBar (零值严格省略)"]
        NAV --> TW --> CW_BAR
    end

    subgraph Secondary["次级抽屉 · 更新弹窗 · 四大空状态"]
        CAT["25-Harness 支持列表 (sidebar.rs): StatusCapsule 汇总 + 即时关键词过滤搜索框"]
        SET["设置抽屉 (settings_sheet.rs): 请求列表密度切换 + 重置窗口与列宽布局"]
        UPD["更新确认弹窗 (update_dialog.rs): TelemetrySurface 版本对比 + SHA-512 进度与重试"]
        EMP["四大可执行空状态 (empty_states.rs): 居中星轨英雄卡片 + Canvas 同心雷达环图形"]
    end

    EngineSettings <-->|"实时同步与原子落盘"| Workbench
    EngineSettings <-->|"双向联动"| SET
    CM -.->|"打开详情或交叉过滤"| Forensics
```

## Goals / Non-Goals

**Goals:**
- 在不破坏 `AppSettings` 的 `Eq` 派生与旧版 `settings.json` 向后兼容性的前提下，实现行密度（`紧凑` / `舒适`）与自定义列宽的持久化、边界清洗与一键重置。
- 在严格保持 `Matched` 单行恒定高度、10 列 `0.0px` 列头对齐与 `50,000` 行高速虚拟化的前提下，交付工作台工具栏、单行单元格内嵌 `2px` 比例微条、左侧星轨选中指示条与原生 `ui.context_menu` 右键取证菜单。
- 构建符合 `cpui 0.4.3` `Widget` + `Element::with` 规范的 `TimingWaterfall` 时序瀑布组件，升级详情检查器全部取证卡片并支持 `[` / `]` 键盘快速步进。
- 为 25-Harness 支持列表抽屉补齐即时关键词检索，并将设置抽屉、更新确认弹窗与四大空状态统一至星轨遥测设计语言。

**Non-Goals:**
- 不引入任何新增 Cargo 依赖，不修改 `Cargo.toml` 依赖集或 `Cargo.lock`。
- 不改变 `index-v1.bin` 本地增量索引磁盘缓存格式，不改变 `token-trace-core` 的 Token 核算、缓存异常判定或尾部刷出速度回退公式。

## Decisions

### 1. `TableDensity` 与 `request_column_widths` 的 `Eq` 安全持久化及容错反序列化

- **选择方案**：
  - 在 `crates/token-trace-engine/src/settings.rs`（并由 `token-trace-engine` 重导出）中定义：
    - `TableDensity` 枚举：`#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)] pub enum TableDensity { #[default] Compact, Comfortable }`，提供 `label_zh(self) -> &'static str`（`"紧凑"` / `"舒适"`）。
    - 在 `AppSettings` 中新增：
      - `pub request_table_density: TableDensity`（默认 `TableDensity::Compact`）。
      - `#[serde(default, deserialize_with = "deserialize_request_column_widths")] pub request_column_widths: Option<Vec<Option<u16>>>`（默认 `None`）。
  - **容错反序列化与安全钳制设计**：
    - 使用整数逻辑像素 `u16` 存储单列覆盖宽度，从而 100% 保留 `AppSettings` 的 `Eq` 派生（避免 `f32` 不实现 `Eq` 破坏既有结构约束）。
    - 自定义 `deserialize_request_column_widths` 同时兼容 `null`、缺失字段、整数（如 `264`）、浮点数（如手动编辑的 `264.5` 四舍五入）与负数哨兵（如 `-1` 自动转为 `None`）；若反序列化数组全部为 `None` 或为空，自动折叠归一为 `None`。
    - 定义安全宽度边界常量 `pub const MIN_REQUEST_COL_WIDTH: u16 = 48` 与 `pub const MAX_REQUEST_COL_WIDTH: u16 = 1200`，提供纯函数 `sanitize_request_column_width(px: u16) -> u16`、`AppSettings::resolved_request_column_widths(&self, col_count: usize) -> Vec<f32>`（未自定义列返回 `-1.0` 哨兵，自定义列返回钳制后的 `f32`）以及 `AppSettings::update_request_column_widths(&mut self, live_widths: &[f32]) -> bool`（仅当存在 `>= 0.0` 的自定义列时编码为 `Some(Vec<Option<u16>>)`，全为 `-1.0` 时清回 `None`，并返回是否实际发生变化以避免冗余写盘）。
  - **拖拽写盘时机**：在 `requests.rs` 拖拽分隔条过程中，每帧仅更新内存 `app.table_column_widths` 以保持 `60fps` 丝滑响应；当拖拽释放（`was_resizing && !resize_still_pressed`）、双击分隔条、点击工具栏 `重置列宽`、执行命令面板 `重置请求列表列宽` 或点击设置抽屉 `重置窗口与列宽布局` 时，立即调用同步辅助方法一次性原子写入 `settings.json`。
- **备选方案对比**：
  - *直接在 `AppSettings` 中存储 `Vec<f32>`*：会导致 `AppSettings` 失去 `Eq` 派生，破坏既有 `settings.rs` 测试与类型契约，且默认状态下 `settings.json` 会充斥 `[-1.0, -1.0, ...]` 魔法数字；使用 `Option<Vec<Option<u16>>>` 既保持 `Eq` 又让未自定义状态在 JSON 中保持干净的 `null`。

### 2. `请求追踪` 零位移单行内嵌 `2px` 微条、绝对定位选中轨与原生行右键菜单

- **选择方案**：
  - **工作台工具栏（`requests.rs`）**：
    - 使用紧凑 `TelemetrySurface`（或带 `1px` 边框的 `surface_elevated` 工具条）替代原单行纯文本，左侧流式排布 `MetricPill`：`请求数`（筛选态下展示 `<filtered> / <total>`）、`累计 Token`、`命中率`、`预估费用` 以及当前排序指示胶囊；右侧排布 `ui.segmented(&mut density)`（`紧凑` / `舒适`）与 `重置列宽` 按钮（当 `app.has_custom_column_widths()` 为假时置为 `.disabled(true)`，点击后将全列恢复为 `-1.0` 并落盘 `None`）。在 `< 1160px` 窄窗口下自动隐藏右侧键盘提示文案，确保 `1024×680` 视口内工具栏零水平溢出。
  - **双密度几何与单行恒高不变量**：

| 密度模式 | `TraceRowWidget` 行垂直内边距 | `ui.list` 预估行高 | `Matched` 行形态 | `Variant` / `Mismatch` 行形态 | `1540×920` 默认 10 列总宽 |
| --- | --- | --- | --- | --- | --- |
| `紧凑` (`Compact`) | `pt(5.0)` / `pb(7.0)` | `30px` | 严格单行（恒定高度，`matched_h < variant_h`） | 双行（第 2 行 `↳ <responseModel>` / `异族返回`） | `1276px <= 1306px`（100% 零裁切） |
| `舒适` (`Comfortable`) | `pt(9.0)` / `pb(11.0)` | `38px` | 严格单行（较紧凑态更高，仍满足 `matched_h < variant_h`） | 双行（呼吸感更宽松） | `1276px <= 1306px`（100% 零裁切） |

  - **零高度影响的单元格内嵌 `2px` `MicroBar`**：
    - 在第 7 列 `缓存命中率`（当 `req.cache_hit_rate.is_some()`）与第 8 列 `输出(含思考)`（当 `req.raw.tokens.output_tokens > 0`）中，将 `2px` 高的比例微条放置于单元格容器内的 **绝对定位底边槽**（`Style::row().absolute().right(0).bottom(-4.0).w(56.0).h(2.0)`，刚好落入行的底部 `pb` 留白区，不参与 Flex 垂直高度撑开，也不遮挡上方文字像素）：
      - `缓存命中率` 微条：`ui.micro_bar(rate as f32, palette.cache_rate_color(req.cache_hit_rate), palette.surface_sunken).h(2.0).aria_label(format!("{} 缓存命中率", req.raw.event_id))`。
      - `输出(含思考)` 微条：计算可见输出占比与思考链占比（`think_frac = (thinking_tokens as f32 / output_tokens as f32).clamp(0.0, 1.0)`，`vis_frac = 1.0 - think_frac`），调用 `ui.micro_bar_segmented(...)` 以琥珀/主色绘制可见输出段、以紫色 `palette.thinking` 绘制思考段，并赋予每行唯一的 `.aria_label(format!("{} 输出构成", req.raw.event_id))`。
    - 该几何设计同时达成三项硬指标：（1）有无微条的 `Matched` 行高度差严格为 `0.0px`（满足 `< 1.5px` 断言）；（2）上方 `80` 文本矩形的紫色像素完全不受干扰；（3）每行 `Role::Meter` 名称以唯一 `event_id` 为前缀，杜绝 `cpui-test` 同名节点冲突并支持按 `event_id` 精确断言。
  - **零水平偏移的左侧星轨选中指示轨**：
    - 选中行通过 `Style::default().absolute().left(0).top(2).bottom(2).w(3).rounded_r(2).bg(palette.accent)` 在 `ROW_PAD_X`（`12px`）内侧绘制 `3px` 星轨强调色竖条，占用 `0.0px` Flex 水平宽度，保证全部 10 列与置顶表头保持 `0.00px` 像素级对齐。
  - **原生行右键取证菜单（`ui.context_menu(&row_resp)`）**：
    - 在 `ui.list(...).show(|ui, i| ...)` 内对每行 `row_resp` 挂载 `ui.context_menu(&row_resp)`：当检测到 `row_resp.secondary_clicked()` 时同步将该行设为选中行（不自动弹出详情抽屉），展开包含图标的中文 `ui.menu_item(...)` 菜单：
      1. `查看请求详情`：选中该行并打开 `"request-detail"` 抽屉。
      2. `仅看此会话`：设置 `filter.conversation_id = Some(req.raw.conversation_id.clone())` 并重建切片。
      3. `过滤父会话`：仅当 `req.raw.parent_cascade_id.is_some() || req.raw.root_cascade_id.is_some() || req.raw.scope == RequestScope::Subagent` 时渲染，调用 `app.filter_parent_session_of(req)`。
      4. `按此模型筛选`：设置 `filter.model = Some(req.raw.requested_model.clone())`（清空 `response_model`）并重建切片。
      5. 分隔线 `ui.menu_separator()` 后：`复制 Event ID`（写入剪贴板并弹出成功 Toast）与 `复制完整 JSON`（调用 `export_requests_json(&[req])` 写入剪贴板并弹出成功 Toast）。
    - 由于 `cpui` 的 `ContextMenu::children` 在菜单未打开时 `shown <= 0.0` 直接短路返回 `None`，对未激活的虚拟化可见行几乎零开销。
- **备选方案对比**：
  - *在单元格内使用普通垂直 `ui.column()` 堆叠文字与 `2px` 微条*：会导致仅含正值输出/命中率的 `Matched` 行比零输出/无命中率的 `Matched` 行高出 `4~6px`，存在破坏单行等高不变量的风险；绝对定位底边槽彻底消除了行高波动。

### 3. `TimingWaterfall` 原生组件与详情检查器取证升级、`[` / `]` 键盘步进

```mermaid
sequenceDiagram
    participant U as 用户 (指针 / 键盘 '[' ']')
    participant DS as detail_sheet.rs (ui.sheet "request-detail")
    participant TW as TimingWaterfall (components/timing_waterfall.rs)
    participant A as TokenTraceApp (state.rs)

    U->>DS: 打开请求详情检查器 (点击行 / Enter / 右键菜单)
    DS->>TW: ui.timing_waterfall(&req.raw.timing, &req.speed, palette)
    TW->>TW: compute_timing_waterfall() 计算 TTFT / Streaming / 其他开销比例与尾部刷出标记
    U->>TW: 指针悬停至瀑布条分段
    TW-->>U: 高亮命中阶段并弹出精确毫秒耗时 + 占比 % + 尾部刷出诊断浮层
    U->>DS: 按下 ']' (无文本输入聚焦且无更高层弹窗)
    DS->>A: app.step_selection(+1) (同步虚拟表格滚动位置与选中 event_id)
```

- **选择方案**：
  - **`TimingWaterfall` 组件（`crates/token-trace/src/components/timing_waterfall.rs`）**：
    - 遵循 `components/` 既有 `Widget` + `Element<'_, 'a, TimingWaterfall>` + `TimingWaterfallExt`（`self.with(|w| ...)`）模式，并在 `TokenUiExt` 中新增 `fn timing_waterfall(&mut self, timing: &TimingMetrics, speed: &SpeedMetrics, palette: &TokenPalette) -> Element<'_, 'a, TimingWaterfall>`。
    - 提炼纯函数模型 `compute_timing_waterfall(timing: &TimingMetrics, speed: &SpeedMetrics) -> Option<TimingWaterfallModel>` 与命中测试纯函数 `timing_waterfall_segment_at_x(local_x: f32, width: f32, model: &TimingWaterfallModel) -> Option<usize>`：
      - 当 `ttft_ms`、`streaming_ms` 与 `effective_duration_ms()` 全部为 `0` 或 `None` 时返回 `None`（绝不为无耗时请求渲染空白瀑布条）。
      - 以 `effective_total_ms = total_ms.max(ttft_ms + streaming_ms)` 为总跨度，按真实比例划分非零阶段分段：
        - **`首字等待 (TTFT)`**（当 `ttft_ms > 0`）：使用青色系 `palette.prism_cyan` 绘制首段。
        - **`流式生成 (Streaming)`**（当 `streaming_ms > 0`）：常规流式使用 `palette.accent`；当 `speed.buffered_tail == true` 时切换为高对比琥珀色 `palette.warning` 并在瀑布条末端叠加 **`尾部刷出`（`Buffered Tail Flush`）脉冲端帽标记**（双环琥珀锚点与末端高亮竖条）。
        - **`其他阶段 / 收尾开销`**（当 `total_ms > ttft_ms + streaming_ms` 且差值 `> 0`，或仅上报了 `total_ms`）：以柔和中性轨道色呈现剩余耗时。
      - 画布内部同时绘制顶部起点 `0 ms` 与终点总耗时标尺及紧凑阶段图例（全部在 `ui.canvas` 内完成绘制，不产生会干扰 `h.find(Role::Label, "首字延迟 (TTFT)")` 零值断言的额外 `Role::Label` 节点！）；悬停分段时高亮边框并通过 `ui.tooltip(&resp, ...)` 展示该阶段精确毫秒数、占总耗时百分比及尾部刷出说明；暴露 `Role::Image` 与默认 `aria_label("请求时延瀑布图")`，在 `motion == 0.0` 下单帧稳定零重绘。
  - **详情抽屉星轨卡片与上下文分类比例微条（`detail_sheet.rs`）**：
    - 将 6 张取证卡片统一升级为 `ui.telemetry_surface(palette)`（摘要卡片使用 `.prism_bar()`，其余卡片按语义配以 `prism_blue` / `prism_cyan` / `prism_violet` / `warning` / `prism_pink` 顶部导轨），**100% 原样保留所有既有中文标题、字段名与零值省略逻辑**。
    - 在 `上下文窗口占用 (Context Window)` 卡片中，将总占用率升级为 `ui.micro_bar(ratio as f32, bar_color, palette.surface_sunken).h(7.0).aria_label("上下文窗口总占用率")`；对每个 `cat.tokens > 0` 的非零分类行，在千分位数值左侧增设紧凑比例 `ui.micro_bar(cat_ratio, cat_color, palette.surface_sunken).w(52.0).h(4.0).aria_label(format!("{} 占用占比", cat.label))`（其中分母取 `cw.used_tokens.max(cat.tokens).max(1)`），零 Token 分类继续递归省略。
  - **`[` / `]` 键盘快速步进与 `ShortcutPill` 提示**：
    - 保持头部按钮无障碍名称严格为 `"上一条"` 与 `"下一条"`（确保 `h.click(Role::Button, "上一条")` / `"下一条"` 零回归），在其紧邻位置渲染紧凑 `ui.shortcut_pill_text("[", palette).compact(true)` 与 `ui.shortcut_pill_text("]", palette).compact(true)` 并为按钮补充中文 `.tooltip("上一条请求 ([)")` / `.tooltip("下一条请求 (])")`。
    - 在 `ui.sheet("request-detail").children(|ui| ...)` 作用域内（此时 `ui.in_modal == true`），当没有更高优先级弹窗（`command-palette`、`settings`、`harness-catalog`、`auto-update`）打开时，通过 `ui.shortcut_pressed(Shortcut::new('['))`（当 `can_prev`）与 `ui.shortcut_pressed(Shortcut::new(']'))`（当 `can_next`）触发 `step_delta = -1 / +1`。由于 `cpui` 的 `shortcut_pressed` 自动排除任何已声明 `KeySet::EDITING` 文本输入的按键占用，用户在任何输入框打字时按 `[` 或 `]` 绝不会误触发步进。
- **备选方案对比**：
  - *直接将按钮文本改为 `"上一条 ["` 和 `"下一条 ]"`*：会改变按钮的 AccessKit `Role::Button` 名称，导致既有 `h.click(Role::Button, "上一条")` 测试断裂；并排放置 `ShortcutPill` 既美观又保持 100% 向后兼容。

### 4. 25-Harness 即时检索、设置抽屉、更新弹窗与四大星轨雷达空状态

- **选择方案**：
  - **25-Harness 支持列表抽屉（`sidebar.rs`）**：
    - 在 `TokenTraceApp` 中新增 `pub harness_catalog_query: String`。
    - 顶部聚焦横幅升级为 `TelemetrySurface`（`.prism_bar()`）+ `StatusCapsule`（`已支持 1` 绿色圆点胶囊、`规划中 24` 中性胶囊及检测态 `本机已检测` 胶囊）。
    - 紧随其下放置 `ui.text_input(&mut app.harness_catalog_query).placeholder("搜索 Harness 名称、厂商、CLI 命令或默认路径...").icon(IconName::Search).clearable().w_fill().aria_label("搜索支持列表")`。由于 `ui.sheet("harness-catalog")` 在关闭状态下经 `inert_unless(open, ...)` 自动裁剪无障碍子树，抽屉关闭时主窗口仍只有全局筛选栏一个 `Role::TextInput`，完全兼容 `h.only(Role::TextInput)` 断言。
    - 编写纯函数 `harness_matches_catalog_query(desc: &HarnessDescriptor, query: &str) -> bool`，同时匹配 `display_name`、`slug`、`default_locations_hint`、分类中文名以及内置厂商/宿主检索词映射表（例如 `Anthropic`、`OpenAI`、`Google`、`VS Code`、`JetBrains`、`ByteDance`、`Alibaba`、`Moonshot`、`Block`、`Sourcegraph`、终端/扩展描述）。搜索词为空时完整渲染全部 25 项及精确分组标题 `"CLI 与终端 AI Harness (14)"`、`"AI IDE 与桌面客户端 (6)"`、`"IDE 扩展与插件 Harness (5)"`；非空时仅展示包含匹配项的分组与匹配计数，无匹配时展示空提示与一键 `清空搜索` 按钮。
  - **设置抽屉（`settings_sheet.rs`）**：
    - 全部 4 个分区（界面与单位偏好、软件更新、自定义扫描目录、本地增量索引缓存）及底部零侵入只读横幅统一迁移至 `TelemetrySurface` + `SectionHeader`。
    - 在第一分区新增 `请求列表密度`（`紧凑` / `舒适` 分段控件，双向绑定 `app.settings.request_table_density`）与 `重置窗口与列宽布局` 按钮（调用 `app.reset_window_and_column_layout()`：清空 `window_width = None`、`window_height = None`、`window_maximized = false`、`request_column_widths = None`，将内存 `table_column_widths` 重置为 `-1.0`，在桌面窗口模式下请求恢复 `1540×920` 工作区适配尺寸并原子持久化 `settings.json`），100% 保留所有既有标签与控件无障碍名称。
  - **软件更新确认弹窗（`update_dialog.rs`）**：
    - 将版本对比卡片（`.prism_bar()`）、只读/临时目录回退安装提示、实时下载进度面板（保留精确 `"已下载 X.XX MB / Y.YY MB (ZZ%)"` 文本与进度条）、`"正在校验 SHA-512 完整性并替换应用文件…"` 校验态与 `"更新失败"` 错误重试面板全部迁移至 `TelemetrySurface` + `StatusCapsule`，严格保持仅点击 `"下载并重启更新"` 后才发起 `.tgz` 下载的交互闭环。
  - **四大可执行空状态与加载态（`empty_states.rs`）**：
    - 提炼统一的居中星轨英雄容器辅助函数 `render_orbital_empty_hero(...)`（`TelemetrySurface` 宽 `480px`、`.prism_bar()` 或语义色导轨）与纯 Rust `Canvas` 星轨雷达图形绘制函数 `paint_orbital_radar_artwork(p, accent, palette)`（绘制三层同心星轨细环、十字测距刻度线、四色星轨棱镜轨道卫星节点与中心状态信标，全程静态确定性绘制，在 `motion == 0.0` 下零重绘），完整保留 4 大状态（及目录已检测但 0 条请求兜底态）的全部精确标题文本与主/次恢复按钮（`"正在索引本地遥测数据"`、`"未检测到 Google Antigravity 本地数据"` + `"配置自定义扫描目录"`、`"当前时间范围（...）暂无请求记录"` + `"切换至近 30 天"` / `"切换至全部时间"`、`"当前筛选条件无匹配请求"` + `"重置全部筛选"`）。

## Risks / Trade-offs

- **[Risk] `请求追踪` 每行挂载微条与 `ui.context_menu` 影响 `50,000` 行虚拟滚动帧率** → **Mitigation**：两项增强均严格运行在 `ui.list(row_count)` 仅针对视口内约 `25~35` 条可见行的 `.show(|ui, i| ...)` 闭包内；未打开右键菜单时 `ContextMenu::children` 直接短路，微条仅在单帧绘制 1~2 个圆角矩形，对 `50,000` 行总内存与帧耗时影响趋近于零，并通过既有 `50,000` 行压测（`< 120` 实例化行、`< 5s`）锁定。
- **[Risk] `舒适`（`Comfortable`）密度下 `ui.list` 预估行高若仍固定为 `30px` 可能导致快速滚动条比例轻微偏差** → **Mitigation**：根据当前生效的 `TableDensity` 动态传入 `.estimated_row_height(30)`（`Compact`）或 `.estimated_row_height(38)`（`Comfortable`）。
- **[Risk] 损坏或手改的 `settings.json` 中 `request_column_widths` 含有极端宽度导致布局错位或反序列化回退丢失其他设置** → **Mitigation**：使用容错自定义反序列化器并将每列有效覆盖宽度严格钳制在 `[48, 1200]` 逻辑像素区间，外层配合横向同步滚动兜底容器确保任何宽度组合均不裁切数据。
- **[Risk] `TimingWaterfall` 或空状态星轨雷达图在 `motion == 0.0` 无头测试下触发持续重绘** → **Mitigation**：绝不在 `TimingWaterfall` 与空状态 `Canvas` 中调用 `ui.request_repaint()`，所有动画过渡仅通过 `cpui` 原生零动画感知的 `ui.animate` 执行，并在单元测试与无头集成测试中显式断言 `!h.frame().repaint`。

## Migration Plan

1. **配置平滑升级**：旧版 `settings.json` 不含 `request_table_density` 与 `request_column_widths` 时，通过 `#[serde(default)]` 自动解析为 `TableDensity::Compact` 与 `None`（即沿用既有紧凑单行与默认 10 列零裁切宽度），不覆盖用户已保存的主题、单位、自定义目录、窗口尺寸或侧边栏折叠状态。
2. **回滚安全性**：本变更不触碰 SQLite / Protobuf 解析器与 `index-v1.bin` 缓存文件；若回滚变更，旧版二进制读取包含新字段的 `settings.json` 时同样通过 `serde` 默认忽略未知字段安全加载。
