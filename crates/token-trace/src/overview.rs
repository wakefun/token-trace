use std::sync::Arc;
use std::time::Duration;

use cpui::{Align, Color, CursorIcon, IconName, Rect, Side, Sizing, Tone, Ui};
use token_trace_core::{
    ScopeFilter, TimeSliceFilter, format_cache_hit_rate, format_comma_u64, format_compact_count,
    format_duration_ms, format_tps, format_usd, slice_time_bounds,
};

use crate::charts::{
    compute_heatmap_vitals, health_slice_at_x, heatmap_cell_at_pos, heatmap_start_weekday_offset,
    micro_heatmap_bucket_at_x, paint_heatmap_371, paint_model_health_strip_interactive,
    paint_project_micro_heatmap_interactive, paint_token_composition_bar_interactive,
    paint_tree_guide, paint_trend_chart, token_segment_at_x, trend_bucket_at_x,
};
use crate::components::{
    MetricPillExt, MicroBarExt, SparklineExt, SparklineValueKind, StatusCapsuleExt, TokenUiExt,
    format_local_slice_window,
};
use crate::state::{ActiveTab, ChartMetric, TokenTraceApp};
use crate::theme::TokenPalette;

/// Renders Tab 1 (`数据概览`) inside a smooth vertical scroll viewport.
pub fn render_overview(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let ov = Arc::clone(&app.view.overview);
    let active_slice_label = app.filter.time_slice.as_ref().map(|s| s.label.clone());
    let active_slice_bounds = app
        .filter
        .time_slice
        .as_ref()
        .map(|s| (s.start_ms, s.end_ms));
    let active_model_filter = app.filter.model.clone();
    let active_project_filter = app.filter.project.clone();

    let mut next_metric = app.chart_metric;
    let mut clicked_scope_jump: Option<ScopeFilter> = None;
    let mut clicked_time_slice: Option<TimeSliceFilter> = None;
    let mut clicked_health_slice: Option<(String, TimeSliceFilter)> = None;
    let mut clicked_model_filter: Option<(String, bool)> = None; // (model, jump_to_requests)
    let mut clicked_variant_filter: Option<(String, String)> = None; // (model, response_model)
    let mut clicked_project_filter: Option<(String, bool)> = None; // (project, jump_to_requests)
    let mut toggle_expand_model: Option<String> = None;
    let mut next_hovered_token_seg: Option<usize> = None;
    let mut next_hovered_trend_idx: Option<usize> = None;
    let mut next_hovered_heatmap_idx: Option<usize> = None;
    let mut next_hovered_health_cell: Option<(usize, usize)> = None;
    let mut next_hovered_project_bucket: Option<(usize, usize)> = None;

    ui.scroll()
        .fill()
        .scrollbar_gutter()
        .px(18)
        .py(14)
        .gap(14)
        .children(|ui| {
            let avail_w = ui.available_width();
            let kpi_cols = if avail_w >= 920.0 { 4 } else { 2 };
            let span_bounds = (ov.span_start_ms, ov.span_end_ms);

            // =========================================================================
            // 1. Orbital Hero KPI Matrix (Four Prism-Accented TelemetrySurface Cards)
            // =========================================================================
            ui.grid_cols(kpi_cols).w_fill().gap(12).children(|ui| {
                // Card 1: 请求次数 (Prism Cyan Rail)
                render_kpi_card(
                    ui,
                    palette,
                    "请求次数",
                    "请求次数微型趋势图",
                    IconName::Zap,
                    palette.prism_cyan,
                    &format_compact_count(ov.total_requests as u64, unit),
                    &ov.kpi_sparklines.requests,
                    span_bounds,
                    SparklineValueKind::Requests(unit),
                    |ui| {
                        ui.status_capsule(
                            format!(
                                "成功 {}",
                                format_compact_count(ov.success_count as u64, unit)
                            ),
                            palette.success,
                        )
                        .compact(true)
                        .text_size(10.5)
                        .mono(true);
                        if ov.error_count > 0 {
                            if ui
                                .status_capsule(format!("错误 {}", ov.error_count), palette.danger)
                                .compact(true)
                                .text_size(10.5)
                                .mono(true)
                                .interactive(true)
                                .tooltip("点击跳转至请求追踪查看错误/重试请求")
                                .clicked()
                            {
                                clicked_scope_jump = Some(ScopeFilter::ErrorOrRetry);
                            }
                        } else {
                            ui.text("错误 0")
                                .text_size(11.0)
                                .muted()
                                .mono()
                                .tabular_nums(true);
                        }
                        if ov.retry_request_count > 0 {
                            ui.status_capsule(
                                format!("重试 {}", ov.retry_request_count),
                                palette.warning,
                            )
                            .compact(true)
                            .text_size(10.5)
                            .mono(true);
                        }
                    },
                );

                // Card 2: 累计 Token + Cache Hit Rate (Prism Blue Rail)
                render_kpi_card(
                    ui,
                    palette,
                    "累计 Token",
                    "累计 Token 微型趋势图",
                    IconName::Database,
                    palette.prism_blue,
                    &format_compact_count(ov.total_tokens, unit),
                    &ov.kpi_sparklines.tokens,
                    span_bounds,
                    SparklineValueKind::Tokens(unit),
                    |ui| {
                        ui.text(format!(
                            "入 {} · 出 {}",
                            format_compact_count(ov.total_input_tokens, unit),
                            format_compact_count(ov.output_tokens, unit)
                        ))
                        .text_size(11.0)
                        .muted()
                        .mono()
                        .tabular_nums(true)
                        .truncate();
                        ui.spacer();
                        let rate_color = palette.cache_rate_color(ov.aggregate_cache_hit_rate);
                        ui.status_capsule(
                            format!(
                                "命中 {}",
                                format_cache_hit_rate(ov.aggregate_cache_hit_rate)
                            ),
                            rate_color,
                        )
                        .compact(true)
                        .text_size(10.5)
                        .mono(true);
                    },
                );

                // Card 3: 生成速度 & TTFT (Prism Violet Rail)
                let speed_hero = ov
                    .throughput
                    .avg_tps
                    .map(|v| format!("{v:.1} tok/s"))
                    .unwrap_or_else(|| "—".to_string());
                render_kpi_card(
                    ui,
                    palette,
                    "生成速度 & TTFT",
                    "生成速度微型趋势图",
                    IconName::Flame,
                    palette.prism_violet,
                    &speed_hero,
                    &ov.kpi_sparklines.avg_tps,
                    span_bounds,
                    SparklineValueKind::ThroughputTps,
                    |ui| {
                        let peak_val = ov
                            .throughput
                            .peak_tps
                            .map(|v| format!("{v:.1}"))
                            .unwrap_or_else(|| "—".to_string());
                        let ttft_p50 = format_duration_ms(ov.ttft.p50_ms.map(|v| v.round() as u64));
                        let ttft_p90 = format_duration_ms(ov.ttft.p90_ms.map(|v| v.round() as u64));
                        ui.metric_pill("峰值", peak_val, palette)
                            .value_color(palette.prism_violet);
                        ui.spacer();
                        ui.text(format!("P50 {ttft_p50} · P90 {ttft_p90}"))
                            .text_size(11.0)
                            .muted()
                            .mono()
                            .tabular_nums(true)
                            .truncate();
                    },
                );

                // Card 4: 预估等效费用 & 缓存节省 (Prism Pink Rail)
                let cost_hero = format_usd(ov.estimated_cost_usd);
                render_kpi_card(
                    ui,
                    palette,
                    "预估等效费用",
                    "预估费用微型趋势图",
                    IconName::DollarSign,
                    palette.prism_pink,
                    &cost_hero,
                    &ov.kpi_sparklines.cost_usd,
                    span_bounds,
                    SparklineValueKind::CostUsd,
                    |ui| {
                        if let Some(saved) = ov.estimated_cache_savings_usd
                            && saved > 0.0
                        {
                            ui.status_capsule(
                                format!("缓存省 {}", format_usd(Some(saved))),
                                palette.success,
                            )
                            .compact(true)
                            .text_size(10.5)
                            .mono(true)
                            .tooltip(format!(
                                "Prompt 缓存命中共节省预估等效费用 {}",
                                format_usd(Some(saved))
                            ));
                        } else {
                            ui.text("缓存省 —").text_size(11.0).muted();
                        }
                        ui.spacer();
                        ui.text(format!(
                            "{} 会话 · {} 子代理",
                            ov.active_sessions, ov.subagent_requests
                        ))
                        .text_size(11.0)
                        .muted()
                        .tabular_nums(true)
                        .truncate();
                    },
                );
            });

            // =========================================================================
            // 2. Actionable Telemetry Anomaly Pulse Bar
            // =========================================================================
            {
                let has_anomalies = ov.error_or_retry_count > 0
                    || ov.cache_anomaly_count > 0
                    || ov.routing_change_count > 0
                    || ov.buffered_tail_count > 0;
                let pulse_border = if has_anomalies {
                    palette.border_strong
                } else {
                    palette.success.alpha(0.32)
                };

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(9.0)
                    .gap(0.0)
                    .border_color(pulse_border)
                    .children(|ui| {
                        ui.flow().w_fill().gap(8).items_center().children(|ui| {
                            ui.row().gap(6).items_center().children(|ui| {
                                ui.icon(if has_anomalies {
                                    IconName::Warning
                                } else {
                                    IconName::ShieldCheck
                                })
                                .size(14.0)
                                .text_color(if has_anomalies {
                                    palette.warning
                                } else {
                                    palette.success
                                });
                                ui.text("实时诊断脉冲")
                                    .text_size(12.0)
                                    .font_semibold()
                                    .text_color(palette.text_secondary);
                            });

                            if !has_anomalies {
                                ui.status_capsule("遥测链路健康 · 无异常告警", palette.success)
                                    .with_dot()
                                    .tint(0.12, 0.36);
                                ui.text(format!(
                                    "{} 次请求 · 全局缓存命中 {}",
                                    format_compact_count(ov.total_requests as u64, unit),
                                    format_cache_hit_rate(ov.aggregate_cache_hit_rate)
                                ))
                                .text_size(11.5)
                                .muted()
                                .mono()
                                .tabular_nums(true);
                            } else {
                                if ov.error_or_retry_count > 0
                                    && ui
                                        .status_capsule(
                                            format!("错误/重试 {}", ov.error_or_retry_count),
                                            palette.danger,
                                        )
                                        .icon(IconName::Warning)
                                        .mono(true)
                                        .interactive(true)
                                        .tooltip("点击跳转至请求追踪并筛选错误或重试请求")
                                        .clicked()
                                {
                                    clicked_scope_jump = Some(ScopeFilter::ErrorOrRetry);
                                }
                                if ov.cache_anomaly_count > 0
                                    && ui
                                        .status_capsule(
                                            format!("缓存异常 {}", ov.cache_anomaly_count),
                                            palette.warning,
                                        )
                                        .icon(IconName::Database)
                                        .mono(true)
                                        .interactive(true)
                                        .tooltip("点击跳转至请求追踪并筛选缓存清空/骤降/未命中请求")
                                        .clicked()
                                {
                                    clicked_scope_jump = Some(ScopeFilter::CacheAnomaly);
                                }
                                if ov.routing_change_count > 0
                                    && ui
                                        .status_capsule(
                                            format!("路由异动 {}", ov.routing_change_count),
                                            palette.prism_violet,
                                        )
                                        .icon(IconName::ArrowLeftRight)
                                        .mono(true)
                                        .interactive(true)
                                        .tooltip("点击跳转至请求追踪并筛选路由变体或异族返回请求")
                                        .clicked()
                                {
                                    clicked_scope_jump = Some(ScopeFilter::RoutingChange);
                                }
                                if ov.buffered_tail_count > 0
                                    && ui
                                        .status_capsule(
                                            format!("尾部刷出 {}", ov.buffered_tail_count),
                                            palette.info,
                                        )
                                        .icon(IconName::Clock)
                                        .mono(true)
                                        .interactive(true)
                                        .tooltip("点击跳转至请求追踪并筛选触发尾部刷出保护的请求")
                                        .clicked()
                                {
                                    clicked_scope_jump = Some(ScopeFilter::BufferedTail);
                                }
                                ui.text("点击异常胶囊直达请求追踪")
                                    .text_size(11.0)
                                    .muted();
                            }
                        });
                    });
            }

            // =========================================================================
            // 3. Interactive 4-Segment Token Composition & Cache Efficiency Panel
            // =========================================================================
            {
                let comp = ov.token_composition;
                let ratios = comp.ratios();
                let p_copy = *palette;
                let hovered_seg = app.hovered_token_segment.filter(|&i| i < 4);
                let focus_t = ui.animate(
                    "overview-token-comp-focus",
                    if hovered_seg.is_some() { 1.0 } else { 0.0 },
                );
                let segments = [
                    ("缓存读取", comp.cache_read, ratios[0], palette.cache_read),
                    (
                        "未缓存输入",
                        comp.uncached_input,
                        ratios[1],
                        palette.uncached_input,
                    ),
                    ("思考 Token", comp.thinking, ratios[2], palette.thinking),
                    (
                        "可见输出",
                        comp.visible_output,
                        ratios[3],
                        palette.visible_output,
                    ),
                ];
                let legend_cols = if avail_w >= 880.0 { 4 } else { 2 };

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.icon(IconName::Layers)
                                .size(14.5)
                                .text_color(palette.prism_blue);
                            ui.text("Token 构成与缓存效率")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            let rate_color = palette.cache_rate_color(ov.aggregate_cache_hit_rate);
                            ui.status_capsule(
                                format!(
                                    "全局缓存命中率 {}",
                                    format_cache_hit_rate(ov.aggregate_cache_hit_rate)
                                ),
                                rate_color,
                            )
                            .compact(true)
                            .text_size(11.0)
                            .mono(true);

                            ui.spacer();

                            // Fixed-height single-line detail readout (zero vertical layout shift!)
                            if let Some(idx) = hovered_seg {
                                let (seg_lbl, seg_cnt, seg_ratio, seg_col) = segments[idx];
                                ui.text(format!(
                                    "{seg_lbl} · {} ({}) · {:.1}%",
                                    format_comma_u64(seg_cnt),
                                    format_compact_count(seg_cnt, unit),
                                    seg_ratio * 100.0
                                ))
                                .text_size(11.5)
                                .font_semibold()
                                .mono()
                                .tabular_nums(true)
                                .text_color(seg_col)
                                .truncate();
                            } else {
                                ui.text(format!(
                                    "总计 {} ({}) · 不重复计入思考链",
                                    format_comma_u64(comp.total_tokens),
                                    format_compact_count(comp.total_tokens, unit)
                                ))
                                .text_size(11.5)
                                .mono()
                                .tabular_nums(true)
                                .text_color(palette.text_secondary)
                                .truncate();
                            }
                        });

                        let bar_resp = ui
                            .canvas(Sizing::FILL, 16)
                            .track_pointer()
                            .aria_label("Token 构成比例条")
                            .paint(|p| {
                                paint_token_composition_bar_interactive(
                                    p,
                                    &comp,
                                    &p_copy,
                                    hovered_seg,
                                    focus_t,
                                );
                            });

                        let bar_rect = bar_resp.rect();
                        if bar_resp.hovered()
                            && let Some((px, _)) = ui.pointer()
                            && let Some(hit) =
                                token_segment_at_x(px - bar_rect.x, bar_rect.w, &comp)
                        {
                            next_hovered_token_seg = Some(hit);
                            ui.set_cursor(CursorIcon::Pointer);
                        }

                        // Bidirectional hover 4-segment legend
                        ui.grid_cols(legend_cols).w_fill().gap(8).children(|ui| {
                            for (idx, (label, count, ratio, color)) in segments.iter().enumerate() {
                                let is_active = hovered_seg == Some(idx);
                                let item_bg = if is_active {
                                    color.alpha(if palette.is_dark { 0.16 } else { 0.11 })
                                } else {
                                    palette.surface_sunken
                                };
                                let item_border = if is_active {
                                    color.alpha(0.55)
                                } else {
                                    palette.border_subtle
                                };
                                let hover_bg =
                                    color.alpha(if palette.is_dark { 0.14 } else { 0.10 });
                                let (_, item_resp) = ui
                                    .row()
                                    .w_fill()
                                    .px(9)
                                    .py(6)
                                    .gap(7)
                                    .bg(item_bg)
                                    .border(1, item_border)
                                    .rounded(7)
                                    .items_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .children_with_response(|ui| {
                                        let swatch = *color;
                                        ui.canvas(9, 9).pointer_events_none().paint(move |p| {
                                            let (w, h) = p.size();
                                            if w <= 1.0 || h <= 1.0 {
                                                return;
                                            }
                                            p.rounded(Rect::new(0.0, 0.0, w, h), 3.0, swatch);
                                        });
                                        ui.text(*label)
                                            .text_size(12.0)
                                            .font_medium()
                                            .text_color(if is_active {
                                                palette.text_primary
                                            } else {
                                                palette.text_secondary
                                            });
                                        ui.spacer();
                                        ui.text(format!(
                                            "{} ({:.1}%)",
                                            format_compact_count(*count, unit),
                                            ratio * 100.0
                                        ))
                                        .text_size(12.0)
                                        .font_semibold()
                                        .mono()
                                        .tabular_nums(true)
                                        .text_color(if is_active {
                                            *color
                                        } else {
                                            palette.text_primary
                                        });
                                    });
                                if item_resp.hovered() {
                                    next_hovered_token_seg = Some(idx);
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                            }
                        });
                    });
            }

            // =========================================================================
            // 4. Enhanced Interactive Time-Series Trend Chart (Moving Average + Peak)
            // =========================================================================
            {
                let buckets = &ov.trend_buckets;
                let p_copy = *palette;
                let hovered_idx = app.hovered_trend_idx;
                let slice_lbl = active_slice_label.as_deref();
                let ma_swatch = match next_metric {
                    ChartMetric::Tokens => palette.prism_pink,
                    ChartMetric::Requests => palette.prism_violet,
                    ChartMetric::Cost => palette.prism_cyan,
                };

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.section_header("时序趋势分析", palette)
                            .icon(IconName::Diagram)
                            .icon_color(palette.prism_blue)
                            .subtitle("移动平均包络与峰值标记 · 悬停探查多维占比 · 点击柱体下钻筛选")
                            .actions(|ui| {
                                ui.row().gap(10).items_center().children(|ui| {
                                    if avail_w >= 860.0 {
                                        ui.row().gap(5).items_center().children(|ui| {
                                            ui.canvas(14, 6).pointer_events_none().paint(move |p| {
                                                let (w, h) = p.size();
                                                if w <= 1.0 || h <= 1.0 {
                                                    return;
                                                }
                                                p.line(
                                                    (0.0, h * 0.5),
                                                    (w, h * 0.5),
                                                    2.0,
                                                    ma_swatch,
                                                );
                                            });
                                            ui.text("移动均线").text_size(11.0).muted();
                                        });
                                    }
                                    ui.segmented(&mut next_metric)
                                        .small()
                                        .aria_label("图表指标维度")
                                        .children(|g| {
                                            g.item(
                                                ChartMetric::Tokens,
                                                ChartMetric::Tokens.label_zh(),
                                            );
                                            g.item(
                                                ChartMetric::Requests,
                                                ChartMetric::Requests.label_zh(),
                                            );
                                            g.item(ChartMetric::Cost, ChartMetric::Cost.label_zh());
                                        });
                                });
                            });

                        let chart_resp = ui
                            .canvas(Sizing::FILL, 196)
                            .track_pointer()
                            .aria_label("时序趋势图")
                            .paint(|p| {
                                paint_trend_chart(
                                    p,
                                    buckets,
                                    next_metric,
                                    unit,
                                    &p_copy,
                                    hovered_idx,
                                    slice_lbl,
                                );
                            });

                        let rect = chart_resp.rect();
                        if chart_resp.hovered()
                            && let Some((px, _)) = ui.pointer()
                        {
                            let hit = trend_bucket_at_x(px - rect.x, rect.w, buckets.len());
                            next_hovered_trend_idx = hit;
                            if hit.is_some() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                        }

                        if chart_resp.clicked()
                            && let Some((px, _)) = ui.pointer()
                            && let Some(idx) = trend_bucket_at_x(px - rect.x, rect.w, buckets.len())
                            && let Some(b) = buckets.get(idx)
                        {
                            clicked_time_slice = Some(TimeSliceFilter {
                                start_ms: b.start_ms,
                                end_ms: b.end_ms,
                                label: b.label.clone(),
                            });
                        }
                    });
            }

            // =========================================================================
            // 5. Enhanced 371-Cell Local Daily Activity Heatmap (Vitals + 5-Step Legend)
            // =========================================================================
            {
                let cells = &ov.heatmap_371;
                let p_copy = *palette;
                let hovered_cell = app.hovered_heatmap_idx;
                let slice_lbl = active_slice_label.as_deref();
                let vitals = compute_heatmap_vitals(cells, next_metric, unit);

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.section_header("年度活跃热力图（近 371 天 · 本地时区）", palette)
                            .icon(IconName::Calendar)
                            .icon_color(palette.success)
                            .actions(|ui| {
                                ui.row().gap(4).items_center().children(|ui| {
                                    ui.text("少").text_size(10.5).muted();
                                    for &c in &palette.heatmap {
                                        ui.canvas(10, 10).pointer_events_none().paint(move |p| {
                                            let (w, h) = p.size();
                                            if w <= 1.0 || h <= 1.0 {
                                                return;
                                            }
                                            p.rounded(Rect::new(0.0, 0.0, w, h), 2.5, c);
                                        });
                                    }
                                    ui.text("多").text_size(10.5).muted();
                                });
                            });

                        // Activity Vitals Strip: 活跃天数 · 连续活跃 · 单日峰值
                        ui.flow().w_fill().gap(8).items_center().children(|ui| {
                            ui.metric_pill(
                                "活跃天数",
                                format!("{} 天", vitals.active_days),
                                palette,
                            )
                            .value_color(palette.success);
                            ui.metric_pill(
                                "连续活跃",
                                format!(
                                    "{} 天 / 最长 {} 天",
                                    vitals.current_streak, vitals.max_streak
                                ),
                                palette,
                            )
                            .value_color(palette.prism_cyan);
                            ui.metric_pill("单日峰值", &vitals.peak_day_label, palette)
                                .value_color(palette.prism_violet);
                        });

                        let hm_resp = ui
                            .canvas(Sizing::FILL, 126)
                            .track_pointer()
                            .aria_label("371天活动热力图")
                            .paint(|p| {
                                paint_heatmap_371(
                                    p,
                                    cells,
                                    next_metric,
                                    unit,
                                    &p_copy,
                                    hovered_cell,
                                    slice_lbl,
                                );
                            });

                        let rect = hm_resp.rect();
                        let start_offset = heatmap_start_weekday_offset(cells);
                        if hm_resp.hovered()
                            && let Some((px, py)) = ui.pointer()
                        {
                            let hit = heatmap_cell_at_pos(
                                px - rect.x,
                                py - rect.y,
                                rect.w,
                                rect.h,
                                cells.len(),
                                start_offset,
                            );
                            next_hovered_heatmap_idx = hit;
                            if hit.is_some() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                        }

                        if hm_resp.clicked()
                            && let Some((px, py)) = ui.pointer()
                            && let Some(idx) = heatmap_cell_at_pos(
                                px - rect.x,
                                py - rect.y,
                                rect.w,
                                rect.h,
                                cells.len(),
                                start_offset,
                            )
                            && let Some(c) = cells.get(idx)
                        {
                            clicked_time_slice = Some(TimeSliceFilter {
                                start_ms: c.start_ms,
                                end_ms: c.end_ms,
                                label: c.date.format("%Y-%m-%d").to_string(),
                            });
                        }
                    });
            }

            // =========================================================================
            // 6. Full-Interactive 32-Slice Model Health Timeline (Hover + Dual Drill-Down)
            // =========================================================================
            if !ov.model_health.is_empty() {
                let model_col_w = if avail_w >= 860.0 { 188.0 } else { 136.0 };

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.section_header("模型健康度时间轴（32 分片）", palette)
                            .icon(IconName::ShieldCheck)
                            .icon_color(palette.health_ok)
                            .subtitle("悬停分片查看详情 · 点击模型名筛选模型 · 点击分片应用模型+时段双维下钻")
                            .actions(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    for (lbl, col) in [
                                        ("正常", palette.health_ok),
                                        ("重试/降级", palette.health_degraded),
                                        ("错误", palette.health_err),
                                        ("空闲", palette.health_idle),
                                    ] {
                                        ui.row().gap(4).items_center().children(|ui| {
                                            ui.canvas(8, 8).pointer_events_none().paint(move |p| {
                                                let (w, h) = p.size();
                                                if w <= 1.0 || h <= 1.0 {
                                                    return;
                                                }
                                                p.rounded(Rect::new(0.0, 0.0, w, h), 2.0, col);
                                            });
                                            ui.text(lbl).text_size(11.0).muted();
                                        });
                                    }
                                });
                            });

                        for (row_idx, row) in ov.model_health.iter().enumerate() {
                            let details = row.slice_details;
                            let p_copy = *palette;
                            let rate_pct = row.success_rate * 100.0;
                            let rate_color = if row.success_rate >= 0.98 {
                                palette.success
                            } else if row.success_rate >= 0.90 {
                                palette.warning
                            } else {
                                palette.danger
                            };
                            let is_model_selected = active_model_filter
                                .as_deref()
                                .is_some_and(|m| m.eq_ignore_ascii_case(&row.model));
                            let hovered_slice_for_row = app
                                .hovered_health_cell
                                .and_then(|(r, s)| (r == row_idx).then_some(s));
                            let active_slice_for_row = if is_model_selected
                                || active_model_filter.is_none()
                            {
                                active_slice_bounds
                            } else {
                                None
                            };

                            ui.row().w_fill().gap(10).items_center().children(|ui| {
                                // Clickable model name filters by model
                                let lbl_bg = if is_model_selected {
                                    palette.accent.alpha(if palette.is_dark { 0.18 } else { 0.12 })
                                } else {
                                    palette.surface.alpha(0.0)
                                };
                                let hover_bg = palette.surface_hover;
                                let (_, model_resp) = ui
                                    .row()
                                    .w(model_col_w)
                                    .px(6)
                                    .py(3)
                                    .bg(lbl_bg)
                                    .rounded(6)
                                    .items_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .children_with_response(|ui| {
                                        ui.text(&row.model)
                                            .text_size(12.0)
                                            .font_medium()
                                            .text_color(if is_model_selected {
                                                palette.accent
                                            } else {
                                                palette.text_primary
                                            })
                                            .truncate();
                                    });
                                if model_resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                ui.tooltip_with(&model_resp, format!("点击筛选模型：{}", row.model))
                                    .side(Side::Top);
                                if model_resp.clicked() {
                                    clicked_model_filter = Some((row.model.clone(), false));
                                }

                                // Interactive 32-slice health strip
                                let strip_resp = ui
                                    .canvas(Sizing::FILL, 22)
                                    .track_pointer()
                                    .aria_label(format!("{} 健康度时间轴", row.model))
                                    .paint(|p| {
                                        paint_model_health_strip_interactive(
                                            p,
                                            &details,
                                            &p_copy,
                                            hovered_slice_for_row,
                                            active_slice_for_row,
                                        );
                                    });

                                let strip_rect = strip_resp.rect();
                                if strip_resp.hovered()
                                    && let Some((px, _)) = ui.pointer()
                                    && let Some(s_idx) =
                                        health_slice_at_x(px - strip_rect.x, strip_rect.w, 32)
                                {
                                    next_hovered_health_cell = Some((row_idx, s_idx));
                                    ui.set_cursor(CursorIcon::Pointer);
                                    if let Some(d) = details.get(s_idx) {
                                        let win = format_local_slice_window(d.start_ms, d.end_ms);
                                        let tip = if d.total_requests == 0 {
                                            format!(
                                                "{} · {win} · 0 请求 (空闲) · 点击筛选此模型与时段",
                                                row.model
                                            )
                                        } else {
                                            let slice_rate = d
                                                .success_rate()
                                                .map(|r| format!("{:.1}%", r * 100.0))
                                                .unwrap_or_else(|| "—".to_string());
                                            format!(
                                                "{} · {win} · {} 请求（成功 {} / 错误 {}）· 成功率 {slice_rate} · 点击双维筛选",
                                                row.model,
                                                d.total_requests,
                                                d.success_count,
                                                d.error_count
                                            )
                                        };
                                        ui.tooltip_with(&strip_resp, tip)
                                            .side(Side::Top)
                                            .delay(Duration::ZERO);
                                    }
                                }

                                if strip_resp.clicked()
                                    && let Some((px, _)) = ui.pointer()
                                    && let Some(s_idx) =
                                        health_slice_at_x(px - strip_rect.x, strip_rect.w, 32)
                                    && let Some(d) = details.get(s_idx)
                                {
                                    let win = format_local_slice_window(d.start_ms, d.end_ms);
                                    clicked_health_slice = Some((
                                        row.model.clone(),
                                        TimeSliceFilter {
                                            start_ms: d.start_ms,
                                            end_ms: d.end_ms,
                                            label: win,
                                        },
                                    ));
                                }

                                ui.text(format!("{rate_pct:.1}%"))
                                    .w(52)
                                    .text_size(12.0)
                                    .font_semibold()
                                    .mono()
                                    .text_align(Align::End)
                                    .text_color(rate_color)
                                    .tabular_nums(true);
                                ui.text(format!("{} 次", row.total_requests))
                                    .w(60)
                                    .text_size(11.5)
                                    .mono()
                                    .text_align(Align::End)
                                    .muted()
                                    .tabular_nums(true);
                            });
                        }
                    });
            }

            // =========================================================================
            // 7. Model Share & Project/Workspace Distribution Cards (MicroBar + 28-Bucket Hover)
            // =========================================================================
            let dist_cols = if avail_w >= 860.0 { 2 } else { 1 };
            ui.grid_cols(dist_cols).w_fill().gap(12).children(|ui| {
                // Left: Model Share Card
                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.section_header("模型占比分布", palette)
                            .icon(IconName::Cpu)
                            .icon_color(palette.prism_blue)
                            .subtitle("点击行筛选模型 · 右侧快捷跳转请求追踪")
                            .show();

                        for (idx, row) in ov.model_shares.iter().take(7).enumerate() {
                            let color = palette.model_color(idx);
                            let share = row.token_share;
                            let is_selected = active_model_filter
                                .as_deref()
                                .is_some_and(|m| m.eq_ignore_ascii_case(&row.model));
                            let row_bg = if is_selected {
                                palette.accent.alpha(if palette.is_dark { 0.16 } else { 0.11 })
                            } else {
                                palette.surface
                            };
                            let row_border = if is_selected {
                                palette.accent.alpha(0.45)
                            } else {
                                palette.border_subtle.alpha(0.0)
                            };
                            let hover_bg = palette.surface_hover;

                            let (jumped, resp) = ui
                                .column()
                                .w_fill()
                                .p(7)
                                .gap(6)
                                .bg(row_bg)
                                .border(1, row_border)
                                .rounded(7)
                                .hover(|s| s.bg(hover_bg))
                                .children_with_response(|ui| {
                                    let jumped =
                                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                                            ui.canvas(8, 8).pointer_events_none().paint(move |p| {
                                                let (w, h) = p.size();
                                                if w <= 1.0 || h <= 1.0 {
                                                    return;
                                                }
                                                p.rounded(Rect::new(0.0, 0.0, w, h), 4.0, color);
                                            });
                                            ui.text(&row.model)
                                                .text_size(12.0)
                                                .font_medium()
                                                .text_color(palette.text_primary)
                                                .w_fill()
                                                .truncate();
                                            ui.text(format!(
                                                "{} ({:.1}%)",
                                                format_compact_count(row.total_tokens, unit),
                                                share * 100.0
                                            ))
                                            .text_size(11.5)
                                            .mono()
                                            .tabular_nums(true)
                                            .text_color(palette.text_secondary);
                                            ui.button("请求").ghost().small().clicked()
                                        });
                                    ui.micro_bar(share as f32, color, palette.surface_sunken)
                                        .h(5.0)
                                        .aria_label(format!("{} Token 占比", row.model));
                                    jumped
                                });
                            if resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if jumped {
                                clicked_model_filter = Some((row.model.clone(), true));
                            } else if resp.clicked() {
                                clicked_model_filter = Some((row.model.clone(), false));
                            }
                        }
                    });

                // Right: Project / Workspace Usage Card (with MicroBar & hoverable 28-bucket micro-heatmap)
                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .children(|ui| {
                        ui.section_header("项目 / 工作区分布", palette)
                            .icon(IconName::Folders)
                            .icon_color(palette.prism_cyan)
                            .subtitle("悬停 28 分片微缩热力条预览时段用量 · 点击行筛选项目")
                            .show();

                        for (row_idx, row) in ov.project_usages.iter().take(7).enumerate() {
                            let is_selected = active_project_filter
                                .as_deref()
                                .is_some_and(|p| p == row.project_label);
                            let row_bg = if is_selected {
                                palette.accent.alpha(if palette.is_dark { 0.16 } else { 0.11 })
                            } else {
                                palette.surface
                            };
                            let row_border = if is_selected {
                                palette.accent.alpha(0.45)
                            } else {
                                palette.border_subtle.alpha(0.0)
                            };
                            let hover_bg = palette.surface_hover;
                            let micro = row.micro_heatmap;
                            let p_copy = *palette;
                            let hovered_bucket = app
                                .hovered_project_bucket
                                .and_then(|(r, b)| (r == row_idx).then_some(b));

                            let (jumped, resp) = ui
                                .row()
                                .w_fill()
                                .p(7)
                                .gap(8)
                                .bg(row_bg)
                                .border(1, row_border)
                                .rounded(7)
                                .items_center()
                                .hover(|s| s.bg(hover_bg))
                                .children_with_response(|ui| {
                                    ui.column().w_fill().gap(4).children(|ui| {
                                        ui.text(&row.project_label)
                                            .text_size(12.0)
                                            .font_medium()
                                            .text_color(palette.text_primary)
                                            .truncate();
                                        ui.text(format!(
                                            "{} 次 · {} Token · {}",
                                            row.requests,
                                            format_compact_count(row.total_tokens, unit),
                                            format_usd(row.cost_usd)
                                        ))
                                        .text_size(11.0)
                                        .mono()
                                        .muted()
                                        .tabular_nums(true)
                                        .truncate();
                                        ui.micro_bar(
                                            row.token_share as f32,
                                            palette.prism_cyan,
                                            palette.surface_sunken,
                                        )
                                        .h(4.0)
                                        .aria_label(format!("{} Token 占比", row.project_label));
                                    });

                                    let micro_resp = ui
                                        .canvas(104, 20)
                                        .track_pointer()
                                        .aria_label(format!("{} 活跃度微缩条", row.project_label))
                                        .paint(|p| {
                                            paint_project_micro_heatmap_interactive(
                                                p,
                                                &micro,
                                                &p_copy,
                                                hovered_bucket,
                                            );
                                        });
                                    let m_rect = micro_resp.rect();
                                    if micro_resp.hovered()
                                        && let Some((px, _)) = ui.pointer()
                                        && let Some(b_idx) = micro_heatmap_bucket_at_x(
                                            px - m_rect.x,
                                            m_rect.w,
                                            micro.len(),
                                        )
                                    {
                                        next_hovered_project_bucket = Some((row_idx, b_idx));
                                        ui.set_cursor(CursorIcon::Crosshair);
                                        let (s_ms, e_ms) = slice_time_bounds(
                                            ov.span_start_ms,
                                            ov.span_end_ms,
                                            b_idx,
                                            micro.len(),
                                        );
                                        let win = format_local_slice_window(s_ms, e_ms);
                                        let tok = micro[b_idx];
                                        let tip = format!(
                                            "{} · {win} · {} Token",
                                            row.project_label,
                                            format_compact_count(tok, unit)
                                        );
                                        ui.tooltip_with(&micro_resp, tip)
                                            .side(Side::Top)
                                            .delay(Duration::ZERO);
                                    }

                                    ui.button("请求").ghost().small().clicked()
                                });
                            if resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if jumped {
                                clicked_project_filter = Some((row.project_label.clone(), true));
                            } else if resp.clicked() {
                                clicked_project_filter = Some((row.project_label.clone(), false));
                            }
                        }
                    });
            });

            // =========================================================================
            // 8. Model Statistics Breakdown Table (Inline MicroBars + Tree-Guided Variants)
            // =========================================================================
            {
                let compact_tbl = avail_w < 840.0;
                let col_gap = if compact_tbl { 6.0 } else { 8.0 };
                let w_req = if compact_tbl { 54.0 } else { 64.0 };
                let w_tok = if compact_tbl { 82.0 } else { 96.0 };
                let w_hit = if compact_tbl { 74.0 } else { 84.0 };
                let w_cost = if compact_tbl { 66.0 } else { 76.0 };
                let w_ttft = if compact_tbl { 64.0 } else { 74.0 };
                let w_avg = if compact_tbl { 74.0 } else { 84.0 };
                let w_peak = if compact_tbl { 74.0 } else { 84.0 };
                let bar_w_tok = if compact_tbl { 44.0 } else { 54.0 };
                let bar_w_hit = if compact_tbl { 42.0 } else { 48.0 };

                let max_model_tokens = ov
                    .model_breakdown
                    .iter()
                    .map(|r| r.total_tokens)
                    .max()
                    .unwrap_or(1)
                    .max(1);

                ui.telemetry_surface(palette)
                    .px(14.0)
                    .py(12.0)
                    .gap(8.0)
                    .children(|ui| {
                        ui.section_header("模型统计明细", palette)
                            .icon(IconName::List)
                            .icon_color(palette.prism_violet)
                            .subtitle("点击含多路由变体的模型行可展开查看 ↳ responseModel 独立指标")
                            .badge(format!("{} 模型", ov.model_breakdown.len()), Tone::Accent)
                            .show();

                        // Table header row
                        ui.row()
                            .w_fill()
                            .px(8)
                            .py(6)
                            .gap(col_gap)
                            .bg(palette.surface_sunken)
                            .border(1, palette.border_subtle)
                            .rounded(6)
                            .items_center()
                            .children(|ui| {
                                ui.text("模型")
                                    .w_fill()
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted();
                                ui.text("请求数")
                                    .w(w_req)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("总 Token")
                                    .w(w_tok)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("缓存命中率")
                                    .w(w_hit)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("预估费用")
                                    .w(w_cost)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("平均 TTFT")
                                    .w(w_ttft)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("平均速度")
                                    .w(w_avg)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                                ui.text("峰值速度")
                                    .w(w_peak)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .muted()
                                    .text_align(Align::End);
                            });

                        for row in &ov.model_breakdown {
                            let has_variants = !row.variants.is_empty();
                            let expanded = app.expanded_models.contains(&row.model);
                            let hover_bg = palette.surface_hover;
                            let rate_color = palette.cache_rate_color(row.cache_hit_rate);
                            let tok_share = (row.total_tokens as f64 / max_model_tokens as f64)
                                .clamp(0.0, 1.0) as f32;
                            let hit_frac = row.cache_hit_rate.unwrap_or(0.0).clamp(0.0, 1.0) as f32;

                            ui.key(("model-breakdown", row.model.as_str()), |ui| {
                                let (action_expand, resp) = ui
                                    .row()
                                    .w_fill()
                                    .px(8)
                                    .py(7)
                                    .gap(col_gap)
                                    .rounded(6)
                                    .items_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .children_with_response(|ui| {
                                        let mut expand_clicked = false;
                                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                                            if has_variants {
                                                let chev = if expanded {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                };
                                                if ui
                                                    .button(format!("展开 {}", row.model))
                                                    .icon(chev)
                                                    .icon_only()
                                                    .ghost()
                                                    .small()
                                                    .tooltip(if expanded {
                                                        "收起路由变体"
                                                    } else {
                                                        "展开路由变体"
                                                    })
                                                    .aria_label(if expanded {
                                                        format!("收起 {} 路由变体", row.model)
                                                    } else {
                                                        format!("展开 {} 路由变体", row.model)
                                                    })
                                                    .clicked()
                                                {
                                                    expand_clicked = true;
                                                }
                                            }
                                            ui.text(&row.model)
                                                .text_size(12.5)
                                                .font_medium()
                                                .text_color(palette.text_primary)
                                                .truncate();
                                            if row.variants.len() > 1
                                                && ui
                                                    .status_capsule(
                                                        format!("{} 变体", row.variants.len()),
                                                        palette.prism_violet,
                                                    )
                                                    .compact(true)
                                                    .text_size(10.5)
                                                    .interactive(true)
                                                    .aria_label(format!(
                                                        "{} · {} 变体",
                                                        row.model,
                                                        row.variants.len()
                                                    ))
                                                    .tooltip(if expanded {
                                                        "点击收起路由变体明细"
                                                    } else {
                                                        "点击展开路由变体明细"
                                                    })
                                                    .clicked()
                                            {
                                                expand_clicked = true;
                                            }
                                        });
                                        ui.text(format_compact_count(row.requests as u64, unit))
                                            .w(w_req)
                                            .text_size(12.0)
                                            .mono()
                                            .tabular_nums(true)
                                            .text_align(Align::End);
                                        ui.column()
                                            .w(w_tok)
                                            .gap(3)
                                            .items_end()
                                            .children(|ui| {
                                                ui.text(format_compact_count(
                                                    row.total_tokens,
                                                    unit,
                                                ))
                                                .text_size(12.0)
                                                .mono()
                                                .tabular_nums(true)
                                                .text_align(Align::End);
                                                ui.micro_bar(
                                                    tok_share,
                                                    palette.prism_blue,
                                                    palette.surface_sunken,
                                                )
                                                .w(bar_w_tok)
                                                .h(4.0)
                                                .aria_label(format!("{} Token 份额", row.model));
                                            });
                                        ui.column()
                                            .w(w_hit)
                                            .gap(3)
                                            .items_end()
                                            .children(|ui| {
                                                ui.text(format_cache_hit_rate(row.cache_hit_rate))
                                                    .text_size(12.0)
                                                    .font_semibold()
                                                    .mono()
                                                    .tabular_nums(true)
                                                    .text_color(rate_color)
                                                    .text_align(Align::End);
                                                ui.micro_bar(
                                                    hit_frac,
                                                    rate_color,
                                                    palette.surface_sunken,
                                                )
                                                .w(bar_w_hit)
                                                .h(4.0)
                                                .aria_label(format!("{} 缓存命中率", row.model));
                                            });
                                        ui.text(format_usd(row.estimated_cost_usd))
                                            .w(w_cost)
                                            .text_size(12.0)
                                            .mono()
                                            .tabular_nums(true)
                                            .text_align(Align::End);
                                        ui.text(format_duration_ms(
                                            row.avg_ttft_ms.map(|v| v.round() as u64),
                                        ))
                                        .w(w_ttft)
                                        .text_size(12.0)
                                        .mono()
                                        .muted()
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                        ui.text(format_tps(row.avg_tps))
                                            .w(w_avg)
                                            .text_size(12.0)
                                            .mono()
                                            .tabular_nums(true)
                                            .text_align(Align::End);
                                        ui.text(format_tps(row.peak_tps))
                                            .w(w_peak)
                                            .text_size(12.0)
                                            .mono()
                                            .muted()
                                            .tabular_nums(true)
                                            .text_align(Align::End);
                                        expand_clicked
                                    });

                                if resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if action_expand || (resp.clicked() && has_variants) {
                                    toggle_expand_model = Some(row.model.clone());
                                } else if resp.clicked() {
                                    clicked_model_filter = Some((row.model.clone(), true));
                                }

                                // Tree-guided indented ↳ <responseModel> child variant sub-rows
                                if expanded {
                                    let variant_count = row.variants.len();
                                    let parent_tokens = row.total_tokens.max(1);
                                    let guide_color = palette.prism_violet.alpha(0.78);
                                    for (v_idx, variant) in row.variants.iter().enumerate() {
                                        let is_last = v_idx + 1 == variant_count;
                                        let v_rate_color =
                                            palette.cache_rate_color(variant.cache_hit_rate);
                                        let v_tok_share = (variant.total_tokens as f64
                                            / parent_tokens as f64)
                                            .clamp(0.0, 1.0)
                                            as f32;
                                        let v_hit_frac = variant
                                            .cache_hit_rate
                                            .unwrap_or(0.0)
                                            .clamp(0.0, 1.0)
                                            as f32;

                                        let (_, v_resp) = ui
                                            .row()
                                            .w_fill()
                                            .pl(6)
                                            .pr(8)
                                            .py(5)
                                            .gap(col_gap)
                                            .bg(palette.surface_sunken.alpha(0.75))
                                            .rounded(5)
                                            .items_center()
                                            .hover(|s| s.bg(palette.prism_violet.alpha(0.12)))
                                            .children_with_response(|ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .gap(4)
                                                    .items_center()
                                                    .children(|ui| {
                                                        ui.canvas(22, 26)
                                                            .pointer_events_none()
                                                            .paint(move |p| {
                                                                paint_tree_guide(
                                                                    p,
                                                                    is_last,
                                                                    guide_color,
                                                                );
                                                            });
                                                        ui.text(format!(
                                                            "↳ {}",
                                                            variant.response_model
                                                        ))
                                                        .w_fill()
                                                        .text_size(11.5)
                                                        .mono()
                                                        .text_color(palette.text_secondary)
                                                        .truncate();
                                                    });
                                                ui.text(format_compact_count(
                                                    variant.requests as u64,
                                                    unit,
                                                ))
                                                .w(w_req)
                                                .text_size(11.5)
                                                .mono()
                                                .tabular_nums(true)
                                                .muted()
                                                .text_align(Align::End);
                                                ui.column()
                                                    .w(w_tok)
                                                    .gap(2)
                                                    .items_end()
                                                    .children(|ui| {
                                                        ui.text(format_compact_count(
                                                            variant.total_tokens,
                                                            unit,
                                                        ))
                                                        .text_size(11.5)
                                                        .mono()
                                                        .tabular_nums(true)
                                                        .muted()
                                                        .text_align(Align::End);
                                                        ui.micro_bar(
                                                            v_tok_share,
                                                            palette.prism_violet,
                                                            palette.surface_elevated,
                                                        )
                                                        .w(bar_w_tok)
                                                        .h(3.0)
                                                        .aria_label(format!(
                                                            "{} 变体份额",
                                                            variant.response_model
                                                        ));
                                                    });
                                                ui.column()
                                                    .w(w_hit)
                                                    .gap(2)
                                                    .items_end()
                                                    .children(|ui| {
                                                        ui.text(format_cache_hit_rate(
                                                            variant.cache_hit_rate,
                                                        ))
                                                        .text_size(11.5)
                                                        .mono()
                                                        .tabular_nums(true)
                                                        .text_color(v_rate_color)
                                                        .text_align(Align::End);
                                                        ui.micro_bar(
                                                            v_hit_frac,
                                                            v_rate_color,
                                                            palette.surface_elevated,
                                                        )
                                                        .w(bar_w_hit)
                                                        .h(3.0)
                                                        .aria_label(format!(
                                                            "{} 缓存命中率",
                                                            variant.response_model
                                                        ));
                                                    });
                                                ui.text(format_usd(variant.estimated_cost_usd))
                                                    .w(w_cost)
                                                    .text_size(11.5)
                                                    .mono()
                                                    .tabular_nums(true)
                                                    .muted()
                                                    .text_align(Align::End);
                                                ui.text(format_duration_ms(
                                                    variant.avg_ttft_ms.map(|v| v.round() as u64),
                                                ))
                                                .w(w_ttft)
                                                .text_size(11.5)
                                                .mono()
                                                .tabular_nums(true)
                                                .muted()
                                                .text_align(Align::End);
                                                ui.text(format_tps(variant.avg_tps))
                                                    .w(w_avg)
                                                    .text_size(11.5)
                                                    .mono()
                                                    .tabular_nums(true)
                                                    .muted()
                                                    .text_align(Align::End);
                                                ui.text(format_tps(variant.peak_tps))
                                                    .w(w_peak)
                                                    .text_size(11.5)
                                                    .mono()
                                                    .tabular_nums(true)
                                                    .muted()
                                                    .text_align(Align::End);
                                            });
                                        if v_resp.hovered() {
                                            ui.set_cursor(CursorIcon::Pointer);
                                        }
                                        if v_resp.clicked() {
                                            clicked_variant_filter = Some((
                                                row.model.clone(),
                                                variant.response_model.clone(),
                                            ));
                                        }
                                    }
                                }
                            });
                        }
                    });
            }
        });

    // Apply discrete interaction mutations once outside closures
    let mut hover_changed = false;
    if app.hovered_token_segment != next_hovered_token_seg {
        app.hovered_token_segment = next_hovered_token_seg;
        hover_changed = true;
    }
    if app.hovered_trend_idx != next_hovered_trend_idx {
        app.hovered_trend_idx = next_hovered_trend_idx;
        hover_changed = true;
    }
    if app.hovered_heatmap_idx != next_hovered_heatmap_idx {
        app.hovered_heatmap_idx = next_hovered_heatmap_idx;
        hover_changed = true;
    }
    if app.hovered_health_cell != next_hovered_health_cell {
        app.hovered_health_cell = next_hovered_health_cell;
        hover_changed = true;
    }
    if app.hovered_project_bucket != next_hovered_project_bucket {
        app.hovered_project_bucket = next_hovered_project_bucket;
        hover_changed = true;
    }
    if hover_changed {
        ui.request_repaint();
    }
    if next_metric != app.chart_metric {
        app.chart_metric = next_metric;
    }
    if let Some(scope) = clicked_scope_jump {
        app.filter.scope = scope;
        app.set_active_tab(ActiveTab::Requests);
        app.rebuild_view_slice();
    }
    if let Some(slice) = clicked_time_slice {
        // Clicking the same active slice toggles it back off
        if app
            .filter
            .time_slice
            .as_ref()
            .is_some_and(|cur| cur.label == slice.label)
        {
            app.filter.time_slice = None;
        } else {
            app.filter.time_slice = Some(slice);
        }
        app.rebuild_view_slice();
    }
    if let Some((model, slice)) = clicked_health_slice {
        let same_model = app
            .filter
            .model
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case(&model));
        let same_slice = app
            .filter
            .time_slice
            .as_ref()
            .is_some_and(|cur| cur.start_ms == slice.start_ms && cur.end_ms == slice.end_ms);
        if same_model && same_slice {
            app.filter.time_slice = None;
        } else {
            app.filter.model = Some(model);
            app.filter.response_model = None;
            app.filter.time_slice = Some(slice);
        }
        app.rebuild_view_slice();
    }
    if let Some((model, jump)) = clicked_model_filter {
        if !jump && app.filter.model.as_deref() == Some(model.as_str()) {
            app.filter.model = None;
        } else {
            app.filter.model = Some(model);
        }
        app.filter.response_model = None;
        if jump {
            app.set_active_tab(ActiveTab::Requests);
        }
        app.rebuild_view_slice();
    }
    if let Some((model, resp_model)) = clicked_variant_filter {
        app.filter.model = Some(model);
        app.filter.response_model = Some(resp_model);
        app.set_active_tab(ActiveTab::Requests);
        app.rebuild_view_slice();
    }
    if let Some((project, jump)) = clicked_project_filter {
        if !jump && app.filter.project.as_deref() == Some(project.as_str()) {
            app.filter.project = None;
        } else {
            app.filter.project = Some(project);
        }
        if jump {
            app.set_active_tab(ActiveTab::Requests);
        }
        app.rebuild_view_slice();
    }
    if let Some(model) = toggle_expand_model
        && !app.expanded_models.remove(&model)
    {
        app.expanded_models.insert(model);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_kpi_card(
    ui: &mut Ui<'_>,
    palette: &TokenPalette,
    title: &str,
    sparkline_aria: &str,
    icon: IconName,
    accent: Color,
    hero_value: &str,
    sparkline: &[f64],
    span_bounds: (i64, i64),
    value_kind: SparklineValueKind,
    footer: impl FnOnce(&mut Ui<'_>),
) {
    ui.telemetry_surface(palette)
        .accent_bar(accent)
        .hover_highlight()
        .px(14.0)
        .py(11.0)
        .gap(7.0)
        .children(|ui| {
            // Card header
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(title)
                        .text_size(12.0)
                        .font_semibold()
                        .text_color(palette.text_secondary);
                    ui.row()
                        .size(24, 24)
                        .center()
                        .bg(accent.alpha(if palette.is_dark { 0.16 } else { 0.12 }))
                        .border(1, accent.alpha(0.28))
                        .rounded(6)
                        .children(|ui| {
                            ui.icon(icon).size(13).text_color(accent);
                        });
                });

            // Hero tabular monospace metric value
            ui.text(hero_value)
                .text_size(22.0)
                .font_bold()
                .mono()
                .text_color(palette.text_primary)
                .tabular_nums(true)
                .truncate();

            // Interactive 32-bucket area sparkline (zero layout shift on hover)
            ui.sparkline(sparkline, accent, palette)
                .h(40.0)
                .span_bounds(span_bounds.0, span_bounds.1)
                .value_kind(value_kind)
                .aria_label(sparkline_aria);

            // Sub-metrics breakdown row
            ui.row().w_fill().gap(6).items_center().children(footer);
        });
}
