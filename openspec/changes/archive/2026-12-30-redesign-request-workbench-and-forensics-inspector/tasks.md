# Tasks

## 1. 请求列表密度与列宽持久化配置及命令面板集成

- [x] 1.1 在 `crates/token-trace-engine/src/settings.rs` 与 `lib.rs` 中新增 `TableDensity`（`Compact` 默认 `"紧凑"` / `Comfortable` `"舒适"`）及 `AppSettings` 的 `request_table_density` 与 `request_column_widths: Option<Vec<Option<u16>>>` 字段（保留 `#[serde(default)]` 与 `Eq` 派生，实现容错反序列化、`[48..=1200]` 安全宽度钳制、`resolved_request_column_widths` 与 `update_request_column_widths`），并在 `crates/token-trace/src/{state,app,lib}.rs` 中接入初始列宽恢复、行密度切换、列宽重置、`reset_window_and_column_layout` 及 `harness_catalog_query` 状态，编写单元测试验证旧版 `settings.json` 向后兼容、异常宽度钳制与往返序列化（`cargo test -p token-trace-engine && cargo test -p token-trace --lib` 通过）。
- [x] 1.2 在 `crates/token-trace/src/components/command_palette.rs` 中注册 `表格密度：紧凑`、`表格密度：舒适` 与 `重置请求列表列宽` 命令（含 `PaletteAction` 分发与状态落盘），编写单元测试验证模糊检索命中与命令执行落盘（`cargo test -p token-trace --lib` 通过）。

## 2. 请求追踪工作台工具栏、单行内嵌微条与原生行右键菜单

- [x] 2.1 升级 `crates/token-trace/src/requests.rs` 顶部摘要条为星轨工作台工具栏（展示 `请求数`、`累计 Token`、`命中率`、`预估费用` / 当前排序 `MetricPill`，以及 `紧凑`/`舒适` 密度切换与 `重置列宽` 按钮，并在分隔条拖拽释放或双击 `Role::Splitter` 时同步落盘列宽），为选中行添加零水平占位的 `.absolute()` 左侧星轨强调色指示条，并在 `缓存命中率`（存在有效命中率时）与 `输出(含思考)`（`output_tokens > 0` 时按可见输出与紫色思考占比分段，携带每行唯一 `<event_id>` 前缀 `aria_label`）单元格底边绝对定位槽位内嵌 `2px` `MicroBar`，在 `crates/token-trace/tests/headless_ui.rs` 中新增并运行测试验证双密度下 `matched_h < variant_h`、单行恒高、`1540×920` 默认 10 列零裁切、紫色像素断言、密度/列宽重启恢复及 `50,000` 行 `< 120` 实例化行性能不变量（`cargo test -p token-trace --test headless_ui` 通过）。
- [x] 2.2 在 `crates/token-trace/src/requests.rs` 中使用 `cpui 0.4.3` 原生 `ui.context_menu(&row_resp)` 为请求行接入中文右键快捷取证菜单（`查看请求详情`、`仅看此会话`、存在父会话/子代理归属时按需显示的 `过滤父会话`、`按此模型筛选`、`复制 Event ID`、`复制完整 JSON`），并在 `crates/token-trace/tests/headless_ui.rs` 中使用 `secondary_click_at` 新增无头测试验证菜单打开、条件项显隐、筛选跳转、详情打开与剪贴板复制动作（`cargo test -p token-trace --test headless_ui` 通过）。

## 3. `TimingWaterfall` 时序瀑布组件与请求详情取证检查器升级

- [x] 3.1 创建 `crates/token-trace/src/components/timing_waterfall.rs` 并在 `components/mod.rs`（`TokenUiExt::timing_waterfall`）与 `lib.rs` 中导出，遵循 `cpui::Widget` + `Element::with` 规范实现按真实耗时比例渲染 `TTFT`（`首字等待`）与 `Streaming`（`流式生成`）并高亮琥珀色末端 `尾部刷出`（`Buffered Tail Flush`）标记的时序瀑布组件（导出纯函数布局计算与分段命中测试、悬停详情提示与 `Role::Image` 无障碍描述），编写组件单元测试验证浅色/深色渲染、全零耗时省略、悬停命中与 `motion == 0.0` 下零空闲重绘（`cargo test -p token-trace --lib` 通过）。
- [x] 3.2 升级 `crates/token-trace/src/detail_sheet.rs` 全部取证卡片至 `TelemetrySurface`、`SectionHeader` 与 `MicroBar`（在 `上下文窗口占用 (Context Window)` 中为总占用率及所有正值分类渲染比例 `MicroBar`，在 `时延与吞吐量诊断` 中嵌入 `TimingWaterfall`），在保留 `"上一条"` / `"下一条"` 精确按钮名称的同时并排添加 `[` / `]` `ShortcutPill` 提示与抽屉打开态下的 `[` / `]` 键盘无冲突步进，严格保留全部中文标签与零值字段/零分类/全零卡片省略规则，并在 `crates/token-trace/tests/headless_ui.rs` 中新增测试验证 `TimingWaterfall` 渲染与悬停浮层、上下文正值分类微条与零值省略以及 `[` / `]` 键盘步进（`cargo test -p token-trace --test headless_ui` 通过）。

## 4. 25-Harness 即时检索抽屉、设置抽屉、更新弹窗与四大星轨雷达空状态

- [x] 4.1 升级 `crates/token-trace/src/sidebar.rs` 中的 25-Harness 支持列表抽屉至 `TelemetrySurface` + `StatusCapsule`（`已支持 1` / `规划中 24`）并在顶部新增即时关键词过滤搜索框（`harness_matches_catalog_query` 实时匹配名称、厂商、CLI/IDE 宿主、路径与描述，搜索为空时完整展示 25 项及三大精确分组标题），同时升级 `crates/token-trace/src/settings_sheet.rs` 全部设置分区至 `TelemetrySurface` + `SectionHeader` 并新增 `请求列表密度` 切换与 `重置窗口与列宽布局` 按钮，在 `crates/token-trace/tests/headless_ui.rs` 中新增无头测试验证 25-Harness 实时过滤与清空恢复、设置面板密度联动与窗口/列宽一键重置（`cargo test -p token-trace --test headless_ui` 通过）。
- [x] 4.2 升级 `crates/token-trace/src/update_dialog.rs`（版本对比、下载进度、`SHA-512` 校验与失败重试面板迁移至 `TelemetrySurface` + `StatusCapsule`，严格维持显式点击 `"下载并重启更新"` 后才下载）与 `crates/token-trace/src/empty_states.rs`（4 大空状态及零请求目录兜底态统一迁移至带纯 Rust `Canvas` 星轨雷达同心环图形的居中 `TelemetrySurface` 英雄卡片，保留全部恢复按钮），在 `crates/token-trace/tests/headless_ui.rs` 中运行并扩展测试验证更新确认/重试闭环、四大空状态渲染与恢复动作、所有 `.icon_only()` 按钮非空中文 `.tooltip(...)` 及 `motion == 0.0` 零空闲重绘（`cargo test -p token-trace --test headless_ui` 通过）。

## 5. 全工作区集成门禁与零依赖变更验证

- [x] 5.1 执行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 以及 `git diff --exit-code Cargo.lock`，确认全工作区格式规范、零编译与 Clippy 告警、全部单元与无头 UI 集成测试 100% 通过且 `Cargo.lock` 零改动。
