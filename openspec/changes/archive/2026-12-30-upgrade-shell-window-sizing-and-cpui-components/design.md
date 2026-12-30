# Design

## Context

Token Trace 桌面端基于纯 CPU 即时模式框架 `cpui 0.4.3` 构建（参见 `proposal.md` 的动机与范围划分）。当前桌面外壳与列表布局存在以下需要通过架构级设计一并解决的耦合约束：

1. **窗口几何与持久化缺失**：`crates/token-trace/src/main.rs` 硬编码 `.size(1380, 880)` 与 `.min_size(1024, 680)`，`AppSettings`（`crates/token-trace-engine/src/settings.rs`）未记录窗口宽高、最大化状态或侧边栏折叠状态。
2. **水平像素预算赤字与缺乏横向滚动**：在 `1380px` 默认窗口下，固定侧边栏（`212px`）+ 外层边距与边框（`30px`）+ 行内边距与滚动条槽（`38px`）+ 9 个 `12px` 列间距（`108px`）共消耗 `388px`，仅剩 `992px` 分配给最小总宽达 `1038px` 的 10 个列，导致首屏即产生 `46px` 裁切赤字；同时 `ui.list` 具有 `clip: true` 而粘性表头未同步横向滚动，窗口收窄或手动拉宽列时表头与数据行会发生溢出或错位。
3. **窄视口顶栏与筛选栏挤压**：`topbar.rs` 筛选栏固定宽度控件累计约 `806px`，在 `1024×680` 最小窗口（工作区 `820px`）下将关键词搜索框挤压至约 `1px`；集成标题栏新增 `⌘K` 入口后，必须继续确保即使同时显示 `有新版本 vX.Y.Z` 胶囊，所有按钮在 `1024×680` 下仍满足 `x + w <= 1024.0`，且 `实时监听中` / `监听中` 状态胶囊在后台快照更新期间保持 `< 0.01px` 的水平位置与宽度零抖动。
4. **跨平台字体与视觉系统演进**：`theme.rs` 的 `build_app_fonts()` 仅声明了 Windows 字体，缺少 macOS 与 Linux 原生中英文及等宽字体回退；此外需要沉淀一套零外部依赖、完全契合 `cpui 0.4.3` `Widget`/`Element` 链式 API 的 **星轨精密遥测工作台（Orbital Telemetry Workbench）** 组件库，供当前外壳及后续 Change 2、Change 3 复用。

```mermaid
flowchart TB
    subgraph Shell["Token Trace 桌面应用外壳 (1540x920 默认 / 1024x680 最小)"]
        TB["集成标题栏 (topbar.rs): 品牌图标 + 标签页 + 命令面板触发器 + 更新胶囊 + 稳态监听胶囊 + 工具区"]
        subgraph Body["主工作区分栏"]
            SB["动画可折叠侧边栏 (sidebar.rs): 204px 展开态 <-> 56px 紧凑图标轨 (⌘B)"]
            subgraph Main["右侧遥测工作区"]
                FB["自适应全局筛选栏 (topbar.rs): 宽屏单行 / 中屏紧凑 / 窄屏双行 (>=140px 搜索框)"]
                WS["活动视图容器: 数据概览 (overview.rs) 或 请求追踪 10 列同步横向滚动虚拟表 (requests.rs)"]
            end
        end
        CP["全局命令面板模态框 (components/command_palette.rs): ⌘K / Ctrl+K 模糊检索与键盘直达"]
    end
    TB --> Body
    TB -.->|"点击触发或 ⌘K"| CP
    CP -.->|"分发命令动作"| Main
    CP -.->|"折叠切换"| SB
```

## Goals / Non-Goals

**Goals:**
- 建立安全的窗口尺寸生命周期（`1540×920` 默认值、边界清洗、运行时显示器 `work_area` 钳制、按需变更落盘），避免高频重绘帧产生磁盘写入。
- 在 `1540×920`（含展开态侧边栏）下实现 `请求追踪` 10 列完整可读零裁切，并在窄视口或列拉宽时实现粘性表头与 `50,000+` 行可变行高虚拟列表的像素级同步横向滚动。
- 落地“深空星轨遥测 / 瓷白实验室”双主题色彩体系、全平台字体栈以及 `crates/token-trace/src/components/` 原生 `cpui 0.4.3` 组件库。
- 实现平滑可折叠侧边栏、窄视口自适应全局筛选栏以及键盘优先的全局 `⌘K` 命令面板，同时 100% 保持既有 `headless_ui.rs` 全部测试与性能不变量。

