use cpui::{IconName, Rect, Side, Tone, Ui};
use token_trace_core::{
    HarnessCategory, HarnessId, ImplementationStatus, SubSource, format_compact_count,
    harnesses_by_category,
};

use crate::state::{SidebarNav, TokenTraceApp};
use crate::theme::TokenPalette;

/// Renders the fixed left navigation sidebar with `全部 Harness`, detected harnesses
/// (`Google Antigravity` + `Desktop`/`CLI` sub-source breakdown), and `支持列表 (1 / 25)`.
pub fn render_sidebar(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let total_reqs = app.snapshot.requests.len();
    let total_tokens: u64 = app
        .snapshot
        .harness_summaries
        .iter()
        .map(|h| h.total_tokens)
        .sum();
    let summaries = app.snapshot.harness_summaries.clone();

    let mut nav = app.sidebar_nav();
    let prev_nav = nav;
    let mut open_catalog = false;

    ui.column()
        .w(212)
        .h_fill()
        .bg(palette.sidebar_bg)
        .border(1, palette.border_subtle)
        .p(10)
        .gap(6)
        .children(|ui| {
            ui.sidebar_label("数据源导航");

            ui.sidebar_item(&mut nav, SidebarNav::AllHarnesses, "全部 Harness")
                .icon(IconName::Layers)
                .badge(format_compact_count(total_reqs as u64, unit));

            if total_tokens > 0 {
                ui.row().w_fill().px(10).pb(2).children(|ui| {
                    ui.text(format!(
                        "累计 {} Token · {} 会话",
                        format_compact_count(total_tokens, unit),
                        app.snapshot.sessions.len()
                    ))
                    .text_size(11.0)
                    .muted()
                    .tabular_nums(true)
                    .truncate();
                });
            }

            ui.separator();
            ui.sidebar_label("已检测 Harness");

            let detected_any = summaries.iter().any(|s| s.detected);
            if !detected_any {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .bg(palette.surface_elevated)
                    .rounded(7)
                    .children(|ui| {
                        ui.text("未检测到本地 Harness")
                            .text_sm()
                            .font_medium()
                            .text_color(palette.text_secondary);
                        ui.text("可在设置中添加自定义数据目录")
                            .text_size(11.0)
                            .muted();
                    });
            } else {
                for summary in &summaries {
                    if !summary.detected {
                        continue;
                    }
                    let harness_name = summary.harness.display_name();
                    let badge_text = format_compact_count(summary.total_requests as u64, unit);
                    ui.key(summary.harness.slug(), |ui| {
                        ui.sidebar_item(
                            &mut nav,
                            SidebarNav::Harness(summary.harness),
                            harness_name,
                        )
                        .icon(IconName::Cpu)
                        .badge(badge_text);

                        ui.row().w_fill().pl(28).pr(8).pb(2).children(|ui| {
                            ui.text(format!(
                                "{} Token · {} 会话",
                                format_compact_count(summary.total_tokens, unit),
                                summary.session_count
                            ))
                            .text_size(10.5)
                            .muted()
                            .tabular_nums(true)
                            .truncate();
                        });

                        // Render nested sub-source rows (Desktop / CLI / IDE / Custom)
                        if !summary.sub_source_counts.is_empty() {
                            ui.column().w_fill().pl(14).gap(2).children(|ui| {
                                for (&sub, &count) in &summary.sub_source_counts {
                                    let sub_label = match sub {
                                        SubSource::Desktop => "Desktop (App)",
                                        SubSource::Cli => "CLI 终端",
                                        SubSource::Ide => "IDE 客户端",
                                        SubSource::Acp => "ACP 代理",
                                        SubSource::Custom => "自定义目录",
                                    };
                                    let icon = match sub {
                                        SubSource::Cli => IconName::Terminal,
                                        SubSource::Ide => IconName::Code,
                                        _ => IconName::Monitor,
                                    };
                                    ui.sidebar_item(
                                        &mut nav,
                                        SidebarNav::HarnessSubSource(summary.harness, sub),
                                        sub_label,
                                    )
                                    .icon(icon)
                                    .badge(format_compact_count(count as u64, unit));
                                }
                            });
                        }
                    });
                }
            }

            ui.spacer();
            ui.separator();

            // Catalog trigger (keeps 24 planned harnesses out of sidebar clutter)
            if ui
                .button("支持列表 (1 / 25)")
                .outline()
                .small()
                .icon(IconName::Compass)
                .w_fill()
                .clicked()
            {
                open_catalog = true;
            }

            // Local privacy & read-only indicator
            ui.row()
                .w_fill()
                .px(6)
                .pt(2)
                .gap(6)
                .items_center()
                .children(|ui| {
                    let ok_color = palette.success;
                    ui.canvas(8, 8).pointer_events_none().paint(|p| {
                        let (w, h) = p.size();
                        if w <= 1.0 || h <= 1.0 {
                            return;
                        }
                        p.rounded(Rect::new(0.0, 0.0, w, h), 4.0, ok_color);
                    });
                    ui.text("100% 本地只读 · 零侵入")
                        .text_size(11.0)
                        .muted()
                        .truncate();
                });
        });

    if nav != prev_nav {
        app.apply_sidebar_nav(nav);
    }
    if open_catalog {
        ui.open_dialog("harness-catalog");
    }
}

