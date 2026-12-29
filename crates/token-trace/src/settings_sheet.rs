use std::path::PathBuf;

use cpui::{FileDialog, IconName, Side, Tone, Ui};
use token_trace_core::{TimeRangePreset, UnitMode};
use token_trace_engine::ThemeMode;

use crate::state::TokenTraceApp;
use crate::theme::TokenPalette;

/// Renders the right-side Settings & Data Sources sheet (`ui.sheet("settings")`).
pub fn render_settings_sheet(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    // Handle asynchronous folder picker result if one completed
    if let Some([picked]) = ui.file_dialog_result("add-scan-folder") {
        let path = picked.clone();
        app.add_custom_scan_path(path);
    }

    let mut next_theme = app.settings.theme;
    let mut next_unit = app.settings.unit_mode;
    let mut next_default_range = app.settings.default_time_range;
    let mut remove_idx: Option<usize> = None;
    let mut add_typed_path = false;
    let mut browse_folder = false;
    let mut reset_cache = false;
    let mut close_sheet = false;

    let custom_paths = app.settings.custom_scan_paths.clone();
    let stats = app.snapshot.scan_stats.clone();
    let settings_file_display = app.settings_path.display().to_string();

    ui.sheet("settings")
        .title("设置与数据源")
        .description("配置界面外观、数字单位、自定义扫描目录与本地增量索引缓存")
        .side(Side::Right)
        .size(480)
        .children(|ui| {
            ui.scroll().fill().scrollbar_gutter().gap(16).children(|ui| {
                // Section 1: Display Preferences
                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(12)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.text("界面与单位偏好")
                            .font_semibold()
                            .text_color(palette.text_primary);

                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .gap(12)
                                .children(|ui| {
                                    ui.text("外观主题").font_medium();
                                    ui.segmented(&mut next_theme)
                                        .small()
                                        .aria_label("主题模式")
                                        .children(|g| {
                                            g.item(ThemeMode::System, "跟随系统");
                                            g.item(ThemeMode::Light, "浅色");
                                            g.item(ThemeMode::Dark, "深色");
                                        });
                                });
                            ui.text("默认跟随系统深浅色；无法识别系统主题时自动使用浅色")
                                .text_size(11.5)
                                .muted();
                        });

                        ui.separator();

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.text("紧凑数字单位").font_medium();
                                    ui.text("在 K/M 与 万/亿 计数单位之间即时切换")
                                        .text_size(11.5)
                                        .muted();
                                });
                                ui.segmented(&mut next_unit)
                                    .small()
                                    .aria_label("数字单位")
                                    .children(|g| {
                                        g.item(UnitMode::Km, "K/M");
                                        g.item(UnitMode::WanYi, "万/亿");
                                    });
                            });

                        ui.separator();

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.text("启动默认时间窗口").font_medium();
                                    ui.text("新建会话启动时预选的统计范围")
                                        .text_size(11.5)
                                        .muted();
                                });
                                let opts = [
                                    (TimeRangePreset::Today, "今日"),
                                    (TimeRangePreset::Last7d, "7天"),
                                    (TimeRangePreset::Last30d, "30天"),
                                    (TimeRangePreset::All, "全部"),
                                ];
                                ui.select(&mut next_default_range, &opts).w(110);
                            });
                    });

                // Section 2: Custom Scan Paths
                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text("自定义扫描目录")
                                    .font_semibold()
                                    .text_color(palette.text_primary);
                                ui.badge(format!("{} 个", custom_paths.len())).tone(Tone::Neutral);
                            });

                        ui.text("除默认检测目录（~/.gemini/antigravity、~/.gemini/antigravity-cli）外，可追加额外目录。")
                            .text_size(11.5)
                            .muted();

                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            let input = ui
                                .text_input(&mut app.new_custom_path_input)
                                .placeholder(r"例如 D:\backup\antigravity")
                                .w_fill()
                                .response();
                            if input.submitted() {
                                add_typed_path = true;
                            }
                            if ui
                                .button("添加")
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .clicked()
                            {
                                add_typed_path = true;
                            }
                            if ui
                                .button("浏览")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .clicked()
                            {
                                browse_folder = true;
                            }
                        });

                        if custom_paths.is_empty() {
                            ui.row()
                                .w_fill()
                                .p(10)
                                .bg(palette.surface_elevated)
                                .rounded(6)
                                .children(|ui| {
                                    ui.text("暂无自定义目录（当前仅扫描系统默认路径）")
                                        .text_size(11.5)
                                        .muted();
                                });
                        } else {
                            for (idx, path) in custom_paths.iter().enumerate() {
                                ui.key(("custom-path", idx), |ui| {
                                    ui.row()
                                        .w_fill()
                                        .px(10)
                                        .py(6)
                                        .gap(8)
                                        .bg(palette.surface_elevated)
                                        .rounded(6)
                                        .items_center()
                                        .children(|ui| {
                                            ui.icon(IconName::Folder)
                                                .size(14)
                                                .text_color(palette.accent);
                                            ui.text(path.display().to_string())
                                                .text_size(11.5)
                                                .mono()
                                                .w_fill()
                                                .truncate();
                                            if ui
                                                .button("移除")
                                                .ghost()
                                                .small()
                                                .icon(IconName::Trash)
                                                .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                        });
                                });
                            }
                        }
                    });

                // Section 3: Incremental Disk Index Cache
                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.text("本地增量索引缓存")
                            .font_semibold()
                            .text_color(palette.text_primary);

                        ui.row().w_fill().gap(12).children(|ui| {
                            ui.text(format!(
                                "源文件 {} · 缓存命中 {} · 本次解析 {} · 耗时 {} ms",
                                stats.total_sources,
                                stats.cached_sources,
                                stats.parsed_sources,
                                stats.duration_ms
                            ))
                            .text_size(11.5)
                            .muted()
                            .tabular_nums(true);
                        });

                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.text("配置文件:")
                                .text_size(11.0)
                                .muted();
                            ui.text(&settings_file_display)
                                .text_size(11.0)
                                .mono()
                                .text_color(palette.text_secondary)
                                .truncate();
                        });

                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            if ui
                                .button("重置并重建本地索引缓存")
                                .outline()
                                .small()
                                .icon(IconName::RotateCcw)
                                .clicked()
                            {
                                reset_cache = true;
                            }
                            ui.text("不影响任何 AI Harness 原始文件")
                                .text_size(11.0)
                                .muted();
                        });
                    });

                // Privacy & Zero-Intrusion assurance banner
                ui.row()
                    .w_fill()
                    .p(12)
                    .gap(8)
                    .bg(palette.success.alpha(0.08))
                    .border(1, palette.success.alpha(0.28))
                    .rounded(8)
                    .items_center()
                    .children(|ui| {
                        ui.icon(IconName::ShieldCheck)
                            .size(16)
                            .text_color(palette.success);
                        ui.text("零侵入只读保证：所有 SQLite 均以 immutable=1 或临时目录快照读取，绝不在被监控目录生成 -wal / -shm / -journal 文件。")
                            .text_size(11.5)
                            .text_color(palette.text_secondary);
                    });
            });

            ui.row().w_fill().pt(8).justify_end().children(|ui| {
                if ui.button("完成").primary().small().clicked() {
                    close_sheet = true;
                }
            });
        });

    if next_theme != app.settings.theme {
        app.set_theme_mode(next_theme);
    }
    if next_unit != app.settings.unit_mode {
        app.set_unit_mode(next_unit);
    }
    if next_default_range != app.settings.default_time_range {
        app.settings.default_time_range = next_default_range;
        app.persist_settings();
    }
    if add_typed_path {
        let typed = std::mem::take(&mut app.new_custom_path_input);
        app.add_custom_scan_path(PathBuf::from(typed));
    }
    if let Some(idx) = remove_idx {
        app.remove_custom_scan_path(idx);
    }
    if browse_folder {
        ui.show_file_dialog(
            "add-scan-folder",
            FileDialog::open_folder().title("选择 AI Harness 数据目录"),
        );
    }
    if reset_cache {
        app.trigger_reset_cache();
    }
    if close_sheet {
        ui.close_dialog("settings");
    }
}
