use std::sync::Arc;

use chrono::{Local, TimeZone};
use cpui::{IconName, Shortcut, Side, Sizing, Tone, Ui};
use token_trace_core::{
    ContextCategoryUsage, RequestRecord, RequestScope, RequestStatus, SpeedMode, TokenComposition,
    export_requests_json, format_cache_hit_rate, format_comma_u64, format_duration_ms, format_tps,
    format_usd,
};

use crate::charts::paint_token_composition_bar;
use crate::components::{
    COMMAND_PALETTE_DIALOG_ID, MicroBarExt, ShortcutPillExt, StatusCapsuleExt, TokenUiExt,
};
use crate::state::TokenTraceApp;
use crate::theme::{TokenPalette, anomaly_tone, routing_tone};

/// Renders the right-side Slide-Over Request Detail Inspector (`ui.sheet("request-detail")`).
pub fn render_request_detail_sheet(
    ui: &mut Ui<'_>,
    app: &mut TokenTraceApp,
    palette: &TokenPalette,
) {
    let sheet_active = ui.is_dialog_open("request-detail") || app.detail_sheet_requested;
    let total_rows = app.view.filtered_indices.len();
    let selected_row = if sheet_active { app.selected_row } else { None };
    let selected_req_id = if sheet_active {
        selected_row.and_then(|r| app.view.filtered_indices.get(r).copied())
    } else {
        None
    };
    let snapshot = sheet_active.then(|| Arc::clone(&app.snapshot));

    let mut step_delta: isize = 0;
    let mut filter_parent = false;
    let mut filter_this_session = false;
    let mut filter_this_model = false;
    let mut close_sheet = false;

    ui.sheet("request-detail")
        .title("请求详情检查器")
        .side(Side::Right)
        .size(520)
        .children(|ui| {
            let selected_req = snapshot
                .as_deref()
                .and_then(|s| selected_req_id.and_then(|id| s.request_by_id(id)));
            let Some(req) = selected_req else {
                ui.empty("未选择请求记录").icon(IconName::Info).description(
                    "点击请求列表中的任意行以查看完整 Token、上下文窗口、耗时与归属诊断。",
                );
                return;
            };

            let row_pos = selected_row.map(|i| i + 1).unwrap_or(0);
            let can_prev = selected_row.is_some_and(|i| i > 0);
            let can_next = selected_row.is_some_and(|i| i + 1 < total_rows);

            // Bracket keyboard stepping while Detail Inspector is open and no higher modal is active
            let higher_modal_open = ui.is_dialog_open(COMMAND_PALETTE_DIALOG_ID)
                || ui.is_dialog_open("settings")
                || ui.is_dialog_open("harness-catalog")
                || ui.is_dialog_open("auto-update");
            if !higher_modal_open {
                if can_prev && ui.shortcut_pressed(Shortcut::new('[')) {
                    step_delta = -1;
                } else if can_next && ui.shortcut_pressed(Shortcut::new(']')) {
                    step_delta = 1;
                }
            }

            // Header action strip: Prev [`[`] / Next [`]`] + Copy JSON
            ui.telemetry_surface(palette)
                .elevated()
                .px(10.0)
                .py(7.0)
                .rounded(8.0)
                .children(|ui| {
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text(format!("第 {row_pos} / {total_rows} 条"))
                            .text_sm()
                            .muted()
                            .tabular_nums(true);

                        ui.row().gap(3).items_center().children(|ui| {
                            if ui
                                .button("上一条")
                                .outline()
                                .small()
                                .icon(IconName::ChevronUp)
                                .disabled(!can_prev)
                                .tooltip("上一条请求 ([)")
                                .clicked()
                            {
                                step_delta = -1;
                            }
                            ui.shortcut_pill_text("[", palette).compact(true);
                        });

                        ui.row().gap(3).items_center().children(|ui| {
                            if ui
                                .button("下一条")
                                .outline()
                                .small()
                                .icon(IconName::ChevronDown)
                                .disabled(!can_next)
                                .tooltip("下一条请求 (])")
                                .clicked()
                            {
                                step_delta = 1;
                            }
                            ui.shortcut_pill_text("]", palette).compact(true);
                        });

                        ui.spacer();

                        ui.row().gap(4).items_center().children(|ui| {
                            if ui
                                .button("复制 JSON")
                                .ghost()
                                .small()
                                .icon(IconName::Copy)
                                .tooltip("复制完整请求 JSON 到剪贴板")
                                .clicked()
                            {
                                let json_payload = export_requests_json(&[req]).unwrap_or_default();
                                ui.copy_text(&json_payload);
                                ui.toast("已复制请求 JSON").success();
                            }
                        });
                    });
                });

            ui.scroll()
                .fill()
                .scrollbar_gutter()
                .gap(12)
                .children(|ui| {
                    // 1. Primary Header & Model / Cost summary card
                    render_summary_card(ui, req, palette, &mut filter_this_model);

                    // 2. Exact Comma-Separated Token Breakdown + Proportional Bar
                    render_token_breakdown_card(ui, req, palette);

                    // 3. Context Window Usage (when reported by gen_metadata.1.9.10)
                    if let Some(ref cw) = req.raw.context_window {
                        render_context_window_card(ui, cw, palette);
                    }

                    // 4. Timing & Throughput Forensics + Buffered Tail Flush Notice
                    render_timing_forensics_card(ui, req, palette);

                    // 5. Diagnostics: Cache Anomaly, Routing Details, Errors & Retries
                    if req.cache_anomaly.is_some()
                        || req.has_routing_change()
                        || req.has_error_or_retry()
                    {
                        render_diagnostics_card(ui, req, palette);
                    }

                    // 6. Session & Workspace Provenance
                    render_provenance_card(
                        ui,
                        req,
                        palette,
                        &mut filter_parent,
                        &mut filter_this_session,
                    );
                });

            ui.row()
                .w_fill()
                .pt(6)
                .gap(8)
                .items_center()
                .children(|ui| {
                    if ui.button("关闭 (Esc)").outline().small().clicked() {
                        close_sheet = true;
                    }
                    ui.spacer();
                    ui.row().gap(5).items_center().children(|ui| {
                        ui.shortcut_pill_text("[", palette).compact(true);
                        ui.shortcut_pill_text("]", palette).compact(true);
                        ui.text("快速切换请求").text_size(11.0).muted();
                    });
                });
        });

    if ui.dialog_dismissed("request-detail") {
        app.detail_sheet_requested = false;
    }

    if step_delta != 0 {
        app.step_selection(step_delta);
    }
    if let Some(req) = snapshot
        .as_deref()
        .and_then(|s| selected_req_id.and_then(|id| s.request_by_id(id)))
    {
        if filter_parent {
            app.filter_parent_session_of(req);
            ui.close_dialog("request-detail");
            app.detail_sheet_requested = false;
        } else if filter_this_session {
            app.filter.conversation_id = Some(req.raw.conversation_id.to_string());
            app.rebuild_view_slice();
        } else if filter_this_model {
            app.filter.model = Some(req.raw.requested_model.to_string());
            app.rebuild_view_slice();
        }
    }
    if close_sheet {
        ui.close_dialog("request-detail");
        app.detail_sheet_requested = false;
    }
}

