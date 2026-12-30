use chrono::Local;
use cpui::{FileDialog, IconName, Key, Rect, Shortcut, Sizing, Tone, Ui};
use token_trace_core::{ScopeFilter, TimeRangePreset, UnitMode};
use token_trace_engine::ThemeMode;

use crate::icon::brand_icon_bitmap;
use crate::state::{ActiveTab, TokenTraceApp};
use crate::theme::TokenPalette;

/// Formats the hover tooltip text for the titlebar live watcher status pill.
pub fn format_watch_status_tooltip(app: &TokenTraceApp) -> String {
    format!(
        "{} · 最近扫描 {} ms（源文件 {}，缓存命中 {}，新解析 {}）",
        app.watch_status.message,
        app.snapshot.scan_stats.duration_ms,
        app.snapshot.scan_stats.total_sources,
        app.snapshot.scan_stats.cached_sources,
        app.snapshot.scan_stats.parsed_sources
    )
}

/// Renders the integrated native titlebar + primary navigation tabs + toolbar actions.
pub fn render_title_bar(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    // Handle completed CSV / JSON save dialogs
    if let Some([path]) = ui.file_dialog_result("export-csv") {
        let p = path.clone();
        if let Err(err) = app.export_filtered_csv_to(&p) {
            app.pending_notice = Some(crate::state::ActionNotice {
                is_error: true,
                message: err,
            });
        }
    }
    if let Some([path]) = ui.file_dialog_result("export-json") {
        let p = path.clone();
        if let Err(err) = app.export_filtered_json_to(&p) {
            app.pending_notice = Some(crate::state::ActionNotice {
                is_error: true,
                message: err,
            });
        }
    }

    let insets = ui.title_bar_insets();
    let min_h = insets.height.max(44.0);
    let pad_left = insets.left.max(12.0);
    let pad_right = insets.right.max(12.0);
    let (win_w, _) = ui.window_size();
    let usable_w = (win_w - pad_left - pad_right).max(0.0);
    let compact = usable_w < 1180.0;
    let very_narrow = usable_w < 940.0;

    let mut active_tab = app.active_tab;
    let mut unit_mode = app.settings.unit_mode;
    let mut do_refresh = false;
    let mut do_export_csv = false;
    let mut do_export_json = false;
    let mut do_cycle_theme = false;
    let mut do_open_settings = false;
    let mut do_open_update_dialog = false;

    let available_update = app.available_update_release().cloned();
    let is_updating_now = app.update_state.is_downloading_or_applying();

    let is_refreshing = app.is_refreshing();
    let watching = app.watch_status.watching;
    let watch_label = if is_refreshing {
        if !compact
            && let Some(p) = app.indexing_progress
            && p.total_sources > 0
        {
            format!("索引中 {}/{}", p.processed_sources, p.total_sources)
        } else if compact {
            "索引中".to_string()
        } else {
            "索引中...".to_string()
        }
    } else if watching {
        if compact {
            "监听中".to_string()
        } else {
            "实时监听中".to_string()
        }
    } else if compact {
        "离线".to_string()
    } else {
        "离线静态".to_string()
    };
    let watch_tooltip = format_watch_status_tooltip(app);
    let theme_mode = app.settings.theme;
    let has_rows = !app.view.filtered_indices.is_empty();
    let row_gap = if compact { 6 } else { 10 };
    let brand_gap = if compact { 6 } else { 8 };
    let csv_label = if compact { "CSV" } else { "导出 CSV" };
    let json_label = if compact { "JSON" } else { "导出 JSON" };

    ui.row()
        .w_fill()
        .min_h(min_h)
        .pl(pad_left)
        .pr(pad_right)
        .py(6)
        .gap(row_gap)
        .bg(palette.sidebar_bg)
        .border(1, palette.border_subtle)
        .items_center()
        .drag_window()
        .children(|ui| {
            // Brand Identity
            ui.row().gap(brand_gap).items_center().children(|ui| {
                ui.image(brand_icon_bitmap())
                    .size(24, 24)
                    .alt("Token Trace");
                ui.text("Token Trace")
                    .text_size(if compact { 13.5 } else { 14.5 })
                    .font_bold()
                    .text_color(palette.text_primary);
                ui.badge(concat!("v", env!("CARGO_PKG_VERSION")))
                    .tone(Tone::Accent);
            });

            // Primary Tabs: 数据概览 | 请求追踪
            let tabs = [
                (ActiveTab::Overview, "数据概览"),
                (ActiveTab::Requests, "请求追踪"),
            ];
            ui.tabs(&mut active_tab, &tabs);

            // Draggable spacer
            ui.spacer();

            // Non-intrusive integrated titlebar update notification capsule
            if let Some(ref rel) = available_update {
                let badge_label = if is_updating_now {
                    format!("更新中 v{}", rel.version)
                } else {
                    format!("有新版本 v{}", rel.version)
                };
                if ui
                    .button(badge_label)
                    .primary()
                    .small()
                    .icon(IconName::Download)
                    .tooltip(format!(
                        "发现新版本 v{}（点击查看详情并手动确认下载更新）",
                        rel.version
                    ))
                    .clicked()
                {
                    do_open_update_dialog = true;
                }
            }

            // Live Watcher Status Pill (omitted only when OS caption insets leave < 940px alongside update capsule)
            if !(very_narrow && available_update.is_some()) {
                let pill_color = if is_refreshing {
                    palette.warning
                } else if watching {
                    palette.success
                } else {
                    palette.text_muted
                };
                let (_, status_resp) = ui
                    .row()
                    .px(if compact { 7 } else { 9 })
                    .py(4)
                    .gap(if compact { 5 } else { 6 })
                    .bg(pill_color.alpha(0.12))
                    .border(1, pill_color.alpha(0.32))
                    .rounded_full()
                    .items_center()
                    .children_with_response(|ui| {
                        ui.canvas(7, 7).pointer_events_none().paint(|p| {
                            let (w, h) = p.size();
                            if w <= 1.0 || h <= 1.0 {
                                return;
                            }
                            p.rounded(Rect::new(0.0, 0.0, w, h), 3.5, pill_color);
                        });
                        ui.text(&watch_label)
                            .text_size(11.5)
                            .font_medium()
                            .text_color(pill_color)
                            .tabular_nums(true);
                    });
                ui.tooltip(&status_resp, watch_tooltip);
            }

            // Manual Refresh button
            if ui
                .button("刷新")
                .outline()
                .small()
                .icon(IconName::Refresh)
                .tooltip("立即执行增量刷新 (Ctrl+R / F5)")
                .clicked()
            {
                do_refresh = true;
            }

            // Export CSV & JSON buttons
            if ui
                .button(csv_label)
                .outline()
                .small()
                .icon(IconName::Download)
                .disabled(!has_rows)
                .tooltip("导出当前筛选与排序后的请求记录为 UTF-8 CSV")
                .clicked()
            {
                do_export_csv = true;
            }
            if ui
                .button(json_label)
                .outline()
                .small()
                .icon(IconName::FileJson)
                .disabled(!has_rows)
                .tooltip("导出当前筛选与排序后的请求记录为 JSON")
                .clicked()
            {
                do_export_json = true;
            }

            // Unit mode toggle: K/M | 万/亿
            ui.segmented(&mut unit_mode)
                .small()
                .aria_label("数字单位切换")
                .children(|g| {
                    g.item(UnitMode::Km, "K/M");
                    g.item(UnitMode::WanYi, "万/亿");
                });

            // 3-way Theme Mode cycle: 跟随系统 -> 浅色 -> 深色 -> 跟随系统
            let (theme_icon, theme_lbl) = match theme_mode {
                ThemeMode::System => (IconName::Monitor, theme_mode.label_zh()),
                ThemeMode::Light => (IconName::Sun, theme_mode.label_zh()),
                ThemeMode::Dark => (IconName::Moon, theme_mode.label_zh()),
            };
            let next_theme_lbl = theme_mode.cycled().label_zh();
            let active_resolved_lbl = if palette.is_dark { "深色" } else { "浅色" };
            let theme_tooltip = match theme_mode {
                ThemeMode::System => format!(
                    "当前外观：跟随系统（生效：{active_resolved_lbl}），点击切换至{next_theme_lbl}"
                ),
                ThemeMode::Light | ThemeMode::Dark => {
                    format!("当前外观：{theme_lbl}，点击切换至{next_theme_lbl}")
                }
            };
            if ui
                .button(theme_lbl)
                .outline()
                .small()
                .icon(theme_icon)
                .tooltip(theme_tooltip)
                .clicked()
            {
                do_cycle_theme = true;
            }

            // Settings sheet trigger
            if ui
                .button("设置")
                .outline()
                .small()
                .icon(IconName::Settings)
                .tooltip("管理自定义扫描目录、单位偏好与本地缓存")
                .clicked()
            {
                do_open_settings = true;
            }
        });

    if active_tab != app.active_tab {
        app.set_active_tab(active_tab);
    }
    if unit_mode != app.settings.unit_mode {
        app.set_unit_mode(unit_mode);
    }
    if do_refresh {
        app.trigger_refresh();
    }
    if do_export_csv {
        let stamp = Local::now().format("%Y%m%d-%H%M%S");
        ui.show_file_dialog(
            "export-csv",
            FileDialog::save_file()
                .title("导出请求记录 (CSV)")
                .file_name(format!("token-trace-{stamp}.csv"))
                .filter("CSV 文件", &["csv"]),
        );
    }
    if do_export_json {
        let stamp = Local::now().format("%Y%m%d-%H%M%S");
        ui.show_file_dialog(
            "export-json",
            FileDialog::save_file()
                .title("导出请求记录 (JSON)")
                .file_name(format!("token-trace-{stamp}.json"))
                .filter("JSON 文件", &["json"]),
        );
    }
    if do_cycle_theme {
        app.cycle_theme();
    }
    if do_open_settings {
        ui.open_dialog("settings");
    }
    if do_open_update_dialog {
        ui.open_dialog("auto-update");
    }
}