**Non-Goals:**
- 不引入任何新增 Cargo 依赖，不修改 `Cargo.lock`。
- 不在本变更中重构 `overview.rs` 与 `charts.rs` 的图表内部交互（归属 Change 2），也不修改 `detail_sheet.rs`、`settings_sheet.rs`、`update_dialog.rs`、`empty_states.rs` 主体视觉及表格密度/列宽持久化（归属 Change 3）。

## Decisions

### 1. 窗口几何参数清洗、显示器工作区钳制与按需持久化机制

- **选择方案**：
  - 在 `token-trace-engine::settings` 中导出常量 `DEFAULT_WINDOW_WIDTH: u32 = 1540`、`DEFAULT_WINDOW_HEIGHT: u32 = 920`、`MIN_WINDOW_WIDTH: u32 = 1024`、`MIN_WINDOW_HEIGHT: u32 = 680`、`MAX_WINDOW_WIDTH: u32 = 7680`、`MAX_WINDOW_HEIGHT: u32 = 4320`。
  - 在 `AppSettings`（已标注类级 `#[serde(default)]`）中新增：
    - `pub window_width: Option<u32>`（默认 `None`，解析时回退至 `1540`）
    - `pub window_height: Option<u32>`（默认 `None`，解析时回退至 `920`）
    - `pub window_maximized: bool`（默认 `false`）
    - `pub sidebar_collapsed: bool`（默认 `false`）
  - 提供纯函数 `AppSettings::resolved_window_size(&self, work_area: Option<(f32, f32)>) -> (u32, u32)`：先将保存的宽高清洗至 `[1024..=7680]` 与 `[680..=4320]`（非法或缺失时取 `1540×920`）；若已知显示器 `work_area`，再将宽高上限钳制至 `(work_area.w.floor() as u32).max(1024)` 与 `(work_area.h.floor() as u32).max(680)`。
  - **启动与运行时同步**：`main.rs` 启动时使用 `app.settings.resolved_window_size(None)` 配置 `Options::size(w, h).min_size(1024, 680).maximized(app.settings.window_maximized)`。进入首帧 `App::ui` 后，若 `self.live_engine_enabled` 且 `!self.initial_work_area_clamped`，读取 `ui.window_monitor()` 的 `work_area`：若当前未最大化且窗口超出小屏幕（如 `1440×900` 笔记本）的 `work_area`，调用一次 `ui.set_window_size(clamped_w, clamped_h)` 自动贴合工作区。
  - **变更去抖与按需落盘**：在 `TokenTraceApp` 中维护内存态观察值 `last_observed_window_geom: Option<(u32, u32, bool)>` 与轻量稳定帧计数/时间戳（仅在 `live_engine_enabled` 桌面模式下启用，或通过显式方法触发）。当 `ui.window_maximized()` 为 `true` 时，仅更新 `window_maximized = true` 而**保留**最大化前的常规 `window_width` / `window_height`（确保取消最大化后仍能恢复用户上次的常规窗口大小）；仅当归一化后的 `(width, height, maximized)` 与 `self.settings` 中已保存值不同且拖拽调整稳定后才调用 `persist_settings()`，保证常规空闲/悬停帧零磁盘 I/O。
- **备选方案对比**：
  - *每帧无条件写盘*：拖拽窗口边缘期间会产生数百次原子临时文件写入与重命名，造成卡顿与磁盘磨损，故排除。
  - *仅在进程退出时写盘*：`cpui::App::close_requested` 在系统注销或强制关闭时未必触发，且无 `Ui` 句柄读取最新 `window_size()`；采用“内存中捕获稳定变更后按需落盘”既零冗余写入又具备崩溃安全性。

### 2. `请求追踪` 10 列像素预算重平衡与表头/虚拟行同步横向滚动架构

- **选择方案**：
  - **10 列宽度与间距重平衡**：将 `COL_GAP` 从 `12.0` 精炼为 `10.0`（拖拽分割条 `RESIZE_HANDLE_W = 7.0`、`RESIZE_HANDLE_PAST = 8.5` 居中对齐于 `10px` 间隙），重新分配各列默认宽度与最小宽度如下表：