fn render_summary_card(
    ui: &mut Ui<'_>,
    req: &RequestRecord,
    palette: &TokenPalette,
    filter_this_model: &mut bool,
) {
    let ts_text = Local
        .timestamp_millis_opt(req.raw.timestamp_ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "—".to_string());

    ui.telemetry_surface(palette)
        .prism_bar()
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            // Badges row
            ui.flow().w_fill().gap(6).children(|ui| {
                let status_tone = match req.raw.status {
                    RequestStatus::Success => Tone::Success,
                    RequestStatus::Error => Tone::Danger,
                    RequestStatus::Canceled => Tone::Warning,
                };
                ui.badge(req.raw.status.display_name_zh()).tone(status_tone);
                if req.raw.retries > 0 {
                    ui.badge(format!("↻{} 次重试", req.raw.retries)).warning();
                }
                ui.badge(req.raw.sub_source.short_badge())
                    .tone(Tone::Neutral);
                match req.raw.scope {
                    RequestScope::Subagent => {
                        let lbl = req
                            .raw
                            .subagent_type
                            .as_deref()
                            .map(|t| format!("子代理:{t}"))
                            .unwrap_or_else(|| "子代理".to_string());
                        ui.badge(lbl).primary();
                    }
                    RequestScope::Compaction => {
                        ui.badge("上下文压缩").warning();
                    }
                    RequestScope::Primary => {
                        ui.badge("主会话").tone(Tone::Neutral);
                    }
                }
                ui.badge(req.routing_status.display_name_zh())
                    .tone(routing_tone(req.routing_status));
                if req.model_switched {
                    ui.badge("⇄ 会话切换模型").warning();
                }
            });

            // Model title + filter shortcut
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8)
                .children(|ui| {
                    ui.text(req.raw.requested_model.as_ref())
                        .text_size(15.0)
                        .font_semibold()
                        .text_color(palette.text_primary)
                        .truncate();
                    if ui.button("按此模型筛选").ghost().small().clicked() {
                        *filter_this_model = true;
                    }
                });

            if let Some(resp) = req
                .raw
                .response_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    ui.text("实际返回 (responseModel):").text_size(11.5).muted();
                    ui.text(resp)
                        .text_size(11.5)
                        .mono()
                        .text_color(palette.text_secondary)
                        .truncate();
                });
            }

            // Timestamp + Cost + Cache Savings row (omit zero/unreported cost and savings)
            ui.row()
                .w_fill()
                .pt(4)
                .gap(12)
                .items_center()
                .children(|ui| {
                    ui.text(ts_text)
                        .text_size(11.5)
                        .mono()
                        .muted()
                        .tabular_nums(true);
                    ui.spacer();
                    if let Some(cost) = req.estimated_cost_usd.filter(|c| c.is_finite() && *c > 0.0)
                    {
                        ui.text(format!("等效费用 {}", format_usd(Some(cost))))
                            .text_size(12.0)
                            .font_medium()
                            .tabular_nums(true);
                    }
                    if let Some(saved) = req
                        .estimated_cache_savings_usd
                        .filter(|s| s.is_finite() && *s > 0.0)
                    {
                        ui.text(format!("省 {}", format_usd(Some(saved))))
                            .text_size(11.5)
                            .text_color(palette.success)
                            .tabular_nums(true);
                    }
                });
        });
}

