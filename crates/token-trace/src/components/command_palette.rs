use chrono::Local;
use cpui::accesskit::Role;
use cpui::{CursorIcon, FileDialog, Gradient, IconName, Key, Response, Shortcut, Ui, Widget};
use token_trace_core::{ScopeFilter, TimeRangePreset, UnitMode};
use token_trace_engine::{TableDensity, ThemeMode};

use crate::components::{ShortcutPillExt, TokenUiExt, format_shortcut_label};
use crate::state::{ActionNotice, ActiveTab, TokenTraceApp};
use crate::theme::TokenPalette;

/// Dialog identifier for the global Command Palette (`⌘K` / `Ctrl+K`).
pub const COMMAND_PALETTE_DIALOG_ID: &str = "command-palette";

/// Executable action dispatched when a user selects a Command Palette item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    SwitchTab(ActiveTab),
    ToggleSidebar,
    SetTimeRange(TimeRangePreset),
    SetScope(ScopeFilter),
    FilterModel(String),
    FilterProject(String),
    ResetFilters,
    SetTheme(ThemeMode),
    SetUnitMode(UnitMode),
    SetTableDensity(TableDensity),
    ResetColumnWidths,
    RefreshNow,
    ExportCsv,
    ExportJson,
    OpenSettings,
    OpenHarnessCatalog,
}

/// Single searchable entry inside the global Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteCommand {
    pub category: &'static str,
    pub title: String,
    pub subtitle: Option<String>,
    pub keywords: String,
    pub icon: IconName,
    pub shortcut: Option<String>,
    pub action: PaletteAction,
}

/// Runtime UI state held by [`TokenTraceApp`] for the Command Palette modal.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_idx: usize,
}

impl CommandPaletteState {
    pub fn reset(&mut self) {
        self.query.clear();
        self.selected_idx = 0;
    }
}

/// Namespace for building, fuzzy-filtering, rendering, and dispatching Command Palette actions.
pub struct CommandPalette;

