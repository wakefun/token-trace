# Tasks

## 1. 窗口几何配置、工作区钳制与按需持久化

- [x] 1.1 在 `crates/token-trace-engine/src/settings.rs`（及 `lib.rs` 重导出）中新增 `DEFAULT_WINDOW_WIDTH`（`1540`）、`DEFAULT_WINDOW_HEIGHT`（`920`）、`MIN_WINDOW_WIDTH`（`1024`）、`MIN_WINDOW_HEIGHT`（`680`）常量与 `AppSettings` 向后兼容字段（`window_width: Option<u32>`、`window_height: Option<u32>`、`window_maximized: bool`、`sidebar_collapsed: bool`）及 `resolved_window_size` 边界清洗/显示器工作区钳制辅助方法，并在 `settings.rs` 单元测试中验证旧版 `settings.json` 兼容反序列化、越界清洗与完整往返持久化（`cargo test -p token-trace-engine` 通过）。
- [x] 1.2 更新 `crates/token-trace/src/main.rs`、`state.rs` 与 `app.rs`，在启动时应用 `1540×920` 默认或已保存的窗口宽高与最大化状态，在运行时首帧按 `ui.window_monitor()` 的 `work_area` 执行越界安全钳制，并实现窗口尺寸/最大化变更去抖按需落盘（最大化时保留常规宽高、无变化帧零磁盘写入），通过新增状态单元测试验证变更检测仅在几何状态实际变化时写入 `settings.json`（`cargo test -p token-trace --lib` 通过）。

## 2. 星轨遥测设计系统与 `cpui 0.4.3` 自定义组件库

- [x] 2.1 升级 `crates/token-trace/src/theme.rs` 中的 `TokenPalette`（新增深空星轨深色与瓷白实验室浅色分层表面令牌 `surface_sunken`/`surface_hover`/`border_strong`/`header_bg` 及星轨四色棱镜强调色 `prism_cyan`/`prism_blue`/`prism_violet`/`prism_pink`）与 `build_app_fonts()` 全平台字体栈（覆盖 macOS `SF Pro Text`/`PingFang SC`/`SF Mono`/`Menlo`、Windows `Segoe UI Variable Text`/`Microsoft YaHei UI`/`Cascadia Mono`/`Consolas`、Linux `Inter`/`Noto Sans CJK SC`/`JetBrains Mono`/`DejaVu Sans Mono`），并通过单元测试验证双主题背景一致性不变量与三平台核心字体注册（`cargo test -p token-trace --lib` 通过）。
- [x] 2.2 创建 `crates/token-trace/src/components/` 模块树（`mod.rs`、`surface.rs`、`header.rs`、`capsule.rs`、`micro_bar.rs`、`shortcut_pill.rs`）并在 `lib.rs` 中注册，按 `cpui 0.4.3` `Widget`/`Element::with` 链式修饰符与 `#[must_use]` 容器构建器规范实现 `TelemetrySurface`、`SectionHeader`、`StatusCapsule`、`MetricPill`、`MicroBar`、`ShortcutPill` 及 `TokenUiExt`（包含 AccessKit 无障碍角色/标签与 `CursorIcon::Pointer`），编写组件无头渲染与 `motion == 0.0` 零重绘测试并确认 `cargo test -p token-trace` 通过。

## 3. 桌面应用外壳升级（精细化标题栏、可折叠侧边栏、自适应筛选栏与全局命令面板）

- [x] 3.1 创建 `crates/token-trace/src/components/command_palette.rs` 实现基于 `ui.dialog("command-palette")`、`ui.focus_on_open` 与 `ui.take_key` 的全局命令面板（覆盖视图切页、侧边栏折叠、时间范围与范围筛选、动态模型/项目过滤、重置筛选、主题/单位切换、增量刷新、导出 CSV/JSON 及打开设置/支持列表的实时中文模糊检索与 `↑`/`↓`/`Enter`/`Esc` 键盘闭环），并在 `app.rs` 中接入 `⌘K`/`Ctrl+K`、`⌘B`/`Ctrl+B`、`⌘1`/`⌘2` 及非输入焦点下的 `1`/`2` 快捷键，通过无头测试验证模糊过滤执行与文本输入框聚焦时按 `1`/`2` 不误切标签页（`cargo test -p token-trace --test headless_ui` 通过）。
- [x] 3.2 升级 `crates/token-trace/src/sidebar.rs` 支持展开态（`204px`）与紧凑图标轨（`56px`）之间的 `ui.animate` 平滑折叠/展开动画、顶部折叠切换按钮与折叠态导航项/支持列表按钮的必填中文 `.tooltip(...)` 及 `.aria_label(...)`，同步持久化 `sidebar_collapsed` 至 `settings.json`，并在 `headless_ui.rs` 中新增折叠/展开切换、重启恢复与折叠态点击导航/打开 `支持列表 (1 / 25)` 的测试验证。
- [x] 3.3 升级 `crates/token-trace/src/topbar.rs` 的集成标题栏（加入紧凑命令面板触发入口与窄视口分段降级）和基于 `ui.available_width()` 的三档自适应全局筛选栏，在 `headless_ui.rs` 中验证 `1024×680` 最小窗口下同时显示 `有新版本 v0.2.0` 时所有标题栏按钮满足 `x + w <= 1024.0`、后台更新时 `实时监听中`/`监听中` 胶囊水平位置与宽度抖动 `< 0.01px`，以及 `1024×680` 下筛选栏关键词搜索框宽度 `>= 140px` 且可正常聚焦输入。

## 4. `请求追踪` 10 列零裁切布局与同步横向滚动兜底

- [x] 4.1 重平衡 `crates/token-trace/src/requests.rs` 的 10 列默认宽度、最小宽度与 `10px` 列间距（`会话` `FILL`/`min_w 188px`、`模型` `204px`、`速度 / TTFT` `148px`、`缓存命中率` `114px`、`预估费用` `76px`），并使用外层 `ui.scroll().flex_row().fill()` 包裹定宽内层纵向容器（粘性 10 列表头 + 分割线 + `ui.list` 可变行高虚拟列表）实现窄视口或拉宽列时的像素级同步横向滚动，同时更新 `headless_ui.rs` 默认测试视口至 `1540×920` 并新增测试验证：（a）`1540×920` 展开侧边栏下全部 10 列右边界完整落在视口内零裁切且 `[尾] · <ttft>` 不截断；（b）`1024×680` 或拖拽加宽列后横向滚动时表头与虚拟行严格对齐且 `预估费用` 列可滚入点击排序；（c）`50,000` 行虚拟滚动渲染耗时仍 `< 5s`。

## 5. 全工作区回归与构建门禁校验

- [x] 5.1 运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 以及 `git diff --exit-code Cargo.lock`，确认零编译告警、全部单元与无头 UI 测试 100% 通过且 `Cargo.lock` 未发生任何改动。