fn render_token_breakdown_card(ui: &mut Ui<'_>, req: &RequestRecord, palette: &TokenPalette) {
    let t = &req.raw.tokens;
    if t.total_tokens() == 0 {
        return;
    }

    let comp = TokenComposition {
        cache_read: t.cache_read,
        uncached_input: t.bar_uncached_input(),
        thinking: t.thinking_tokens,
        visible_output: t.bar_visible_output(),
        total_tokens: t.total_tokens(),
    };
    let palette_copy = *palette;
    let show_cache_rate =
        req.cache_hit_rate.is_some_and(|r| r.is_finite() && r > 0.0) || req.cache_anomaly.is_some();

    ui.telemetry_surface(palette)
        .accent_bar(palette.prism_blue)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            ui.section_header("Token 精确明细", palette)
                .icon(IconName::Layers)
                .icon_color(palette.prism_blue)
                .title_size(13.5)
                .actions(|ui| {
                    if show_cache_rate {
                        let rate_color = palette.cache_rate_color(req.cache_hit_rate);
                        ui.text(format!(
                            "缓存命中率 {}",
                            format_cache_hit_rate(req.cache_hit_rate)
                        ))
                        .text_sm()
                        .font_semibold()
                        .text_color(rate_color)
                        .tabular_nums(true);
                    }
                });

            ui.canvas(Sizing::FILL, 10)
                .pointer_events_none()
                .paint(|p| paint_token_composition_bar(p, &comp, &palette_copy));

            let rows: [(&str, u64, cpui::Color, bool); 7] = [
                (
                    "未缓存输入 (Uncached Input)",
                    t.uncached_input,
                    palette.uncached_input,
                    false,
                ),
                (
                    "缓存读取 (Cache Read)",
                    t.cache_read,
                    palette.cache_read,
                    false,
                ),
                ("缓存写入 (Cache Write)", t.cache_write, palette.info, false),
                (
                    "思考链 (Thinking)",
                    t.thinking_tokens,
                    palette.thinking,
                    false,
                ),
                (
                    "可见输出 (Visible Output)",
                    t.visible_output_tokens,
                    palette.visible_output,
                    false,
                ),
                (
                    "总输出 (Total Output · 含思考)",
                    t.output_tokens,
                    palette.text_primary,
                    true,
                ),
                (
                    "总计 (Grand Total)",
                    t.total_tokens(),
                    palette.text_primary,
                    true,
                ),
            ];

            for (label, val, dot_color, bold) in rows.into_iter().filter(|(_, val, _, _)| *val > 0)
            {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            if !bold {
                                ui.canvas(7, 7).pointer_events_none().paint(|p| {
                                    let (w, h) = p.size();
                                    if w <= 1.0 || h <= 1.0 {
                                        return;
                                    }
                                    p.rounded(cpui::Rect::new(0.0, 0.0, w, h), 3.5, dot_color);
                                });
                            }
                            let lbl = ui.text(label).text_size(12.0);
                            if bold {
                                lbl.font_semibold().text_color(palette.text_primary);
                            } else {
                                lbl.text_color(palette.text_secondary);
                            }
                        });
                        let val_txt = ui
                            .text(format_comma_u64(val))
                            .text_size(12.0)
                            .mono()
                            .tabular_nums(true);
                        if bold {
                            val_txt.font_semibold().text_color(palette.text_primary);
                        } else {
                            val_txt.text_color(palette.text_primary);
                        }
                    });
            }
        });
}