impl CommandPalette {
    /// Builds the complete catalog of workspace commands for the active snapshot & app state.
    pub fn build_commands(app: &TokenTraceApp) -> Vec<PaletteCommand> {
        let mut cmds = Vec::with_capacity(
            26 + app.snapshot.available_models.len() + app.snapshot.available_projects.len(),
        );

        // 1. View & Navigation
        cmds.push(PaletteCommand {
            category: "视图与导航",
            title: "切换至数据概览".to_string(),
            subtitle: Some("查看 KPI 指标、趋势图、热力图与模型分布".to_string()),
            keywords: "overview dashboard home 概览 数据概览 仪表盘 首页 tab 1".to_string(),
            icon: IconName::Diagram,
            shortcut: Some(format_shortcut_label(Shortcut::command('1'))),
            action: PaletteAction::SwitchTab(ActiveTab::Overview),
        });
        cmds.push(PaletteCommand {
            category: "视图与导航",
            title: "切换至请求追踪".to_string(),
            subtitle: Some("检查 10 列虚拟滚动请求流水与取证详情".to_string()),
            keywords: "requests trace table list 请求 请求追踪 追踪 表格 列表 tab 2".to_string(),
            icon: IconName::List,
            shortcut: Some(format_shortcut_label(Shortcut::command('2'))),
            action: PaletteAction::SwitchTab(ActiveTab::Requests),
        });
        let (sidebar_title, sidebar_icon) = if app.settings.sidebar_collapsed {
            ("展开侧边栏", IconName::Sidebar)
        } else {
            ("收起侧边栏", IconName::SidebarCollapsed)
        };
        cmds.push(PaletteCommand {
            category: "视图与导航",
            title: sidebar_title.to_string(),
            subtitle: Some("在完整导航栏与紧凑图标轨之间切换".to_string()),
            keywords: "sidebar collapse expand rail toggle 侧边栏 折叠 展开 收起 导航 b"
                .to_string(),
            icon: sidebar_icon,
            shortcut: Some(format_shortcut_label(Shortcut::command('b'))),
            action: PaletteAction::ToggleSidebar,
        });
        cmds.push(PaletteCommand {
            category: "视图与导航",
            title: "打开支持列表 (1 / 25)".to_string(),
            subtitle: Some("查看全部 25 个本地 AI Harness 适配状态与默认目录".to_string()),
            keywords: "harness catalog support 支持列表 适配 路线图 25".to_string(),
            icon: IconName::Compass,
            shortcut: None,
            action: PaletteAction::OpenHarnessCatalog,
        });
        cmds.push(PaletteCommand {
            category: "视图与导航",
            title: "打开设置".to_string(),
            subtitle: Some("管理自定义扫描目录、外观主题、软件更新与缓存重置".to_string()),
            keywords: "settings preferences config 设置 配置 扫描目录 更新 缓存".to_string(),
            icon: IconName::Settings,
            shortcut: None,
            action: PaletteAction::OpenSettings,
        });

        // 2. Time Range Presets
        for preset in TimeRangePreset::ALL {
            let alias = match preset {
                TimeRangePreset::Today => "today 1d 今天 今日",
                TimeRangePreset::Last24h => "24h hours 24小时 二十四小时 最近",
                TimeRangePreset::Yesterday => "yesterday 昨天 昨日",
                TimeRangePreset::Last7d => "7d week 七天 7天 近7天",
                TimeRangePreset::Last30d => "30d month 三十天 30天 近30天",
                TimeRangePreset::All => "all 全部 所有时间",
            };
            cmds.push(PaletteCommand {
                category: "时间范围",
                title: format!("时间范围：{}", preset.label_zh()),
                subtitle: (app.filter.time_range == preset).then(|| "当前已选中".to_string()),
                keywords: format!("time range preset 时间范围 时间 {alias}"),
                icon: IconName::Clock,
                shortcut: None,
                action: PaletteAction::SetTimeRange(preset),
            });
        }

        // 3. Scope Filters & Reset
        let scopes: [(ScopeFilter, &str); 8] = [
            (ScopeFilter::All, "all 全部范围"),
            (ScopeFilter::Primary, "primary main 主会话"),
            (ScopeFilter::Subagent, "subagent agent 子代理"),
            (
                ScopeFilter::Compaction,
                "compaction compact 上下文压缩 压缩",
            ),
            (
                ScopeFilter::ErrorOrRetry,
                "error retry failed 错误 重试 失败",
            ),
            (
                ScopeFilter::CacheAnomaly,
                "cache anomaly cleared dropped 缓存异常 清空 骤降",
            ),
            (
                ScopeFilter::RoutingChange,
                "routing variant mismatch 路由 异动 变体 切换",
            ),
            (
                ScopeFilter::BufferedTail,
                "buffered tail flush 尾部刷出 尾部 刷出",
            ),
        ];
        for (scope, alias) in scopes {
            cmds.push(PaletteCommand {
                category: "范围筛选",
                title: format!("范围筛选：{}", scope.label_zh()),
                subtitle: (app.filter.scope == scope).then(|| "当前已选中".to_string()),
                keywords: format!("scope filter 范围 筛选 {alias}"),
                icon: IconName::Filter,
                shortcut: None,
                action: PaletteAction::SetScope(scope),
            });
        }
        cmds.push(PaletteCommand {
            category: "范围筛选",
            title: "重置全部筛选".to_string(),
            subtitle: Some("清空模型、项目、范围、会话与关键词过滤条件".to_string()),
            keywords: "reset clear filters 重置筛选 重置 清空 恢复默认".to_string(),
            icon: IconName::RotateCcw,
            shortcut: None,
            action: PaletteAction::ResetFilters,
        });

        // 4. Appearance, Units, Refresh & Export
        for (mode, icon, alias) in [
            (
                ThemeMode::System,
                IconName::Monitor,
                "system auto 跟随系统 系统",
            ),
            (
                ThemeMode::Light,
                IconName::Sun,
                "light porcelain 浅色 亮色 日间",
            ),
            (
                ThemeMode::Dark,
                IconName::Moon,
                "dark orbital 深色 暗色 夜间",
            ),
        ] {
            cmds.push(PaletteCommand {
                category: "外观与数据",
                title: format!("外观主题：{}", mode.label_zh()),
                subtitle: (app.settings.theme == mode).then(|| "当前生效模式".to_string()),
                keywords: format!("theme appearance 主题 外观 {alias}"),
                icon,
                shortcut: None,
                action: PaletteAction::SetTheme(mode),
            });
        }
        for (unit, title, alias) in [
            (UnitMode::Km, "数字单位：K/M", "unit km 单位 紧凑 英文"),
            (
                UnitMode::WanYi,
                "数字单位：万/亿",
                "unit wanyi 单位 万 亿 中文",
            ),
        ] {
            cmds.push(PaletteCommand {
                category: "外观与数据",
                title: title.to_string(),
                subtitle: (app.settings.unit_mode == unit).then(|| "当前生效单位".to_string()),
                keywords: alias.to_string(),
                icon: IconName::Hash,
                shortcut: None,
                action: PaletteAction::SetUnitMode(unit),
            });
        }
        for (density, title, alias) in [
            (
                TableDensity::Compact,
                "表格密度：紧凑",
                "table density compact 表格密度 密度 紧凑 行高 请求列表",
            ),
            (
                TableDensity::Comfortable,
                "表格密度：舒适",
                "table density comfortable 表格密度 密度 舒适 行高 请求列表",
            ),
        ] {
            cmds.push(PaletteCommand {
                category: "外观与数据",
                title: title.to_string(),
                subtitle: (app.settings.request_table_density == density)
                    .then(|| "当前生效密度".to_string()),
                keywords: alias.to_string(),
                icon: IconName::List,
                shortcut: None,
                action: PaletteAction::SetTableDensity(density),
            });
        }
        cmds.push(PaletteCommand {
            category: "外观与数据",
            title: "重置请求列表列宽".to_string(),
            subtitle: Some("恢复请求追踪 10 列默认宽度并清除自定义列宽".to_string()),
            keywords: "reset column widths layout 重置列宽 列宽 恢复默认 请求列表".to_string(),
            icon: IconName::RotateCcw,
            shortcut: None,
            action: PaletteAction::ResetColumnWidths,
        });
        cmds.push(PaletteCommand {
            category: "外观与数据",
            title: "立即执行增量刷新".to_string(),
            subtitle: Some("扫描本地新增或变更的会话数据文件".to_string()),
            keywords: "refresh reload rescan scan 刷新 增量刷新 扫描 f5 r".to_string(),
            icon: IconName::Refresh,
            shortcut: Some(format_shortcut_label(Shortcut::command('r'))),
            action: PaletteAction::RefreshNow,
        });
        cmds.push(PaletteCommand {
            category: "外观与数据",
            title: "导出当前请求为 CSV".to_string(),
            subtitle: Some("按当前筛选与排序顺序导出 UTF-8 CSV 文件".to_string()),
            keywords: "export csv download 导出 表格".to_string(),
            icon: IconName::Download,
            shortcut: None,
            action: PaletteAction::ExportCsv,
        });
        cmds.push(PaletteCommand {
            category: "外观与数据",
            title: "导出当前请求为 JSON".to_string(),
            subtitle: Some("按当前筛选与排序顺序导出格式化 JSON 文件".to_string()),
            keywords: "export json download 导出".to_string(),
            icon: IconName::FileJson,
            shortcut: None,
            action: PaletteAction::ExportJson,
        });

        // 5. Dynamic Models from active snapshot
        for model in &app.snapshot.available_models {
            cmds.push(PaletteCommand {
                category: "模型筛选",
                title: format!("筛选模型：{model}"),
                subtitle: (app.filter.model.as_deref() == Some(model.as_str()))
                    .then(|| "当前已筛选".to_string()),
                keywords: format!("model filter 模型 筛选 {model}"),
                icon: IconName::Cpu,
                shortcut: None,
                action: PaletteAction::FilterModel(model.clone()),
            });
        }

        // 6. Dynamic Projects from active snapshot
        for project in &app.snapshot.available_projects {
            cmds.push(PaletteCommand {
                category: "项目筛选",
                title: format!("筛选项目：{project}"),
                subtitle: (app.filter.project.as_deref() == Some(project.as_str()))
                    .then(|| "当前已筛选".to_string()),
                keywords: format!("project workspace filter 项目 工作区 筛选 {project}"),
                icon: IconName::Folders,
                shortcut: None,
                action: PaletteAction::FilterProject(project.clone()),
            });
        }

        cmds
    }