/// Renders the right-side 25-Harness Support Catalog modal sheet grouping all README.md harnesses.
pub fn render_harness_catalog_sheet(
    ui: &mut Ui<'_>,
    app: &mut TokenTraceApp,
    palette: &TokenPalette,
) {
    let detected_set: std::collections::HashSet<HarnessId> = app
        .snapshot
        .harness_summaries
        .iter()
        .filter(|h| h.detected)
        .map(|h| h.harness)
        .collect();

    let mut close_requested = false;
    let mut select_harness: Option<HarnessId> = None;

    ui.sheet("harness-catalog")
        .title("支持列表 (1 / 25)")
        .description(
            "所有本地 AI Harness 适配状态、能力矩阵与默认数据目录（来自 README.md 路线图）",
        )
        .side(Side::Right)
        .size(560)
        .children(|ui| {
            // Summary header bar + active Google Antigravity spotlight
            ui.column()
                .w_fill()
                .p(12)
                .gap(8)
                .bg(palette
                    .accent
                    .alpha(if palette.is_dark { 0.11 } else { 0.06 }))
                .border(1, palette.accent.alpha(0.38))
                .rounded(9)
                .children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.badge("已支持 1").success();
                        ui.badge("规划中 24").tone(Tone::Neutral);
                        ui.text("Google Antigravity (v0.1 全量支持)")
                            .font_semibold()
                            .text_color(palette.text_primary);
                        ui.spacer();
                        if detected_set.contains(&HarnessId::GoogleAntigravity) {
                            ui.badge("本机已检测").primary();
                        }
                    });
                    ui.flow().w_fill().gap(4).children(|ui| {
                        for cap in [
                            "Token 拆分",
                            "缓存命中与异常",
                            "思考链",
                            "TTFT / 生成速度",
                            "子代理归因",
                            "上下文压缩",
                            "路由变体",
                            "实时 WAL 监听",
                        ] {
                            ui.badge(cap).tone(Tone::Accent);
                        }
                    });
                });

            ui.scroll()
                .fill()
                .scrollbar_gutter()
                .gap(14)
                .children(|ui| {
                    for category in HarnessCategory::ALL {
                        let items: Vec<_> = harnesses_by_category(category).collect();
                        let icon = match category {
                            HarnessCategory::Cli => IconName::Terminal,
                            HarnessCategory::IdeDesktop => IconName::Monitor,
                            HarnessCategory::IdeExtension => IconName::Plug,
                        };

                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                ui.icon(icon).size(14).text_color(palette.accent);
                                ui.text(format!(
                                    "{} ({})",
                                    category.display_name_zh(),
                                    items.len()
                                ))
                                .font_semibold()
                                .text_color(palette.text_primary);
                            });

                            for desc in items {
                                let is_active = desc.status == ImplementationStatus::Active;
                                let is_detected = detected_set.contains(&desc.id);
                                let card_bg = if is_active {
                                    palette
                                        .accent
                                        .alpha(if palette.is_dark { 0.10 } else { 0.06 })
                                } else {
                                    palette.surface
                                };
                                let border_c = if is_active {
                                    palette.accent.alpha(0.45)
                                } else {
                                    palette.border
                                };

                                ui.column()
                                    .w_fill()
                                    .p(10)
                                    .gap(6)
                                    .bg(card_bg)
                                    .border(1, border_c)
                                    .rounded(8)
                                    .children(|ui| {
                                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                                            ui.text(desc.display_name)
                                                .font_semibold()
                                                .text_color(palette.text_primary);
                                            if is_active {
                                                ui.badge("已支持").success();
                                                if is_detected {
                                                    ui.badge("本机已检测").primary();
                                                }
                                            } else {
                                                ui.badge("规划中").tone(Tone::Neutral);
                                            }
                                            ui.spacer();
                                            if is_active
                                                && ui.button("查看数据").small().outline().clicked()
                                            {
                                                select_harness = Some(desc.id);
                                                close_requested = true;
                                            }
                                        });

                                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                                            ui.text("默认路径:").text_size(11.0).muted();
                                            ui.text(desc.default_locations_hint)
                                                .text_size(11.0)
                                                .mono()
                                                .text_color(palette.text_secondary)
                                                .truncate();
                                        });

                                        if is_active {
                                            ui.flow().w_fill().gap(4).children(|ui| {
                                                for cap in [
                                                    "Token 拆分",
                                                    "缓存命中与异常",
                                                    "思考链",
                                                    "TTFT / 生成速度",
                                                    "子代理归因",
                                                    "上下文压缩",
                                                    "路由变体",
                                                    "实时 WAL 监听",
                                                ] {
                                                    ui.badge(cap).tone(Tone::Accent);
                                                }
                                            });
                                        }
                                    });
                            }
                        });
                    }
                });

            ui.row().w_fill().pt(8).justify_end().children(|ui| {
                if ui.button("关闭").outline().small().clicked() {
                    close_requested = true;
                }
            });
        });

    if let Some(hid) = select_harness {
        app.apply_sidebar_nav(SidebarNav::Harness(hid));
    }
    if close_requested {
        ui.close_dialog("harness-catalog");
    }
}