fn category_has_positive_tokens(cat: &ContextCategoryUsage) -> bool {
    cat.tokens > 0 || cat.children.iter().any(category_has_positive_tokens)
}

fn render_context_window_card(
    ui: &mut Ui<'_>,
    cw: &token_trace_core::ContextWindowUsage,
    palette: &TokenPalette,
) {
    let has_positive_categories = cw.categories.iter().any(category_has_positive_tokens);
    if cw.used_tokens == 0 && !has_positive_categories {
        return;
    }

    let ratio = cw.utilization_ratio().unwrap_or(0.0);
    let pct_str = if cw.max_tokens > 0 {
        format!("{:.1}%", (ratio * 100.0).min(100.0))
    } else {
        "—".to_string()
    };
    let bar_color = if ratio >= 0.85 {
        palette.danger
    } else if ratio >= 0.65 {
        palette.warning
    } else {
        palette.accent
    };

    ui.telemetry_surface(palette)
        .accent_bar(palette.prism_cyan)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            ui.section_header("上下文窗口占用 (Context Window)", palette)
                .icon(IconName::Cpu)
                .icon_color(palette.prism_cyan)
                .title_size(13.5)
                .actions(|ui| {
                    ui.text(format!(
                        "{} / {} ({})",
                        format_comma_u64(cw.used_tokens),
                        format_comma_u64(cw.max_tokens),
                        pct_str
                    ))
                    .text_size(11.5)
                    .mono()
                    .font_semibold()
                    .text_color(bar_color)
                    .tabular_nums(true);
                });

            ui.micro_bar(ratio as f32, bar_color, palette.surface_sunken)
                .w_fill()
                .h(7.0)
                .rounded(3.5)
                .aria_label("上下文窗口总占用率");

            if has_positive_categories {
                ui.column().w_fill().pt(2).gap(5).children(|ui| {
                    for cat in &cw.categories {
                        render_context_category(ui, cat, cw.used_tokens, 0, palette);
                    }
                });
            }
        });
}