    /// Computes a fuzzy match score for `query` against `cmd`.
    /// Returns `None` when any whitespace-separated token fails to match.
    pub fn fuzzy_match_score(query: &str, cmd: &PaletteCommand) -> Option<i32> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Some(0);
        }

        let title_lower = cmd.title.to_lowercase();
        let cat_lower = cmd.category.to_lowercase();
        let sub_lower = cmd.subtitle.as_deref().unwrap_or_default().to_lowercase();
        let kw_lower = cmd.keywords.to_lowercase();

        let mut total_score = 0i32;
        for token in trimmed.split_whitespace() {
            let tok = token.to_lowercase();
            if tok.is_empty() {
                continue;
            }
            let token_score = if title_lower.starts_with(&tok) {
                Some(120)
            } else if title_lower.contains(&tok) {
                Some(85)
            } else if cat_lower.contains(&tok) || sub_lower.contains(&tok) {
                Some(55)
            } else if kw_lower.contains(&tok) {
                Some(45)
            } else {
                subsequence_score(&title_lower, &tok)
                    .map(|s| 30 + s)
                    .or_else(|| subsequence_score(&kw_lower, &tok).map(|s| 15 + s))
            };
            total_score += token_score?;
        }
        Some(total_score)
    }

    /// Filters and ranks commands matching `query`.
    pub fn filter_commands(commands: Vec<PaletteCommand>, query: &str) -> Vec<PaletteCommand> {
        if query.trim().is_empty() {
            return commands;
        }
        let mut scored: Vec<(i32, usize, PaletteCommand)> = commands
            .into_iter()
            .enumerate()
            .filter_map(|(orig_idx, cmd)| {
                Self::fuzzy_match_score(query, &cmd).map(|score| (score, orig_idx, cmd))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, cmd)| cmd).collect()
    }

    /// Executes a chosen [`PaletteAction`] immediately against `app` and `ui`.
    pub fn execute_action(ui: &mut Ui<'_>, app: &mut TokenTraceApp, action: PaletteAction) {
        match action {
            PaletteAction::SwitchTab(tab) => {
                app.set_active_tab(tab);
            }
            PaletteAction::ToggleSidebar => {
                app.toggle_sidebar_collapsed();
            }
            PaletteAction::SetTimeRange(preset) => {
                app.filter.time_range = preset;
                app.filter.time_slice = None;
                app.rebuild_view_slice();
            }
            PaletteAction::SetScope(scope) => {
                app.filter.scope = scope;
                app.rebuild_view_slice();
            }
            PaletteAction::FilterModel(model) => {
                app.filter.model = Some(model);
                app.filter.response_model = None;
                app.rebuild_view_slice();
            }
            PaletteAction::FilterProject(project) => {
                app.filter.project = Some(project);
                app.rebuild_view_slice();
            }
            PaletteAction::ResetFilters => {
                app.filter.reset_non_time_filters();
                app.rebuild_view_slice();
            }
            PaletteAction::SetTheme(mode) => {
                app.set_theme_mode(mode);
            }
            PaletteAction::SetUnitMode(unit) => {
                app.set_unit_mode(unit);
            }
            PaletteAction::SetTableDensity(density) => {
                app.set_request_table_density(density);
            }
            PaletteAction::ResetColumnWidths => {
                app.reset_request_column_widths();
                app.pending_notice = Some(ActionNotice {
                    is_error: false,
                    message: "已重置请求列表列宽".to_string(),
                });
            }
            PaletteAction::RefreshNow => {
                app.trigger_refresh();
            }
            PaletteAction::ExportCsv => {
                if app.view.filtered_indices.is_empty() {
                    app.pending_notice = Some(ActionNotice {
                        is_error: false,
                        message: "当前筛选结果为空，暂无可导出的 CSV 记录".to_string(),
                    });
                } else {
                    let stamp = Local::now().format("%Y%m%d-%H%M%S");
                    ui.show_file_dialog(
                        "export-csv",
                        FileDialog::save_file()
                            .title("导出请求记录 (CSV)")
                            .file_name(format!("token-trace-{stamp}.csv"))
                            .filter("CSV 文件", &["csv"]),
                    );
                }
            }
            PaletteAction::ExportJson => {
                if app.view.filtered_indices.is_empty() {
                    app.pending_notice = Some(ActionNotice {
                        is_error: false,
                        message: "当前筛选结果为空，暂无可导出的 JSON 记录".to_string(),
                    });
                } else {
                    let stamp = Local::now().format("%Y%m%d-%H%M%S");
                    ui.show_file_dialog(
                        "export-json",
                        FileDialog::save_file()
                            .title("导出请求记录 (JSON)")
                            .file_name(format!("token-trace-{stamp}.json"))
                            .filter("JSON 文件", &["json"]),
                    );
                }
            }
            PaletteAction::OpenSettings => {
                ui.open_dialog("settings");
            }
            PaletteAction::OpenHarnessCatalog => {
                ui.open_dialog("harness-catalog");
            }
        }
    }
}

