use std::sync::Arc;

use cpui::{IconName, Rect, Side, Tone, Ui};
use token_trace_core::{
    HarnessCategory, HarnessDescriptor, HarnessId, ImplementationStatus, SubSource,
    format_compact_count, harnesses_by_category,
};

use crate::components::{StatusCapsuleExt, TokenUiExt};
use crate::state::{SidebarNav, TokenTraceApp};
use crate::theme::TokenPalette;

/// Expanded navigation sidebar logical width.
pub const SIDEBAR_EXPANDED_W: f32 = 204.0;
/// Collapsed compact icon-rail logical width.
pub const SIDEBAR_COLLAPSED_W: f32 = 56.0;

/// Renders the animated collapsible left navigation sidebar switching smoothly between full
/// navigation (`204px`) and a compact icon rail (`56px`) via `ui.animate`, keeping all sources
/// and `支持列表 (1 / 25)` accessible with descriptive Chinese tooltips.
pub fn render_sidebar(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let snapshot = Arc::clone(&app.snapshot);
    let total_reqs = snapshot.requests.len();
    let total_tokens: u64 = snapshot
        .harness_summaries
        .iter()
        .map(|h| h.total_tokens)
        .sum();
    let summaries = &snapshot.harness_summaries;

    let collapsed = app.settings.sidebar_collapsed;
    let t = ui.animate("sidebar-collapse", if collapsed { 0.0 } else { 1.0 });
    let sidebar_w = SIDEBAR_COLLAPSED_W + (SIDEBAR_EXPANDED_W - SIDEBAR_COLLAPSED_W) * t;
    let show_expanded = t >= 0.45;

    let mut nav = app.sidebar_nav();
    let prev_nav = nav;
    let mut open_catalog = false;
    let mut toggle_collapse = false;

    let mut root = ui
        .column()
        .w(sidebar_w)
        .h_fill()
        .bg(palette.sidebar_bg)
        .border(1, palette.border_subtle)
        .px(if show_expanded { 10 } else { 8 })
        .py(10)
        .gap(6);

    if !show_expanded {
        root = root.items_center();
    }

    root.children(|ui| {
        if show_expanded {
            // Header row with section label + collapse toggle button
            ui.row().w_fill().items_center().children(|ui| {
                ui.sidebar_label("数据源导航");
                ui.spacer();
                if ui
                    .button("收起侧边栏")
                    .ghost()
                    .small()
                    .icon(IconName::CollapseLeft)
                    .icon_only()
                    .tooltip("收起侧边栏 (⌘B / Ctrl+B)")
                    .aria_label("收起侧边栏")
                    .clicked()
                {
                    toggle_collapse = true;
                }
            });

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
                ui.telemetry_surface(palette)
                    .sunken()
                    .p(10.0)
                    .gap(4.0)
                    .rounded(7.0)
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
                for summary in summaries {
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
                                    let (sub_label, icon) = sub_source_presentation(sub);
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
        } else {
            // Compact icon-rail state (`56px`): every icon-only button carries a descriptive
            // Chinese tooltip and accessible label.
            if ui
                .button("展开侧边栏")
                .ghost()
                .small()
                .icon(IconName::CollapseRight)
                .icon_only()
                .tooltip("展开侧边栏 (⌘B / Ctrl+B)")
                .aria_label("展开侧边栏")
                .clicked()
            {
                toggle_collapse = true;
            }

            let all_active = nav == SidebarNav::AllHarnesses;
            let all_tooltip = format!(
                "全部 Harness · {} 条请求 · {} Token",
                format_compact_count(total_reqs as u64, unit),
                format_compact_count(total_tokens, unit)
            );
            let all_btn = ui
                .button("全部 Harness")
                .icon(IconName::Layers)
                .icon_only()
                .small()
                .tooltip(all_tooltip)
                .aria_label("全部 Harness");
            let all_clicked = if all_active {
                all_btn.primary().clicked()
            } else {
                all_btn.ghost().clicked()
            };
            if all_clicked {
                nav = SidebarNav::AllHarnesses;
            }

            ui.separator();

            for summary in summaries {
                if !summary.detected {
                    continue;
                }
                let harness_name = summary.harness.display_name();
                let h_active = nav == SidebarNav::Harness(summary.harness);
                let h_tooltip = format!(
                    "{} · {} 条请求 · {} Token",
                    harness_name,
                    format_compact_count(summary.total_requests as u64, unit),
                    format_compact_count(summary.total_tokens, unit)
                );
                ui.key(("rail", summary.harness.slug()), |ui| {
                    let btn = ui
                        .button(harness_name)
                        .icon(IconName::Cpu)
                        .icon_only()
                        .small()
                        .tooltip(h_tooltip)
                        .aria_label(harness_name);
                    let clicked = if h_active {
                        btn.primary().clicked()
                    } else {
                        btn.ghost().clicked()
                    };
                    if clicked {
                        nav = SidebarNav::Harness(summary.harness);
                    }

                    for (&sub, &count) in &summary.sub_source_counts {
                        let (sub_label, icon) = sub_source_presentation(sub);
                        let sub_active = nav == SidebarNav::HarnessSubSource(summary.harness, sub);
                        let sub_tooltip = format!(
                            "{harness_name} · {sub_label} · {} 条请求",
                            format_compact_count(count as u64, unit)
                        );
                        let s_btn = ui
                            .button(sub_label)
                            .icon(icon)
                            .icon_only()
                            .small()
                            .tooltip(sub_tooltip)
                            .aria_label(sub_label);
                        let s_clicked = if sub_active {
                            s_btn.primary().clicked()
                        } else {
                            s_btn.ghost().clicked()
                        };
                        if s_clicked {
                            nav = SidebarNav::HarnessSubSource(summary.harness, sub);
                        }
                    }
                });
            }

            ui.spacer();
            ui.separator();

            if ui
                .button("支持列表 (1 / 25)")
                .outline()
                .small()
                .icon(IconName::Compass)
                .icon_only()
                .tooltip("支持列表 (1 / 25) — 查看全部本地 AI Harness 适配状态")
                .aria_label("支持列表 (1 / 25)")
                .clicked()
            {
                open_catalog = true;
            }

            // Compact green privacy dot with tooltip
            let ok_color = palette.success;
            let dot_resp = ui.canvas(10, 10).paint(|p| {
                let (w, h) = p.size();
                if w <= 1.0 || h <= 1.0 {
                    return;
                }
                p.rounded(Rect::new(1.0, 1.0, w - 2.0, h - 2.0), 4.0, ok_color);
            });
            ui.tooltip(&dot_resp, "100% 本地只读 · 零侵入");
        }
    });

    if toggle_collapse {
        app.toggle_sidebar_collapsed();
    }
    if nav != prev_nav {
        app.apply_sidebar_nav(nav);
    }
    if open_catalog {
        ui.open_dialog("harness-catalog");
    }
}

fn sub_source_presentation(sub: SubSource) -> (&'static str, IconName) {
    let label = match sub {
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
    (label, icon)
}

fn harness_catalog_meta(id: HarnessId) -> (&'static str, &'static str) {
    match id {
        HarnessId::ClaudeCode => (
            "anthropic claude terminal cli agent",
            "Anthropic 官方终端编程代理",
        ),
        HarnessId::CodexCli => ("openai codex terminal cli agent", "OpenAI 官方终端代码代理"),
        HarnessId::GeminiCli => (
            "google gemini terminal cli open source",
            "Google 开源终端 AI 代理",
        ),
        HarnessId::OpenCode => ("opencode sst go terminal tui cli", "开源多模型终端编码代理"),
        HarnessId::Aider => (
            "aider git pair programming terminal cli",
            "Git 深度集成终端结对编程代理",
        ),
        HarnessId::Goose => (
            "block square goose local ai agent cli",
            "Block 开源本地可扩展 AI 代理",
        ),
        HarnessId::Amp => (
            "sourcegraph amp coding agent cli",
            "Sourcegraph 编程代理 CLI",
        ),
        HarnessId::Pi => ("pi coding agent terminal cli", "轻量终端编程代理"),
        HarnessId::Crush => (
            "charmbracelet charm crush terminal tui cli",
            "Charm 出品终端 AI 编程助手",
        ),
        HarnessId::GitHubCopilotCli => (
            "github microsoft copilot terminal cli",
            "GitHub Copilot 终端命令行代理",
        ),
        HarnessId::QwenCode => (
            "alibaba qwen tongyi 通义千问 阿里 cli",
            "阿里通义千问代码终端代理",
        ),
        HarnessId::KimiCli => (
            "moonshot kimi 月之暗面 terminal cli",
            "月之暗面 Kimi 终端编程代理",
        ),
        HarnessId::FactoryDroid => (
            "factory droid autonomous engineering cli",
            "Factory Droid 自主工程代理",
        ),
        HarnessId::OpenClaw => (
            "openclaw multi channel local agent cli",
            "本地开源多通道 AI 代理",
        ),
        HarnessId::Cursor => (
            "anysphere cursor vs code ai ide desktop",
            "AI 原生代码编辑器与智能体 IDE",
        ),
        HarnessId::Windsurf => (
            "codeium cognition windsurf cascade ai ide desktop",
            "Codeium / Windsurf Cascade AI IDE",
        ),
        HarnessId::GoogleAntigravity => (
            "google antigravity desktop cli ide agentic",
            "Google Antigravity 全量实时遥测（Desktop + CLI）",
        ),
        HarnessId::CodexApp => (
            "openai codex macos desktop app client",
            "OpenAI Codex 桌面客户端应用",
        ),
        HarnessId::ZedAi => (
            "zed industries rust gpu ai editor ide",
            "高性能原生 Rust AI 代码编辑器",
        ),
        HarnessId::Trae => (
            "bytedance 字节跳动 trae ai ide desktop",
            "字节跳动 AI 原生开发环境",
        ),
        HarnessId::Cline => (
            "cline saoudrizwan vs code extension plugin",
            "开源自主编程 VS Code 扩展",
        ),
        HarnessId::RooCode => (
            "roo code roo-cline vs code extension plugin",
            "多角色自定义编程 VS Code 扩展",
        ),
        HarnessId::KiloCode => (
            "kilo code vs code jetbrains extension plugin",
            "开源 AI 编程 IDE 扩展",
        ),
        HarnessId::Continue => (
            "continue.dev vs code jetbrains extension plugin",
            "开源可定制 IDE 编程扩展",
        ),
        HarnessId::GitHubCopilotExtension => (
            "github microsoft copilot vs code jetbrains extension plugin",
            "VS Code / JetBrains 官方 Copilot 扩展",
        ),
    }
}

/// Returns whether a 25-Harness catalog descriptor matches an instant search query against its
/// display name, slug, vendor/host keywords, category name, default path hint, and summary.
pub fn harness_matches_catalog_query(desc: &HarnessDescriptor, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let (keywords, summary_zh) = harness_catalog_meta(desc.id);
    let status_kw = match desc.status {
        ImplementationStatus::Active => "已支持 active supported",
        ImplementationStatus::Planned => "规划中 planned roadmap",
    };
    let haystack = format!(
        "{} {} {} {} {} {} {}",
        desc.display_name,
        desc.slug,
        desc.default_locations_hint,
        desc.category.display_name_zh(),
        status_kw,
        keywords,
        summary_zh
    )
    .to_lowercase();

    trimmed
        .split_whitespace()
        .all(|tok| haystack.contains(&tok.to_lowercase()))
}

/// Renders the right-side 25-Harness Support Catalog modal sheet grouping all README.md harnesses.
pub fn render_harness_catalog_sheet(
    ui: &mut Ui<'_>,
    app: &mut TokenTraceApp,
    palette: &TokenPalette,
) {
    let mut close_requested = false;
    let mut clear_query = false;
    let mut select_harness: Option<HarnessId> = None;

    ui.sheet("harness-catalog")
        .title("支持列表 (1 / 25)")
        .description(
            "所有本地 AI Harness 适配状态、能力矩阵与默认数据目录（来自 README.md 路线图）",
        )
        .side(Side::Right)
        .size(560)
        .children(|ui| {
            let detected_set: std::collections::HashSet<HarnessId> = app
                .snapshot
                .harness_summaries
                .iter()
                .filter(|h| h.detected)
                .map(|h| h.harness)
                .collect();
            // Orbital summary banner + active Google Antigravity spotlight
            ui.telemetry_surface(palette)
                .prism_bar()
                .px(14.0)
                .py(12.0)
                .gap(8.0)
                .children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.status_capsule("已支持 1", palette.success)
                            .with_dot()
                            .compact(true);
                        ui.status_capsule("规划中 24", palette.text_secondary)
                            .compact(true);
                        ui.text("Google Antigravity (v0.1 全量支持)")
                            .font_semibold()
                            .text_color(palette.text_primary)
                            .truncate();
                        ui.spacer();
                        if detected_set.contains(&HarnessId::GoogleAntigravity) {
                            ui.status_capsule("本机已检测", palette.accent)
                                .with_dot()
                                .compact(true);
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

            // Instant keyword search bar across all 25 harnesses
            let current_query = app.harness_catalog_query.clone();
            let has_query = !current_query.trim().is_empty();
            let grouped_matches: Vec<(HarnessCategory, Vec<&HarnessDescriptor>)> =
                HarnessCategory::ALL
                    .into_iter()
                    .map(|cat| {
                        let items: Vec<_> = harnesses_by_category(cat)
                            .filter(|d| harness_matches_catalog_query(d, &current_query))
                            .collect();
                        (cat, items)
                    })
                    .collect();
            let total_matched: usize = grouped_matches.iter().map(|(_, v)| v.len()).sum();

            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text_input(&mut app.harness_catalog_query)
                    .placeholder("搜索 Harness 名称、厂商、CLI/IDE 宿主或默认路径...")
                    .icon(IconName::Search)
                    .clearable()
                    .w_fill()
                    .aria_label("搜索支持列表");
                if has_query {
                    ui.status_capsule(format!("匹配 {total_matched} / 25"), palette.accent)
                        .compact(true);
                }
            });

            ui.scroll()
                .fill()
                .scrollbar_gutter()
                .gap(14)
                .children(|ui| {
                    if total_matched == 0 {
                        ui.telemetry_surface(palette)
                            .elevated()
                            .p(20.0)
                            .gap(8.0)
                            .children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .gap(8)
                                    .items_center()
                                    .children(|ui| {
                                        ui.icon(IconName::Search)
                                            .size(22)
                                            .text_color(palette.text_muted);
                                        ui.text("未找到匹配的 AI Harness")
                                            .font_semibold()
                                            .text_color(palette.text_primary);
                                        ui.text("尝试搜索厂商（如 Anthropic / OpenAI / Google）、宿主（如 VS Code / JetBrains）或路径关键词。")
                                            .text_size(11.5)
                                            .muted();
                                        if ui
                                            .button("清空搜索")
                                            .outline()
                                            .small()
                                            .icon(IconName::RotateCcw)
                                            .clicked()
                                        {
                                            clear_query = true;
                                        }
                                    });
                            });
                    } else {
                        for (category, items) in grouped_matches {
                            if items.is_empty() {
                                continue;
                            }
                            let icon = match category {
                                HarnessCategory::Cli => IconName::Terminal,
                                HarnessCategory::IdeDesktop => IconName::Monitor,
                                HarnessCategory::IdeExtension => IconName::Plug,
                            };

                            ui.column().w_fill().gap(8).children(|ui| {
                                ui.section_header(
                                    format!("{} ({})", category.display_name_zh(), items.len()),
                                    palette,
                                )
                                .icon(icon)
                                .icon_color(palette.accent)
                                .title_size(13.0)
                                .show();

                                for desc in items {
                                    let is_active = desc.status == ImplementationStatus::Active;
                                    let is_detected = detected_set.contains(&desc.id);
                                    let (_, summary_zh) = harness_catalog_meta(desc.id);

                                    let mut card = ui
                                        .telemetry_surface(palette)
                                        .px(12.0)
                                        .py(10.0)
                                        .gap(6.0)
                                        .rounded(8.0);
                                    if is_active {
                                        card = card
                                            .accent_bar(palette.accent)
                                            .bg(palette.accent.alpha(if palette.is_dark {
                                                0.10
                                            } else {
                                                0.05
                                            }))
                                            .border_color(palette.accent.alpha(0.45));
                                    } else {
                                        card = card.hover_highlight();
                                    }

                                    card.children(|ui| {
                                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                                            ui.text(desc.display_name)
                                                .font_semibold()
                                                .text_color(palette.text_primary);
                                            if is_active {
                                                ui.status_capsule("已支持", palette.success)
                                                    .with_dot()
                                                    .compact(true);
                                                if is_detected {
                                                    ui.status_capsule("本机已检测", palette.accent)
                                                        .compact(true);
                                                }
                                            } else {
                                                ui.status_capsule(
                                                    "规划中",
                                                    palette.text_secondary,
                                                )
                                                .compact(true);
                                            }
                                            ui.spacer();
                                            if is_active
                                                && ui.button("查看数据").small().outline().clicked()
                                            {
                                                select_harness = Some(desc.id);
                                                close_requested = true;
                                            }
                                        });

                                        ui.text(summary_zh)
                                            .text_size(11.5)
                                            .text_color(palette.text_secondary)
                                            .truncate();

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
                    }
                });

            ui.row().w_fill().pt(8).justify_end().children(|ui| {
                if ui.button("关闭").outline().small().clicked() {
                    close_requested = true;
                }
            });
        });

    if clear_query {
        app.harness_catalog_query.clear();
    }
    if let Some(hid) = select_harness {
        app.apply_sidebar_nav(SidebarNav::Harness(hid));
    }
    if close_requested {
        ui.close_dialog("harness-catalog");
    }
}