fn render_context_category(
    ui: &mut Ui<'_>,
    cat: &ContextCategoryUsage,
    used_total: u64,
    depth: usize,
    palette: &TokenPalette,
) {
    if !category_has_positive_tokens(cat) {
        return;
    }

    let indent = (depth as f32) * 12.0;
    ui.row()
        .w_fill()
        .pl(indent)
        .gap(8)
        .justify_between()
        .items_center()
        .children(|ui| {
            ui.text(cat.label.as_ref())
                .text_size(11.5)
                .text_color(if depth == 0 {
                    palette.text_secondary
                } else {
                    palette.text_muted
                })
                .w_fill()
                .truncate();
            if cat.tokens > 0 {
                let denom = used_total.max(cat.tokens).max(1);
                let share = (cat.tokens as f64 / denom as f64).clamp(0.0, 1.0) as f32;
                let fill = if depth == 0 {
                    palette.prism_cyan
                } else {
                    palette.accent
                };
                ui.row().gap(8).items_center().children(|ui| {
                    ui.micro_bar(share, fill, palette.surface_sunken)
                        .w(52.0)
                        .h(4.0)
                        .rounded(2.0)
                        .aria_label(format!("{} 占用占比", cat.label));
                    ui.text(format_comma_u64(cat.tokens))
                        .text_size(11.5)
                        .mono()
                        .text_color(palette.text_primary)
                        .tabular_nums(true);
                });
            }
        });
    for child in &cat.children {
        render_context_category(ui, child, used_total, depth + 1, palette);
    }
}

fn render_timing_forensics_card(ui: &mut Ui<'_>, req: &RequestRecord, palette: &TokenPalette) {
    let timing = &req.raw.timing;
    let speed = &req.speed;

    let mut tiles: Vec<(&'static str, String)> = Vec::with_capacity(6);
    if let Some(ms) = timing.ttft_ms.filter(|&v| v > 0) {
        tiles.push(("首字延迟 (TTFT)", format_duration_ms(Some(ms))));
    }
    if let Some(ms) = timing.streaming_ms.filter(|&v| v > 0) {
        tiles.push(("流式时长 (Streaming)", format_duration_ms(Some(ms))));
    }
    if let Some(ms) = timing.effective_duration_ms().filter(|&v| v > 0) {
        tiles.push(("总耗时 (Total)", format_duration_ms(Some(ms))));
    }
    if let Some(tps) = speed.stream_tps.filter(|v| v.is_finite() && *v > 0.0) {
        tiles.push(("Stream tok/s", format_tps(Some(tps))));
    }
    if let Some(tps) = speed.whole_tps.filter(|v| v.is_finite() && *v > 0.0) {
        tiles.push(("Whole tok/s", format_tps(Some(tps))));
    }
    if let Some(tps) = speed.display_tps.filter(|v| v.is_finite() && *v > 0.0) {
        tiles.push(("展示速度", format_tps(Some(tps))));
    }

    if tiles.is_empty() && !speed.buffered_tail {
        return;
    }

    let mode_label = match speed.mode {
        SpeedMode::Stream => "流式输出 (Stream)",
        SpeedMode::Whole => "整段耗时 (Whole)",
        SpeedMode::None => "无有效样本",
    };

    let accent_color = if speed.buffered_tail {
        palette.warning
    } else {
        palette.prism_violet
    };

    ui.telemetry_surface(palette)
        .accent_bar(accent_color)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            ui.section_header("时延与吞吐量诊断", palette)
                .icon(IconName::Clock)
                .icon_color(accent_color)
                .title_size(13.5)
                .actions(|ui| {
                    if speed.mode != SpeedMode::None || speed.buffered_tail {
                        ui.status_capsule(
                            mode_label,
                            if speed.buffered_tail {
                                palette.warning
                            } else {
                                palette.text_secondary
                            },
                        )
                        .compact(true)
                        .dot(speed.buffered_tail);
                    }
                });

            // Proportional TTFT vs Streaming waterfall (automatically omits when all timings are 0)
            ui.timing_waterfall(timing, speed, palette);

            if speed.buffered_tail {
                ui.row()
                    .w_fill()
                    .p(8)
                    .gap(8)
                    .bg(palette.warning.alpha(0.12))
                    .border(1, palette.warning.alpha(0.35))
                    .rounded(6)
                    .items_center()
                    .children(|ui| {
                        ui.icon(IconName::Warning)
                            .size(15)
                            .text_color(palette.warning);
                        ui.text("Buffered Tail Flush — 检测到尾部缓冲瞬时刷出，已自动回退至整段速度 (Whole tok/s) 以防虚高峰值。")
                            .text_size(11.5)
                            .text_color(palette.text_primary);
                    });
            }

            if !tiles.is_empty() {
                ui.grid_cols(3).w_fill().gap(8).children(|ui| {
                    for (label, value) in &tiles {
                        render_mini_stat(ui, label, value, palette);
                    }
                });
            }
        });
}