fn subsequence_score(haystack: &str, needle: &str) -> Option<i32> {
    let mut h_chars = haystack.chars().enumerate();
    let mut last_pos: Option<usize> = None;
    let mut total_gap = 0i32;

    for nc in needle.chars() {
        let mut found = None;
        for (pos, hc) in h_chars.by_ref() {
            if hc == nc {
                found = Some(pos);
                break;
            }
        }
        let pos = found?;
        if let Some(prev) = last_pos {
            total_gap += (pos.saturating_sub(prev + 1)) as i32;
        }
        last_pos = Some(pos);
    }

    Some((24 - total_gap.min(24)).max(1))
}

struct PaletteRowWidget<'a> {
    cmd: &'a PaletteCommand,
    selected: bool,
    palette: TokenPalette,
}

impl Widget for PaletteRowWidget<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let p = &self.palette;
        let sel_bg = p.accent.alpha(if p.is_dark { 0.20 } else { 0.12 });
        let sel_border = p.accent.alpha(if p.is_dark { 0.55 } else { 0.40 });
        let base_bg = if self.selected { sel_bg } else { p.surface };
        let base_border = if self.selected {
            sel_border
        } else {
            p.border_subtle.alpha(0.0)
        };
        let hover_bg = if self.selected {
            sel_bg
        } else {
            p.surface_hover
        };

        let (_, resp) = ui
            .row()
            .w_fill()
            .px(10)
            .py(7)
            .gap(10)
            .bg(base_bg)
            .border(1, base_border)
            .rounded(7)
            .items_center()
            .hover(|s| s.bg(hover_bg))
            .children_with_response(|ui| {
                ui.icon(self.cmd.icon)
                    .size(15)
                    .text_color(if self.selected {
                        p.accent
                    } else {
                        p.text_secondary
                    });

                ui.column().w_fill().gap(1).children(|ui| {
                    ui.text(&self.cmd.title)
                        .text_size(12.5)
                        .font_medium()
                        .text_color(p.text_primary)
                        .truncate();
                    if let Some(ref sub) = self.cmd.subtitle {
                        ui.text(sub)
                            .text_size(11.0)
                            .text_color(p.text_muted)
                            .truncate();
                    }
                });

                if let Some(ref shortcut) = self.cmd.shortcut {
                    ui.shortcut_pill_text(shortcut, p).compact(true);
                }
            });

        if resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}

