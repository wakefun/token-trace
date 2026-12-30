use cpui::accesskit::Role;
use cpui::{Color, IconName, Painter, Rect, Ui};
use token_trace_core::TimeRangePreset;
use token_trace_engine::IndexPhase;

use crate::components::{StatusCapsuleExt, TokenUiExt};
use crate::state::TokenTraceApp;
use crate::theme::TokenPalette;

/// Paints deterministic Orbital Telemetry radar artwork (concentric orbital rings, precision
/// crosshair graduation ticks, 4-stop orbital prism satellite nodes, and a semantic core beacon)
/// with zero continuous idle repaints.
pub fn paint_orbital_radar_artwork(
    p: &mut Painter<'_>,
    accent: Color,
    icon: IconName,
    palette: &TokenPalette,
) {
    let (w, h) = p.size();
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let max_r = (w.min(h) * 0.5 - 4.0).max(16.0);
    let r_outer = max_r * 0.92;
    let r_mid = max_r * 0.66;
    let r_inner = max_r * 0.40;

    // 1. Subtle layered ambient orbital glow
    p.rounded(
        Rect::new(cx - r_outer, cy - r_outer, r_outer * 2.0, r_outer * 2.0),
        r_outer,
        accent.alpha(if palette.is_dark { 0.05 } else { 0.04 }),
    );
    p.rounded(
        Rect::new(cx - r_mid, cy - r_mid, r_mid * 2.0, r_mid * 2.0),
        r_mid,
        accent.alpha(if palette.is_dark { 0.07 } else { 0.05 }),
    );

    // 2. Precision crosshair axes & 8 outer orbital graduation ticks
    let axis_color = palette
        .grid_line
        .alpha(if palette.is_dark { 0.90 } else { 0.95 });
    p.line((cx - max_r, cy), (cx - r_inner - 2.0, cy), 0.85, axis_color);
    p.line((cx + r_inner + 2.0, cy), (cx + max_r, cy), 0.85, axis_color);
    p.line((cx, cy - max_r), (cx, cy - r_inner - 2.0), 0.85, axis_color);
    p.line((cx, cy + r_inner + 2.0), (cx, cy + max_r), 0.85, axis_color);

    let tick_color = palette
        .border_strong
        .alpha(if palette.is_dark { 0.70 } else { 0.85 });
    for step in 0..8 {
        let angle = (step as f32) * std::f32::consts::FRAC_PI_4;
        let (sin, cos) = angle.sin_cos();
        let inner_t = r_outer - 3.5;
        let outer_t = r_outer + 2.5;
        p.line(
            (cx + inner_t * cos, cy + inner_t * sin),
            (cx + outer_t * cos, cy + outer_t * sin),
            1.0,
            tick_color,
        );
    }

    // 3. Three concentric orbital telemetry rings
    p.circle(
        (cx, cy),
        r_outer,
        1.0,
        palette
            .border_strong
            .alpha(if palette.is_dark { 0.55 } else { 0.70 }),
    );
    p.circle(
        (cx, cy),
        r_mid,
        1.0,
        accent.alpha(if palette.is_dark { 0.38 } else { 0.32 }),
    );
    p.circle(
        (cx, cy),
        r_inner,
        1.15,
        accent.alpha(if palette.is_dark { 0.60 } else { 0.48 }),
    );

    // 4. Four-color orbital prism satellite nodes anchored along the concentric rings
    let prism = palette.prism_stops();
    let satellites: [(f32, f32, Color); 4] = [
        (r_outer, -0.62, prism[0]),
        (r_mid, 0.72, prism[1]),
        (r_outer, 2.28, prism[2]),
        (r_mid, 3.68, prism[3]),
    ];
    for (orbit_r, angle, color) in satellites {
        let (sin, cos) = angle.sin_cos();
        let sx = cx + orbit_r * cos;
        let sy = cy + orbit_r * sin;
        p.rounded(
            Rect::new(sx - 4.8, sy - 4.8, 9.6, 9.6),
            4.8,
            color.alpha(if palette.is_dark { 0.28 } else { 0.22 }),
        );
        p.rounded(Rect::new(sx - 2.6, sy - 2.6, 5.2, 5.2), 2.6, color);
    }

    // 5. Center semantic beacon medallion with crisp status icon
    let core_r = (r_inner * 0.80).clamp(13.0, 17.0);
    p.rounded(
        Rect::new(cx - core_r, cy - core_r, core_r * 2.0, core_r * 2.0),
        core_r,
        palette.surface_elevated,
    );
    p.rounded(
        Rect::new(
            cx - (core_r - 1.5),
            cy - (core_r - 1.5),
            (core_r - 1.5) * 2.0,
            (core_r - 1.5) * 2.0,
        ),
        core_r - 1.5,
        accent.alpha(if palette.is_dark { 0.16 } else { 0.11 }),
    );
    p.circle((cx, cy), core_r, 1.25, accent.alpha(0.72));

    let icon_sz = 17.0_f32;
    p.icon(
        icon,
        Rect::new(cx - icon_sz * 0.5, cy - icon_sz * 0.5, icon_sz, icon_sz),
        accent,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_orbital_empty_hero(
    ui: &mut Ui<'_>,
    palette: &TokenPalette,
    accent: Color,
    use_prism: bool,
    status_label: &str,
    radar_aria: &str,
    icon: IconName,
    title: &str,
    description: &str,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let palette_copy = *palette;
    ui.column().fill().center().p(32).children(|ui| {
        let mut card = ui
            .telemetry_surface(palette)
            .w(480)
            .px(28.0)
            .py(26.0)
            .gap(14.0)
            .rounded(12.0);
        card = if use_prism {
            card.prism_bar()
        } else {
            card.accent_bar(accent)
        };

        card.children(|ui| {
            ui.column().w_fill().gap(12).items_center().children(|ui| {
                ui.canvas(112, 112)
                    .pointer_events_none()
                    .aria_role(Role::Image)
                    .aria_label(radar_aria)
                    .paint(move |p| paint_orbital_radar_artwork(p, accent, icon, &palette_copy));

                ui.status_capsule(status_label, accent)
                    .with_dot()
                    .compact(true);

                ui.text(title)
                    .text_size(16.0)
                    .font_semibold()
                    .text_color(palette.text_primary);

                ui.text(description)
                    .text_size(12.5)
                    .text_color(palette.text_secondary);

                body(ui);
            });
        });
    });
}

/// Renders one of the 4 contextual empty/loading states when the workspace has no rows to show.
/// Returns `true` if an empty/loading state was rendered (caller should skip normal tab content).
pub fn render_empty_or_loading_if_needed(
    ui: &mut Ui<'_>,
    app: &mut TokenTraceApp,
    palette: &TokenPalette,
) -> bool {
    // State 1: Initial background indexing in progress
    if app.is_initial_indexing() {
        let progress = app.indexing_progress.unwrap();
        let phase_text = match progress.phase {
            IndexPhase::Discovering => "正在扫描本地 AI Harness 存储目录...",
            IndexPhase::HydratingCache => "正在加载本地增量索引缓存...",
            IndexPhase::Parsing => "正在并行解析本地会话日志 (零侵入只读)...",
            IndexPhase::Finalizing => "正在去重并计算缓存命中率与吞吐量统计...",
            IndexPhase::Ready => "索引完成",
        };
        let fraction = if progress.total_sources > 0 {
            (progress.processed_sources as f64 / progress.total_sources as f64).clamp(0.0, 1.0)
        } else {
            0.15
        };
        let counter = if progress.total_sources > 0 {
            format!(
                "已处理 {} / {} 个源文件（缓存命中 {} · 新解析 {}）",
                progress.processed_sources,
                progress.total_sources,
                progress.cached_sources,
                progress.parsed_sources
            )
        } else {
            "正在发现本地 SQLite 与 Protobuf 会话源...".to_string()
        };

        render_orbital_empty_hero(
            ui,
            palette,
            palette.prism_cyan,
            true,
            "后台索引中",
            "遥测索引星轨雷达图",
            IconName::Database,
            "正在索引本地遥测数据",
            phase_text,
            |ui| {
                ui.column()
                    .w_fill()
                    .pt(4)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.progress(fraction).w_fill();
                        ui.row().gap(6).items_center().children(|ui| {
                            if ui.theme().motion > 0.0 {
                                ui.spinner().size(13);
                            }
                            ui.text(&counter).text_size(11.5).muted().tabular_nums(true);
                        });
                    });
            },
        );
        return true;
    }

    // State 2: Active Harness not detected & zero records indexed
    if app.snapshot.requests.is_empty() && !app.snapshot.has_detected_harness() {
        let mut open_settings = false;
        let mut trigger_rescan = false;

        render_orbital_empty_hero(
            ui,
            palette,
            palette.prism_blue,
            true,
            "等待本地数据源",
            "未检测到 Harness 星轨雷达图",
            IconName::FolderOpen,
            "未检测到 Google Antigravity 本地数据",
            "未在默认路径（~/.gemini/antigravity、~/.gemini/antigravity-cli）找到可读会话记录。您可以手动配置自定义扫描目录，Token Trace 全程严格只读。",
            |ui| {
                ui.row().pt(4).gap(8).items_center().children(|ui| {
                    if ui
                        .button("配置自定义扫描目录")
                        .primary()
                        .icon(IconName::Settings)
                        .clicked()
                    {
                        open_settings = true;
                    }
                    if ui
                        .button("重新扫描")
                        .outline()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        trigger_rescan = true;
                    }
                });
            },
        );

        if open_settings {
            ui.open_dialog("settings");
        }
        if trigger_rescan {
            app.trigger_refresh();
        }
        return true;
    }

    // If rows are visible, render normal tab content
    if !app.view.filtered_indices.is_empty() {
        return false;
    }

    // State 3: Zero requests in selected time range, while historical matching records exist
    if app.view.has_records_outside_time_range {
        let range_label = if let Some(slice) = &app.filter.time_slice {
            format!("时间切片 {}", slice.label)
        } else {
            app.filter.time_range.label_zh().to_string()
        };
        let title = format!("当前时间范围（{range_label}）暂无请求记录");
        let mut switch_to: Option<TimeRangePreset> = None;
        let mut clear_slice = false;
        let has_slice = app.filter.time_slice.is_some();

        render_orbital_empty_hero(
            ui,
            palette,
            palette.prism_violet,
            false,
            "时间窗口无记录",
            "空时间范围星轨雷达图",
            IconName::Clock,
            &title,
            "本地历史库中存在符合条件的遥测记录，可一键扩展时间窗口立即查看。",
            |ui| {
                ui.row().pt(4).gap(8).items_center().children(|ui| {
                    if has_slice
                        && ui
                            .button("清除时间切片")
                            .primary()
                            .icon(IconName::Close)
                            .clicked()
                    {
                        clear_slice = true;
                    }
                    if ui
                        .button("切换至近 30 天")
                        .when(!has_slice, |b| b.primary())
                        .when(has_slice, |b| b.outline())
                        .clicked()
                    {
                        switch_to = Some(TimeRangePreset::Last30d);
                    }
                    if ui.button("切换至全部时间").outline().clicked() {
                        switch_to = Some(TimeRangePreset::All);
                    }
                });
            },
        );

        if clear_slice {
            app.filter.time_slice = None;
            app.rebuild_view_slice();
        } else if let Some(preset) = switch_to {
            app.filter.time_slice = None;
            app.filter.time_range = preset;
            app.rebuild_view_slice();
        }
        return true;
    }

    // State 4: Zero matches for active filters/search (or detected harness has 0 parsed requests)
    if !app.snapshot.requests.is_empty() {
        let mut reset_all = false;
        render_orbital_empty_hero(
            ui,
            palette,
            palette.warning,
            false,
            "筛选结果为空",
            "筛选无匹配星轨雷达图",
            IconName::Filter,
            "当前筛选条件无匹配请求",
            "尝试移除部分模型、项目、范围或关键词约束，或一键重置所有筛选条件。",
            |ui| {
                ui.row().pt(4).gap(8).items_center().children(|ui| {
                    if ui
                        .button("重置全部筛选")
                        .primary()
                        .icon(IconName::RotateCcw)
                        .clicked()
                    {
                        reset_all = true;
                    }
                });
            },
        );
        if reset_all {
            app.filter.reset_non_time_filters();
            app.rebuild_view_slice();
            if app.view.filtered_indices.is_empty() && app.view.has_records_outside_time_range {
                app.filter.time_range = TimeRangePreset::All;
                app.rebuild_view_slice();
            }
        }
        return true;
    }

    // Fallback when harness root exists on disk but contains 0 recorded LLM generations yet
    let mut open_settings = false;
    let mut trigger_rescan = false;
    render_orbital_empty_hero(
        ui,
        palette,
        palette.success,
        true,
        "实时监听待命中",
        "零请求目录星轨雷达图",
        IconName::Database,
        "已检测到数据目录，但尚未记录到 LLM 请求",
        "开始一次 AI 会话后 Token Trace 将在 2 秒内自动捕获，或添加其他存储路径。",
        |ui| {
            ui.row().pt(4).gap(8).items_center().children(|ui| {
                if ui
                    .button("重新扫描")
                    .primary()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    trigger_rescan = true;
                }
                if ui.button("配置自定义扫描目录").outline().clicked() {
                    open_settings = true;
                }
            });
        },
    );
    if open_settings {
        ui.open_dialog("settings");
    }
    if trigger_rescan {
        app.trigger_refresh();
    }
    true
}