fn render_mini_stat(ui: &mut Ui<'_>, label: &str, value: &str, palette: &TokenPalette) {
    ui.column()
        .w_fill()
        .p(8)
        .gap(3)
        .bg(palette.surface_elevated)
        .border(1, palette.border_subtle)
        .rounded(6)
        .children(|ui| {
            ui.text(label).text_size(10.5).muted().truncate();
            ui.text(value)
                .text_size(12.5)
                .mono()
                .font_semibold()
                .text_color(palette.text_primary)
                .tabular_nums(true)
                .truncate();
        });
}

fn render_diagnostics_card(ui: &mut Ui<'_>, req: &RequestRecord, palette: &TokenPalette) {
    ui.telemetry_surface(palette)
        .accent_bar(palette.warning)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            ui.section_header("异常与路由诊断", palette)
                .icon(IconName::Alert)
                .icon_color(palette.warning)
                .title_size(13.5)
                .show();

            if let Some(ref anomaly) = req.cache_anomaly {
                let tone = anomaly_tone(anomaly.kind);
                let accent = if tone == Tone::Danger {
                    palette.danger
                } else {
                    palette.warning
                };
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .bg(accent.alpha(0.10))
                    .border(1, accent.alpha(0.32))
                    .rounded(7)
                    .children(|ui| {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.badge(anomaly.kind.display_name_zh()).tone(tone);
                            ui.text(format!(
                                "命中率 {:.1}% → {:.1}% · 间隔 {:.0}s",
                                anomaly.prev_hit_rate * 100.0,
                                anomaly.curr_hit_rate * 100.0,
                                anomaly.delta_secs
                            ))
                            .text_size(11.5)
                            .tabular_nums(true)
                            .text_color(palette.text_primary);
                        });
                        ui.text(&anomaly.explanation)
                            .text_size(11.5)
                            .text_color(palette.text_secondary);
                    });
            }

            if req.has_routing_change() {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .bg(palette.surface_elevated)
                    .rounded(7)
                    .children(|ui| {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.badge(req.routing_status.display_name_zh())
                                .tone(routing_tone(req.routing_status));
                            if let Some(ref prev) = req.previous_model {
                                ui.text(format!(
                                    "会话内切换: {prev} ⇄ {}",
                                    req.raw.requested_model
                                ))
                                .text_size(11.5)
                                .text_color(palette.text_primary);
                            }
                        });
                        if let Some(ref full) = req.raw.response_model_full {
                            ui.text(format!("完整后端标识: {full}"))
                                .text_size(11.0)
                                .mono()
                                .muted();
                        }
                    });
            }

            if let Some(ref err) = req.raw.error {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .bg(palette.danger.alpha(0.10))
                    .border(1, palette.danger.alpha(0.35))
                    .rounded(7)
                    .children(|ui| {
                        ui.text("错误信息 (Error)")
                            .text_size(11.5)
                            .font_semibold()
                            .text_color(palette.danger);
                        ui.text(err.as_ref())
                            .text_size(11.5)
                            .mono()
                            .text_color(palette.text_primary)
                            .selectable();
                    });
            }

            if !req.raw.retry_errors.is_empty() {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .bg(palette.warning.alpha(0.08))
                    .border(1, palette.warning.alpha(0.28))
                    .rounded(7)
                    .children(|ui| {
                        ui.text(format!("重试错误记录 ({})", req.raw.retry_errors.len()))
                            .text_size(11.5)
                            .font_semibold()
                            .text_color(palette.warning);
                        for (idx, msg) in req.raw.retry_errors.iter().enumerate() {
                            ui.text(format!("#{} {msg}", idx + 1))
                                .text_size(11.0)
                                .mono()
                                .text_color(palette.text_secondary);
                        }
                    });
            }
        });
}