| 列序号 | 列标题 (`aria_title`) | 对齐 | 原默认宽 / 最小宽 | 新默认宽 / 最小宽 | 设计依据 |
| --- | --- | --- | --- | --- | --- |
| 0 | `时间` | `Start` | `96px` / `48px` | `96px` / `48px` | 完整容纳 `06-15 16:25:00` 等宽时间戳 |
| 1 | `会话` | `Start` | `FILL` / `140px` | `FILL` / `188px` | 容纳 `子代理:research` 徽章后仍能清晰展示长中文标题（在 `1540px` 展开侧边栏下实际获配 `218px`，折叠侧边栏下获配 `366px`） |
| 2 | `模型` | `Start` | `188px` / `48px` | `204px` / `48px` | 从容展示 `Gemini Neon (XHigh)` + `App`/`CLI` 徽章 + `⇄` 路由切换标记 |
| 3 | `状态` | `Start` | `72px` / `48px` | `72px` / `48px` | 容纳状态胶囊与 `↻N` 重试徽章 |
| 4 | `速度 / TTFT` | `End` | `116px` / `48px` | `148px` / `48px` | 彻底消除 `142.8 tok/s [尾] · 1.95s` 尾部脉冲+首字延迟组合截断 |
| 5 | `未缓存输入` | `End` | `80px` / `48px` | `80px` / `48px` | 紧凑/中文单位数值右对齐清晰 |
| 6 | `缓存读取` | `End` | `74px` / `48px` | `74px` / `48px` | 绿色缓存命中数值右对齐 |
| 7 | `缓存命中率` | `End` | `108px` / `48px` | `114px` / `48px` | 完整容纳 `缓存清空` / `缓存骤降` 异常徽章 + 百分比 |
| 8 | `输出(含思考)` | `End` | `96px` / `48px` | `96px` / `48px` | 保持紫色 `含思考` 表头与 `<输出>/<思考>` 双段对齐 |
| 9 | `预估费用` | `End` | `68px` / `48px` | `76px` / `48px` | 右对齐 `$128.45` 留出充足安全边距，永不贴边裁切 |

  - **像素预算验证（`1540×920` 默认窗口 + `204px` 展开态侧边栏）**：
    - 右侧工作区宽度：`1540 - 204 = 1336px`；扣除 `requests.rs` 外层 `.px(14)`（`28px`）与表格容器 `1px` 左右边框（`2px`），表格内视口宽度 `available_table_w = 1306px`。
    - 表格非列固定开销：行左右内边距 `2 * ROW_PAD_X`（`24px`）+ 垂直滚动条预留槽 `SCROLLBAR_GUTTER`（`14px`）+ 9 个列间距 `9 * 10px`（`90px`）= `128px`。
    - 10 列最小总需求：9 个固定列之和（`96 + 204 + 72 + 148 + 80 + 74 + 114 + 96 + 76 = 960px`）+ `会话` 最小宽（`188px`）= `1148px`；加上 `128px` 固定开销后 `required_table_w = 1276px <= 1306px`，净余 `+30px` 全部赋予 `会话` `FILL` 列（实得 `218px`），**首屏零溢出、零裁切、无横向滚动条干扰**。
  - **表头与虚拟行同步横向滚动容器**：
    - 在表格边框容器内，通过 `let viewport_w = ui.available_width();` 动态读取当前表格可用视口宽度，并计算当前列宽配置（含用户手动拖拽后的 `table_column_widths`）所需的最小内容总宽 `required_content_w`（各列有效最小/固定宽度之和 + `2 * ROW_PAD_X + SCROLLBAR_GUTTER + 9 * COL_GAP`），令 `content_w = viewport_w.max(required_content_w)`。
    - 使用 `ui.scroll().flex_row().fill()` 包裹一个 `.w(content_w).h_fill().gap(0)` 的纵向列容器，该纵向容器内部依次放置 **粘性 10 列表头行**、**1px 分割线** 与 **`ui.list(row_count).estimated_row_height(30).h_fill().scrollbar_gutter()`**。
    - 当 `viewport_w >= required_content_w`（如 `1540×920`）时，`content_w == viewport_w`，外层横向 `scroll` 不产生溢出、不显示横向滚动条；当 `viewport_w < required_content_w`（如 `1024×680` 最小窗口或用户将某列拉宽至 `400px`）时，外层横向 `scroll` 统一承载 `content_w` 宽度，横向滚轮、触控板双指横滑或拖动底部横向滚动条时，粘性表头与下方 `ui.list` 虚拟行以同一父级滚动偏移实现 **100% 像素级同步平移**，而 `ui.list` 在垂直方向依旧仅构建可见行，保持 `50,000+` 行毫秒级渲染。