/// Renders the global Command Palette modal (`ui.dialog("command-palette")`) with instant
/// fuzzy search, `↑`/`↓`/`Enter`/`Esc` keyboard navigation, and immediate action execution.
pub fn render_command_palette(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let mut chosen_action: Option<PaletteAction> = None;

    ui.dialog(COMMAND_PALETTE_DIALOG_ID)
        .title("命令面板")
        .children(|ui| {
            // Subtle orbital prism bar anchoring the workbench command palette
            let grad = Gradient::linear(90.0, palette.prism_cyan, palette.prism_pink)
                .via(palette.prism_violet);
            ui.row()
                .w_fill()
                .h(2)
                .bg_gradient(grad)
                .rounded(2)
                .children(|_| {});

            // Intercept Up / Down / Enter BEFORE declaring the text input (cpui 0.4.3 `take_key` idiom)
            let moved_down = ui.take_key(Key::Down);
            let moved_up = ui.take_key(Key::Up);
            let pressed_enter = ui.take_key(Key::Enter);

            let prev_query = app.command_palette.query.clone();
            let input_resp = ui
                .text_input(&mut app.command_palette.query)
                .placeholder("输入命令、标签页、时间范围、模型、项目或设置...")
                .icon(IconName::Search)
                .clearable()
                .w_fill()
                .aria_label("命令搜索")
                .response();
            ui.focus_on_open(&input_resp);

            if app.command_palette.query != prev_query {
                app.command_palette.selected_idx = 0;
            }

            let all_commands = CommandPalette::build_commands(app);
            let filtered =
                CommandPalette::filter_commands(all_commands, &app.command_palette.query);
            let count = filtered.len();

            if count == 0 {
                app.command_palette.selected_idx = 0;
            } else {
                if app.command_palette.selected_idx >= count {
                    app.command_palette.selected_idx = count - 1;
                }
                if moved_down {
                    app.command_palette.selected_idx =
                        (app.command_palette.selected_idx + 1) % count;
                } else if moved_up {
                    app.command_palette.selected_idx = if app.command_palette.selected_idx == 0 {
                        count - 1
                    } else {
                        app.command_palette.selected_idx - 1
                    };
                }
                if pressed_enter {
                    chosen_action = Some(filtered[app.command_palette.selected_idx].action.clone());
                }
            }

            let selected_idx = app.command_palette.selected_idx;

            // Scrollable command result list
            ui.scroll()
                .w_fill()
                .h(320)
                .scrollbar_gutter()
                .gap(4)
                .children(|ui| {
                    if filtered.is_empty() {
                        ui.column()
                            .w_fill()
                            .py(36)
                            .gap(6)
                            .items_center()
                            .children(|ui| {
                                ui.icon(IconName::Search)
                                    .size(22)
                                    .text_color(palette.text_muted);
                                ui.text("未找到匹配的命令")
                                    .text_size(13.0)
                                    .font_medium()
                                    .text_color(palette.text_secondary);
                                ui.text("尝试搜索“追踪”、“30天”、“深色”、“侧边栏”或模型名称")
                                    .text_size(11.5)
                                    .text_color(palette.text_muted);
                            });
                    } else {
                        let mut last_category: Option<&'static str> = None;
                        for (idx, cmd) in filtered.iter().enumerate() {
                            if last_category != Some(cmd.category) {
                                last_category = Some(cmd.category);
                                ui.row()
                                    .w_fill()
                                    .px(6)
                                    .pt(if idx == 0 { 2 } else { 8 })
                                    .pb(2)
                                    .children(|ui| {
                                        ui.text(cmd.category)
                                            .text_size(11.0)
                                            .font_semibold()
                                            .text_color(palette.text_muted);
                                    });
                            }

                            let is_selected = idx == selected_idx;
                            let row_resp = ui.key(("palette-cmd", idx, &cmd.title), |ui| {
                                ui.add(PaletteRowWidget {
                                    cmd,
                                    selected: is_selected,
                                    palette: *palette,
                                })
                                .aria_role(Role::Button)
                                .aria_label(&cmd.title)
                                .response()
                            });

                            if is_selected && (moved_up || moved_down) {
                                ui.scroll_into_view(&row_resp);
                            }
                            if row_resp.clicked() {
                                chosen_action = Some(cmd.action.clone());
                            }
                        }
                    }
                });

            // Footer hint bar
            ui.separator();
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                ui.text(format!("匹配 {count} 项命令"))
                    .text_size(11.0)
                    .text_color(palette.text_muted)
                    .tabular_nums(true);
                ui.spacer();
                ui.row().gap(6).items_center().children(|ui| {
                    ui.shortcut_pill_text("↑↓", palette).compact(true);
                    ui.text("选择").text_size(11.0).muted();
                    ui.shortcut_pill_text("Enter", palette).compact(true);
                    ui.text("执行").text_size(11.0).muted();
                    ui.shortcut_pill_text("Esc", palette).compact(true);
                    ui.text("关闭").text_size(11.0).muted();
                });
            });
        });

    if let Some(action) = chosen_action {
        ui.close_dialog(COMMAND_PALETTE_DIALOG_ID);
        app.command_palette.reset();
        CommandPalette::execute_action(ui, app, action);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use token_trace_core::{AnalyticsSnapshot, ScopeFilter};
    use token_trace_engine::AppSettings;

    use super::*;

    #[test]
    fn command_palette_includes_buffered_tail_scope_command() {
        let app = TokenTraceApp::with_snapshot(
            Arc::new(AnalyticsSnapshot::default()),
            AppSettings::default(),
            PathBuf::from("settings.json"),
            None,
        );
        let cmds = CommandPalette::build_commands(&app);
        assert!(cmds.iter().any(|c| c.title == "范围筛选：尾部刷出"
            && c.action == PaletteAction::SetScope(ScopeFilter::BufferedTail)));

        let zh_hits = CommandPalette::filter_commands(cmds.clone(), "尾部刷出");
        assert!(!zh_hits.is_empty());
        assert_eq!(
            zh_hits[0].action,
            PaletteAction::SetScope(ScopeFilter::BufferedTail)
        );

        let en_hits = CommandPalette::filter_commands(cmds, "buffered");
        assert!(!en_hits.is_empty());
        assert_eq!(
            en_hits[0].action,
            PaletteAction::SetScope(ScopeFilter::BufferedTail)
        );
    }

    #[test]
    fn command_palette_registers_and_executes_table_density_and_column_reset_commands() {
        use cpui::{App, FontSet, Key, Shortcut};
        use cpui_test::{Harness, Role, Setup};
        use token_trace_engine::{ResolvedTheme, load_settings_from};

        use crate::theme::{build_app_fonts, build_cpui_theme};

        let dir = tempfile::tempdir().unwrap();
        let settings_path = dir.path().join("settings.json");

        let mut app = TokenTraceApp::with_snapshot(
            Arc::new(AnalyticsSnapshot::default()),
            AppSettings {
                request_table_density: TableDensity::Compact,
                request_column_widths: Some(vec![None, None, Some(300)]),
                ..Default::default()
            },
            settings_path.clone(),
            None,
        );
        app.persist_settings();

        let cmds = CommandPalette::build_commands(&app);
        assert!(cmds.iter().any(|c| c.title == "表格密度：紧凑"
            && c.action == PaletteAction::SetTableDensity(TableDensity::Compact)));
        assert!(cmds.iter().any(|c| c.title == "表格密度：舒适"
            && c.action == PaletteAction::SetTableDensity(TableDensity::Comfortable)));
        assert!(
            cmds.iter()
                .any(|c| c.title == "重置请求列表列宽"
                    && c.action == PaletteAction::ResetColumnWidths)
        );

        let comfort_hits = CommandPalette::filter_commands(cmds.clone(), "舒适");
        assert_eq!(
            comfort_hits[0].action,
            PaletteAction::SetTableDensity(TableDensity::Comfortable)
        );
        let compact_hits = CommandPalette::filter_commands(cmds.clone(), "紧凑");
        assert_eq!(
            compact_hits[0].action,
            PaletteAction::SetTableDensity(TableDensity::Compact)
        );
        let en_compact_hits = CommandPalette::filter_commands(cmds.clone(), "density compact");
        assert_eq!(
            en_compact_hits[0].action,
            PaletteAction::SetTableDensity(TableDensity::Compact)
        );
        let reset_hits = CommandPalette::filter_commands(cmds, "重置列宽");
        assert_eq!(reset_hits[0].action, PaletteAction::ResetColumnWidths);

        struct PaletteHost(TokenTraceApp);
        impl App for PaletteHost {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if ui.shortcut_pressed(Shortcut::command('k')) {
                    self.0.command_palette.reset();
                    ui.open_dialog(COMMAND_PALETTE_DIALOG_ID);
                }
                let palette = TokenPalette::light();
                ui.column().fill().children(|_| {});
                render_command_palette(ui, &mut self.0, &palette);
            }
        }

        let mut fonts = FontSet::default();
        let app_fonts = build_app_fonts();
        let bundled = cpui_test::fonts();
        fonts.ui.extend(app_fonts.ui);
        fonts.ui.extend(bundled.ui);
        fonts.mono.extend(app_fonts.mono);
        fonts.mono.extend(bundled.mono);
        let mut theme = build_cpui_theme(ResolvedTheme::Light);
        theme.motion = 0.0;
        let setup = Setup::new()
            .size(900, 640)
            .scale(1.0)
            .theme(theme)
            .fonts(fonts);
        let mut h = Harness::with(setup, PaletteHost(app));
        h.frame();

        // Execute `表格密度：舒适` via Command Palette
        h.shortcut(Shortcut::command('k'));
        h.frame();
        assert!(h.find(Role::TextInput, "命令搜索").is_some());
        h.type_text("舒适");
        h.frame();
        h.key(Key::Enter);
        h.frame();
        assert_eq!(
            h.app.0.settings.request_table_density,
            TableDensity::Comfortable
        );
        assert_eq!(
            load_settings_from(&settings_path).request_table_density,
            TableDensity::Comfortable
        );

        // Execute `表格密度：紧凑` via Command Palette
        h.shortcut(Shortcut::command('k'));
        h.frame();
        h.type_text("表格密度：紧凑");
        h.frame();
        h.key(Key::Enter);
        h.frame();
        assert_eq!(
            h.app.0.settings.request_table_density,
            TableDensity::Compact
        );
        assert_eq!(
            load_settings_from(&settings_path).request_table_density,
            TableDensity::Compact
        );

        // Execute `重置请求列表列宽` via Command Palette
        assert!(h.app.0.has_custom_column_widths());
        h.shortcut(Shortcut::command('k'));
        h.frame();
        h.type_text("重置请求列表列宽");
        h.frame();
        h.key(Key::Enter);
        h.frame();
        assert!(!h.app.0.has_custom_column_widths());
        assert_eq!(
            load_settings_from(&settings_path).request_column_widths,
            None
        );
    }
}