/// Renders the synchronized Global Filter Bar (Time Presets, Scope, Model, Project, Search)
/// plus the removable Cross-Filter Chips row when constraints are active.
pub fn render_filter_bar(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let mut time_range = app.filter.time_range;
    let mut scope = app.filter.scope;
    let mut selected_model = app.filter.model.clone().unwrap_or_default();
    let mut selected_project = app.filter.project.clone().unwrap_or_default();

    let mut model_options: Vec<(String, String)> =
        Vec::with_capacity(app.snapshot.available_models.len() + 1);
    model_options.push((String::new(), "全部模型".to_string()));
    for m in &app.snapshot.available_models {
        model_options.push((m.clone(), m.clone()));
    }

    let mut project_options: Vec<(String, String)> =
        Vec::with_capacity(app.snapshot.available_projects.len() + 1);
    project_options.push((String::new(), "全部项目".to_string()));
    for p in &app.snapshot.available_projects {
        project_options.push((p.clone(), p.clone()));
    }

    let scope_options: [(ScopeFilter, &str); 7] = [
        (ScopeFilter::All, "全部范围"),
        (ScopeFilter::Primary, "主会话"),
        (ScopeFilter::Subagent, "子代理"),
        (ScopeFilter::Compaction, "上下文压缩"),
        (ScopeFilter::ErrorOrRetry, "错误/重试"),
        (ScopeFilter::CacheAnomaly, "缓存异常"),
        (ScopeFilter::RoutingChange, "路由异动"),
    ];

    let prev_search = app.filter.search_query.clone();
    let focus_search_shortcut = ui.shortcut_pressed(Shortcut::command('f'));
    let mut filter_changed = false;

    ui.column()
        .w_fill()
        .px(16)
        .py(9)
        .gap(8)
        .bg(palette.surface)
        .border(1, palette.border_subtle)
        .children(|ui| {
            // Primary Controls Row
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                // Time range segmented presets
                let time_changed = ui
                    .segmented(&mut time_range)
                    .small()
                    .aria_label("时间范围")
                    .children(|g| {
                        for preset in TimeRangePreset::ALL {
                            g.item(preset, preset.label_zh());
                        }
                    });
                if time_changed {
                    app.filter.time_range = time_range;
                    app.filter.time_slice = None;
                    filter_changed = true;
                }

                // Scope dropdown
                if ui
                    .select(&mut scope, &scope_options)
                    .small()
                    .w(118)
                    .changed()
                {
                    app.filter.scope = scope;
                    filter_changed = true;
                }

                // Model combobox
                if ui
                    .combobox(&mut selected_model, &model_options)
                    .placeholder("筛选模型...")
                    .small()
                    .w(188)
                    .changed()
                {
                    app.filter.model =
                        (!selected_model.is_empty()).then_some(selected_model.clone());
                    app.filter.response_model = None;
                    filter_changed = true;
                }

                // Project / Workspace combobox
                if ui
                    .combobox(&mut selected_project, &project_options)
                    .placeholder("筛选项目...")
                    .small()
                    .w(176)
                    .changed()
                {
                    app.filter.project =
                        (!selected_project.is_empty()).then_some(selected_project.clone());
                    filter_changed = true;
                }

                // Keyword search input
                let search_resp = ui
                    .text_input(&mut app.filter.search_query)
                    .placeholder("搜索会话、模型、分支、错误... (Ctrl+F)")
                    .icon(IconName::Search)
                    .clearable()
                    .small()
                    .w(Sizing::FILL)
                    .response();

                if focus_search_shortcut {
                    ui.focus(&search_resp);
                }
                if search_resp.focused()
                    && ui.key_pressed(Key::Escape)
                    && !app.filter.search_query.is_empty()
                {
                    app.filter.search_query.clear();
                }
                if app.filter.search_query != prev_search {
                    filter_changed = true;
                }
            });

            // Cross-Filter Chips Row (only shown when non-default filters are active)
            if app.filter.has_non_time_filters() {
                ui.flow().w_fill().gap(6).items_center().children(|ui| {
                    ui.text("当前筛选:").text_size(11.5).muted();

                    if let Some(h) = app.filter.harness
                        && ui
                            .badge(format!("Harness: {}", h.display_name()))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.harness = None;
                        app.filter.sub_source = None;
                        filter_changed = true;
                    }

                    if let Some(sub) = app.filter.sub_source
                        && ui
                            .badge(format!("子源: {}", sub.display_name()))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.sub_source = None;
                        filter_changed = true;
                    }

                    if let Some(ref slice) = app.filter.time_slice.clone()
                        && ui
                            .badge(format!("时间切片: {}", slice.label))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.time_slice = None;
                        filter_changed = true;
                    }

                    if app.filter.scope != ScopeFilter::All
                        && ui
                            .badge(format!("范围: {}", app.filter.scope.label_zh()))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.scope = ScopeFilter::All;
                        filter_changed = true;
                    }

                    if let Some(ref model) = app.filter.model.clone()
                        && ui
                            .badge(format!("模型: {model}"))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.model = None;
                        app.filter.response_model = None;
                        filter_changed = true;
                    }

                    if let Some(ref resp_m) = app.filter.response_model.clone()
                        && ui
                            .badge(format!("变体: ↳ {resp_m}"))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.response_model = None;
                        filter_changed = true;
                    }

                    if let Some(ref proj) = app.filter.project.clone()
                        && ui
                            .badge(format!("项目: {proj}"))
                            .primary()
                            .closable()
                            .closed()
                    {
                        app.filter.project = None;
                        filter_changed = true;
                    }

                    if let Some(ref conv) = app.filter.conversation_id.clone() {
                        let short = if conv.len() > 14 {
                            &conv[..14]
                        } else {
                            conv.as_str()
                        };
                        if ui
                            .badge(format!("会话: {short}…"))
                            .primary()
                            .closable()
                            .closed()
                        {
                            app.filter.conversation_id = None;
                            filter_changed = true;
                        }
                    }

                    if !app.filter.search_query.trim().is_empty() {
                        let q = app.filter.search_query.trim().to_string();
                        if ui
                            .badge(format!("关键词: {q}"))
                            .primary()
                            .closable()
                            .closed()
                        {
                            app.filter.search_query.clear();
                            filter_changed = true;
                        }
                    }

                    if ui
                        .button("重置筛选")
                        .ghost()
                        .small()
                        .icon(IconName::RotateCcw)
                        .clicked()
                    {
                        app.filter.reset_non_time_filters();
                        filter_changed = true;
                    }
                });
            }
        });

    if filter_changed {
        app.rebuild_view_slice();
    }
}