- **备选方案对比**：
  - *改用内置 `cpui::Table`*：`cpui::Table` 仅支持固定行高 `RowHeight::Fixed`（见 `cpui/src/ui/table.rs:733`），无法满足 `Matched` 单行紧凑与 `Variant`/`Mismatch` 双行展开的可变行高规格不变量，故排除。
  - *分别为表头和列表维护两个独立横向 Scroll 并手动同步 `scroll_offset_x`*：`cpui::List` 的 `sideways` 字段为 crate 内部私有（`pub(crate)`），无法从外部开启 `ui.list` 自身横向滚动；采用外层 `ui.scroll().flex_row().fill()` 包裹定宽内层纵向容器是完全基于 `cpui 0.4.3` 公开 API 且零帧延迟同步的最优方案。

### 3. 星轨遥测设计系统（`theme.rs`）与跨平台字体栈

- **选择方案**：
  - **色彩令牌分层演进（`TokenPalette`）**：保留全部既有字段名以零破坏兼容 `overview.rs`、`charts.rs`、`detail_sheet.rs` 等模块，并新增星轨遥测分层与棱镜品牌令牌：
    - `surface_sunken: Color`（下沉底槽/代码块/筛选条底色）、`surface_hover: Color`（卡片与列表悬停提亮面）、`border_strong: Color`（高对比强调描边）、`header_bg: Color`（标题栏微层背景）。
    - 星轨四色棱镜令牌（源自应用图标品牌色）：`prism_cyan`（`#009FFA`）、`prism_blue`（`#3E60F8`）、`prism_violet`（`#8963EF`）、`prism_pink`（`#F58DCA`），用于卡片顶部微光导轨、命令面板高亮及状态胶囊点缀。
    - 严格维持不变量：`build_cpui_theme(ResolvedTheme::Light).background == TokenPalette::light().window_bg`、`build_cpui_theme(ResolvedTheme::Dark).background == TokenPalette::dark().window_bg`，并在 `App::ui` 的 `pending_theme_sync` 中继续保留 `ui.theme().motion`（确保 `cpui-test` 下 `motion == 0.0` 零动画抖动）。
  - **全平台字体栈（`build_app_fonts()`）**：
    - `fonts.cjk_language = Some("zh-CN".into())`。
    - `fonts.ui` 按平台优雅降级串联：`SF Pro Text`、`PingFang SC`（macOS）→ `Segoe UI Variable Text`、`Segoe UI`、`Microsoft YaHei UI`、`Microsoft YaHei`（Windows）→ `Inter`、`Noto Sans CJK SC`、`Source Han Sans SC`（Linux）。
    - `fonts.mono` 串联等宽数字与中文回退：`JetBrains Mono`、`SF Mono`、`Menlo`、`Cascadia Mono`、`Consolas`、`DejaVu Sans Mono`，并附带 `PingFang SC`、`Microsoft YaHei UI`、`Noto Sans CJK SC` 中文回退及 `FontFeature::on(*b"zero")` 斜线零特性。
- **备选方案对比**：
  - *按 `#[cfg(target_os = ...)]` 条件编译隔离字体列表*：统一有序声明跨平台字体名列表既零条件编译分叉，又能让用户在任意系统安装 `JetBrains Mono` 或 `Inter` 时自动获益，并在单元测试中断言全平台核心字体家族均已注册。

### 4. `cpui 0.4.3` 原生风格自定义组件库（`crates/token-trace/src/components/`）