fn render_provenance_card(
    ui: &mut Ui<'_>,
    req: &RequestRecord,
    palette: &TokenPalette,
    filter_parent: &mut bool,
    filter_this_session: &mut bool,
) {
    let has_parent = req.raw.parent_cascade_id.is_some()
        || req.raw.root_cascade_id.is_some()
        || req.raw.scope == RequestScope::Subagent;

    ui.telemetry_surface(palette)
        .accent_bar(palette.prism_pink)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .children(|ui| {
            ui.section_header("会话与工作区溯源", palette)
                .icon(IconName::GitBranch)
                .icon_color(palette.prism_pink)
                .title_size(13.5)
                .actions(|ui| {
                    if ui.button("过滤该会话").ghost().small().clicked() {
                        *filter_this_session = true;
                    }
                });

            render_kv_copy_row(ui, "会话标题", &req.session_title, false, palette);
            render_kv_copy_row(
                ui,
                "Conversation ID",
                &req.raw.conversation_id,
                true,
                palette,
            );
            render_kv_copy_row(ui, "Request Event ID", &req.raw.event_id, true, palette);

            if has_parent {
                ui.row()
                    .w_fill()
                    .p(8)
                    .gap(8)
                    .bg(palette.accent.alpha(0.09))
                    .border(1, palette.accent.alpha(0.28))
                    .rounded(7)
                    .items_center()
                    .children(|ui| {
                        ui.column().w_fill().gap(2).children(|ui| {
                            let sub_lbl = req.raw.subagent_type.as_deref().unwrap_or("子代理调用");
                            ui.text(format!("子代理归属: {sub_lbl}"))
                                .text_size(12.0)
                                .font_medium()
                                .text_color(palette.text_primary);
                            if let Some(ref pid) = req
                                .raw
                                .parent_cascade_id
                                .as_ref()
                                .or(req.raw.root_cascade_id.as_ref())
                            {
                                ui.text(format!("父级 ID: {pid}"))
                                    .text_size(11.0)
                                    .mono()
                                    .muted()
                                    .truncate();
                            }
                        });
                        if ui
                            .button("过滤父会话")
                            .primary()
                            .small()
                            .icon(IconName::Filter)
                            .clicked()
                        {
                            *filter_parent = true;
                        }
                    });
            }

            if !req.project_label.trim().is_empty() {
                render_kv_copy_row(ui, "项目", req.project_label.trim(), false, palette);
            }
            if let Some(ws) = req
                .workspace_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                render_kv_copy_row(ui, "工作区路径", ws, true, palette);
            }

            if let Some(branch) = req
                .git_branch
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("Git 分支").text_size(11.5).muted();
                        ui.badge(branch)
                            .icon(IconName::GitBranch)
                            .tone(Tone::Neutral);
                    });
            }

            if let Some(provider) = req
                .raw
                .api_provider
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                render_kv_copy_row(ui, "API Provider", provider, false, palette);
            }
            if let Some(tier) = req
                .raw
                .service_tier
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                render_kv_copy_row(ui, "Service Tier", tier, false, palette);
            }

            if !req.raw.source_path.trim().is_empty() {
                render_kv_copy_row(ui, "来源文件", req.raw.source_path.trim(), true, palette);
            }

            if req.raw.from_fallback {
                ui.badge("来源: transcript.jsonl 回退解析").warning();
            }
        });
}

fn render_kv_copy_row(
    ui: &mut Ui<'_>,
    label: &str,
    value: &str,
    copyable: bool,
    palette: &TokenPalette,
) {
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        ui.text(label).w(108).text_size(11.5).muted().truncate();
        let t = ui
            .text(value)
            .text_size(11.5)
            .w_fill()
            .text_color(palette.text_primary)
            .truncate();
        if copyable {
            t.mono().selectable();
            if ui
                .button(format!("复制 {label}"))
                .icon(IconName::Copy)
                .icon_only()
                .ghost()
                .small()
                .tooltip(format!("复制 {label}"))
                .aria_label(format!("复制 {label}"))
                .clicked()
            {
                ui.copy_text(value);
                ui.toast(format!("已复制 {label}")).success();
            }
        }
    });
}