- **选择方案**：
  - 创建 `crates/token-trace/src/components/mod.rs` 及职责单一的子模块，严格遵循 `cpui 0.4.3` 两类原生组件约定：
    1. **叶子/交互型组件（`Widget` + `Element` 扩展 trait + `TokenUiExt`）**：实现 `cpui::Widget`（`fn show(self, ui: &mut Ui<'_>) -> Response`），通过 `ui.add(widget)` 返回 `Element<'u, 'a, W>`，并在 `Element<'_, '_, W>` 上通过 `self.with(|w| ...)` 提供链式配置方法，天然继承 `.tooltip(...)`、`.disabled(...)`、`.aria_label(...)`、`.aria_role(...)`、`.clicked()`、`.response()`。
    2. **复合容器型组件（`#[must_use]` Builder）**：借用 `&'u mut Ui<'a>`，通过 `.children(|ui| ...)` 闭合布局节点。

| 子模块路径 | 核心类型与入口 | 组件形态 | 职责与无障碍契约 |
| --- | --- | --- | --- |
| `components/surface.rs` | `TelemetrySurface<'u, 'a>` / `ui.telemetry_surface(palette)` | `#[must_use]` 容器 Builder | 带分层背景、细边框、圆角、可选顶部 2px 星轨棱镜强调色带（`.accent_bar(color)`）及悬停微高亮的遥测卡片容器 |
| `components/header.rs` | `SectionHeader<'u, 'a>` / `ui.section_header(title, palette)` | `#[must_use]` 容器 Builder | 统一区块标题栏：支持前置图标、主标题、副标题/计数胶囊以及右侧操作插槽（`.actions(\|ui\| ...)`） |
| `components/capsule.rs` | `StatusCapsule`、`MetricPill` | `Widget` + `Element` 链式修饰 | 语义状态胶囊（可选圆点指示器、等宽数字、语义色调）与紧凑指标胶囊，显式描述 `Role::Label` 或交互态 `Role::Button` + `CursorIcon::Pointer` |
| `components/micro_bar.rs` | `MicroBar` | `Widget` + `Element` 链式修饰 | 基于 `ui.canvas` 绘制的比例微型计量条（支持单段或多段占比填充、轨道底色、圆角），设置 `Role::Meter` 与 `.aria_value(...)` |
| `components/shortcut_pill.rs` | `ShortcutPill` | `Widget` + `Element` 链式修饰 | 跨平台快捷键徽章（封装平台符号格式：macOS 显示 `⌘K`/`⌘B`，Windows/Linux 显示 `Ctrl+K`/`Ctrl+B`），与标题栏触发器及命令面板列表复用 |
| `components/command_palette.rs` | `CommandPalette`、`PaletteCommand`、`PaletteAction` | 模态交互组件 (`ui.dialog("command-palette")`) | 全局命令面板：实时大小写不敏感子串/首字母模糊匹配、分类分组、`↑`/`↓`/`Enter`/`Esc` 纯键盘闭环导航与即时动作分发 |

- **备选方案对比**：
  - *散装自由函数 `fn draw_xxx(ui, ...)`*：无法链式挂载 `.tooltip()`、`.aria_label()`、`.disabled()`，与 `cpui 0.4.3` 原生代码风格割裂；遵循 `Widget` + `Element::with` 范式可保持 100% 原生手感并为 Change 2 / Change 3 提供坚实底座。

### 5. 桌面外壳升级：标题栏、动画可折叠侧边栏、自适应筛选栏与全局命令面板

```mermaid
sequenceDiagram
    participant U as 用户键盘 / 指针
    participant A as App::ui (app.rs)
    participant T as 顶栏与筛选栏 (topbar.rs)
    participant S as 可折叠侧边栏 (sidebar.rs)
    participant P as 命令面板 (command_palette.rs)
    participant ST as AppSettings (settings.json)

    U->>A: 按下 ⌘B / Ctrl+B 或点击侧边栏折叠按钮
    A->>S: toggle_sidebar_collapsed()
    S->>ST: 更新 sidebar_collapsed 并原子持久化
    S->>S: ui.animate("sidebar-collapse") 平滑过渡 204px <-> 56px

    U->>A: 按下 ⌘K / Ctrl+K 或点击标题栏命令按钮
    A->>P: ui.open_dialog("command-palette") 并自动聚焦搜索框
    U->>P: 输入模糊关键词 + ↑/↓ 选择 + Enter 执行
    P->>A: 返回选中 PaletteAction 并关闭对话框
    A->>T: 切换标签页 / 时间范围 / 模型 / 主题 / 单位 / 打开抽屉
```

- **集成标题栏与 `1024×680` 严格边界保证（`topbar.rs`）**：
  - 保留全部既有控件与无障碍标识：`24×24` `Token Trace` 品牌图像、`v<CARGO_PKG_VERSION>` 徽章、`数据概览` / `请求追踪` `Tabs`、更新提示胶囊（`有新版本 vX.Y.Z`）、稳态实时监听胶囊（`实时监听中` / `监听中` / `索引中...` / `索引中 X/Y`）、`刷新`、`导出 CSV`/`CSV`、`导出 JSON`/`JSON`、`K/M` | `万/亿` 单位切换、三态主题按钮（`跟随系统` / `浅色` / `深色`）与 `设置`。
  - 在主标签页右侧（或工具区前缘）加入紧凑的命令面板触发按钮：宽屏显示 `命令` + 快捷键提示（约 `78px`），紧凑宽度（`usable_w < 1180.0`）切换为 `.icon_only()` 搜索/命令图标按钮（`~30px`）并附带必填中文 `.tooltip("打开全局命令面板 (⌘K / Ctrl+K)")` 与 `.aria_label("命令面板")`。
  - **像素防溢出阈值**：当 `available_update.is_some()` 且 `usable_w < 1060.0` 时隐藏实时监听胶囊（无更新胶囊时在 `1080px` 与 `1024px` 仍正常展示 `监听中`）；当原生系统标题栏按钮占用导致 `usable_w < 960.0` 时，`刷新`、`CSV`、`JSON` 自动降级为带中文 `.tooltip(...)` 的 `.icon_only()` 按钮，确保在任何平台 `1024×680` + 更新胶囊同时出现时，`有新版本 vX.Y.Z`、主题按钮与 `设置` 按钮均严格满足 `x + w <= 1024.0`。
- **动画可折叠侧边栏（`sidebar.rs`）**：
  - 展开宽度 `SIDEBAR_EXPANDED_W = 204.0`，折叠紧凑图标轨宽度 `SIDEBAR_COLLAPSED_W = 56.0`，通过 `let t = ui.animate("sidebar-collapse", if app.settings.sidebar_collapsed { 0.0 } else { 1.0 });` 插值当前宽度（`cpui-test` 下 `motion == 0.0` 立即到位，零多余重绘）。
  - 顶部放置折叠/展开图标按钮（`.icon_only()`，展开态 `.tooltip("收起侧边栏 (⌘B / Ctrl+B)")`，折叠态 `.tooltip("展开侧边栏 (⌘B / Ctrl+B)")`）。
  - 折叠态（`t < 0.45`）下，`全部 Harness`、已检测的 `Google Antigravity`（及 `Desktop`/`CLI` 子源）与底部 `支持列表 (1 / 25)` 均渲染为居中紧凑图标按钮/导航项，全部配备包含请求计数与名称的中文 `.tooltip(...)` 与 `.aria_label(...)`，点击交互与展开态完全一致。
- **自适应全局筛选栏（`topbar.rs`）**：
  - 利用 `let avail_w = ui.available_width();` 划分为三档响应式布局：
    - **宽屏单行（`avail_w >= 1040.0`）**：时间分段 + 范围下拉（`120px`）+ 模型组合框（`196px`）+ 项目组合框（`180px`）+ 搜索框 `Sizing::FILL`（实得 `>= 240px`）。
    - **中屏紧凑单行（`860.0 <= avail_w < 1040.0`）**：时间分段 + 范围下拉（`106px`）+ 模型组合框（`148px`）+ 项目组合框（`138px`）+ 搜索框 `Sizing::FILL`（实得 `>= 150px`）。
    - **窄屏双行（`avail_w < 860.0`，含 `1024×680` 展开侧边栏下的 `788px`）**：第一行放置时间范围分段控件与范围下拉框（及存在活跃筛选时的快捷 `重置筛选` 按钮）；第二行放置模型组合框（`172px`）、项目组合框（`164px`）与搜索框 `Sizing::FILL`（实得 `~436px >> 140px`）。
- **全局命令面板与快捷键体系（`app.rs` + `components/command_palette.rs`）**：
  - **全局快捷键**：
    - `Shortcut::command('k')`：开关 `"command-palette"` 模态框（重置搜索词与高亮行索引为 `0`）。
    - `Shortcut::command('b')`：切换侧边栏折叠状态并持久化。
    - `Shortcut::command('1')` / `Shortcut::command('2')`：无论焦点位置直接切换至 `数据概览` / `请求追踪`。
    - `Shortcut::new('1')` / `Shortcut::new('2')`：利用 `cpui` 的 `ui.shortcut_pressed(...)`（当 `TextInput` / `Combobox` 聚焦声明 `KeySet::EDITING` 或模态弹窗打开时自动被 `shortcut_claimed` 屏蔽），仅在无文本输入焦点且无模态遮罩时切换至 `数据概览` / `请求追踪`。
  - **命令面板键盘闭环**：在 `ui.dialog("command-palette")` 内部，按照 `cpui 0.4.3` `Ui::take_key` 范式在声明 `ui.text_input` **之前** 捕获 `ui.take_key(Key::Down)`、`ui.take_key(Key::Up)` 与 `ui.take_key(Key::Enter)`，并通过 `ui.focus_on_open(&input_resp)` 在打开首帧自动聚焦搜索框；内置命令覆盖：视图导航（`数据概览`、`请求追踪`、折叠/展开侧边栏）、全部 6 个时间范围预设、全部 7 个范围过滤、当前快照动态模型与项目快捷过滤、`重置全部筛选`、外观主题切换、数字单位切换（`K/M` / `万/亿`）、增量刷新、导出 CSV / JSON（触发保存对话框）以及打开 `设置` 与 `支持列表 (1 / 25)`。

## Risks / Trade-offs

- **[Risk] 默认窗口尺寸从 `1380×880` 提升至 `1540×920` 在 `1366×768` 或 `1440×900` 笔记本屏幕上可能超出可用工作区** → **Mitigation**：启动首帧即通过 `ui.window_monitor()` 检查 `monitor.work_area`，自动将未最大化窗口钳制至 `[1024..=work_area.w]` 与 `[680..=work_area.h]`，既保证大屏零裁切，又在小屏笔记本上完整落在任务栏/菜单栏/Dock 之外。
- **[Risk] 外层横向 `ui.scroll().flex_row()` 包裹 `ui.list` 若未正确传递高度约束，可能导致虚拟列表退化为全量构建 `50,000` 行** → **Mitigation**：内层表格列容器显式声明 `.w(content_w).h_fill()`，`ui.list` 保持 `.h_fill()`，使 `cull_window` 精确读取屏幕视口高度裁剪行区间；通过 `headless_ui.rs` 中的 `50,000` 行压力测试（断言 `< 5s` 实际毫秒级完成）强制校验虚拟化未退化。
- **[Risk] 标题栏在 `1024×680` 下新增命令面板触发器后挤压既有控件导致溢出 `1024px`** → **Mitigation**：采用分段紧凑策略（`< 1180px` 命令按钮转 `.icon_only()`，`< 1060px` 且存在更新胶囊时收起监听胶囊，`< 960px` 工具按钮转 `.icon_only()`），并在 `1024×680` 无头测试中同时开启 `UpdateUiState::Available` 严格断言所有按钮 `x + w <= 1024.0`。
- **[Risk] `.icon_only()` 按钮遗漏 `.tooltip(...)` 会在 `cpui 0.4.3` debug 构建中触发断言崩溃** → **Mitigation**：所有折叠态侧边栏图标按钮与窄屏标题栏图标按钮强制成对编写中文 `.tooltip(...)` 与 `.aria_label(...)`，并在 debug 模式的 `cargo test` 无头测试中覆盖 `1024×680` 与侧边栏折叠态渲染。

## Migration Plan

1. **配置兼容迁移**：`AppSettings` 新增字段全部带 `#[serde(default)]` 默认值（`None` / `false`），旧版 `settings.json` 无需任何迁移脚本即可无损加载，既有 `theme`、`unit_mode`、`custom_scan_paths`、`default_time_range`、`last_active_tab`、`auto_check_updates` 100% 保留。
2. **渐进交付与回滚**：本变更为纯客户端本地 UI 与设置结构扩展，不涉及 SQLite 索引缓存格式（`index-v1.bin`）变更；若需回滚，旧版本读取包含新增字段的 `settings.json` 时 `serde` 默认忽略未知字段，具备双向配置容错性。
