use cpui::{Align, CursorIcon, IconName, Rect, Sizing, Tone, Ui};
use token_trace_core::{
    ScopeFilter, TimeSliceFilter, format_cache_hit_rate, format_compact_count, format_duration_ms,
    format_tps, format_usd,
};

use crate::charts::{
    heatmap_cell_at_pos, heatmap_start_weekday_offset, paint_heatmap_371, paint_model_health_strip,
    paint_project_micro_heatmap, paint_share_bar, paint_sparkline, paint_token_composition_bar,
    paint_trend_chart, trend_bucket_at_x,
};
use crate::state::{ActiveTab, ChartMetric, TokenTraceApp};
use crate::theme::TokenPalette;

/// Renders Tab 1 (`数据概览`) inside a smooth vertical scroll viewport.
pub fn render_overview(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let ov = app.view.overview.clone();
    let active_slice_label = app.filter.time_slice.as_ref().map(|s| s.label.clone());
    let active_model_filter = app.filter.model.clone();
    let active_project_filter = app.filter.project.clone();

    let mut next_metric = app.chart_metric;
    let mut clicked_scope_jump: Option<ScopeFilter> = None;
    let mut clicked_time_slice: Option<TimeSliceFilter> = None;
    let mut clicked_model_filter: Option<(String, bool)> = None; // (model, jump_to_requests)
    let mut clicked_variant_filter: Option<(String, String)> = None; // (model, response_model)
    let mut clicked_project_filter: Option<(String, bool)> = None; // (project, jump_to_requests)
    let mut toggle_expand_model: Option<String> = None;

    ui.scroll()
        .fill()
        .scrollbar_gutter()
        .px(18)
        .py(14)
        .gap(14)
        .children(|ui| {
            // =========================================================================
            // 1. Four KPI Summary Cards with 32-Bucket Sparklines
            // =========================================================================
            ui.grid_cols(4).w_fill().gap(12).children(|ui| {
                // Card 1: 请求次数
                render_kpi_card(
                    ui,
                    palette,
                    "请求次数",
                    IconName::Zap,
                    palette.accent,
                    &format_compact_count(ov.total_requests as u64, unit),
                    &ov.kpi_sparklines.requests,
                    |ui| {
                        ui.text(format!(
                            "成功 {}",
                            format_compact_count(ov.success_count as u64, unit)
                        ))
                        .text_size(11.0)
                        .text_color(palette.success)
                        .tabular_nums(true);
                        if ov.error_count > 0 {
                            if ui
                                .button(format!("错误 {}", ov.error_count))
                                .link()
                                .small()
                                .clicked()
                            {
                                clicked_scope_jump = Some(ScopeFilter::ErrorOrRetry);
                            }
                        } else {
                            ui.text("错误 0").text_size(11.0).muted().tabular_nums(true);
                        }
                        if ov.retry_request_count > 0 {
                            ui.text(format!("重试 {}", ov.retry_request_count))
                                .text_size(11.0)
                                .text_color(palette.warning)
                                .tabular_nums(true);
                        }
                    },
                );

                // Card 2: 累计 Token + Cache Hit Rate
                render_kpi_card(
                    ui,
                    palette,
                    "累计 Token",
                    IconName::Database,
                    palette.cache_read,
                    &format_compact_count(ov.total_tokens, unit),
                    &ov.kpi_sparklines.tokens,
                    |ui| {
                        ui.text(format!(
                            "入 {} · 出 {}",
                            format_compact_count(ov.total_input_tokens, unit),
                            format_compact_count(ov.output_tokens, unit)
                        ))
                        .text_size(11.0)
                        .muted()
                        .tabular_nums(true)
                        .truncate();
                        ui.spacer();
                        let rate_color = palette.cache_rate_color(ov.aggregate_cache_hit_rate);
                        ui.text(format!(
                            "命中 {}",
                            format_cache_hit_rate(ov.aggregate_cache_hit_rate)
                        ))
                        .text_size(11.0)
                        .font_semibold()
                        .text_color(rate_color)
                        .tabular_nums(true);
                    },
                );

                // Card 3: 生成速度 & TTFT
                let speed_hero = ov
                    .throughput
                    .avg_tps
                    .map(|v| format!("{v:.1} tok/s"))
                    .unwrap_or_else(|| "—".to_string());
                render_kpi_card(
                    ui,
                    palette,
                    "生成速度 & TTFT",
                    IconName::Flame,
                    palette.thinking,
                    &speed_hero,
                    &ov.kpi_sparklines.avg_tps,
                    |ui| {
                        let peak_str = ov
                            .throughput
                            .peak_tps
                            .map(|v| format!("峰值 {v:.1}"))
                            .unwrap_or_else(|| "峰值 —".to_string());
                        let ttft_p50 = format_duration_ms(ov.ttft.p50_ms.map(|v| v.round() as u64));
                        let ttft_p90 = format_duration_ms(ov.ttft.p90_ms.map(|v| v.round() as u64));
                        ui.text(format!("{peak_str} · P50 {ttft_p50} · P90 {ttft_p90}"))
                            .text_size(11.0)
                            .muted()
                            .tabular_nums(true)
                            .truncate();
                    },
                );

                // Card 4: 预估等效费用 & 缓存节省
                let cost_hero = format_usd(ov.estimated_cost_usd);
                render_kpi_card(
                    ui,
                    palette,
                    "预估等效费用",
                    IconName::DollarSign,
                    palette.visible_output,
                    &cost_hero,
                    &ov.kpi_sparklines.cost_usd,
                    |ui| {
                        if let Some(saved) = ov.estimated_cache_savings_usd
                            && saved > 0.0
                        {
                            ui.text(format!("缓存省 {}", format_usd(Some(saved))))
                                .text_size(11.0)
                                .font_medium()
                                .text_color(palette.success)
                                .tabular_nums(true);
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
            // 2. Token Composition & Cache Efficiency Stacked Bar
            // =========================================================================
            {
                let comp = ov.token_composition;
                let ratios = comp.ratios();
                let p_copy = *palette;

                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("Token 构成与缓存效率")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            let rate_color = palette.cache_rate_color(ov.aggregate_cache_hit_rate);
                            ui.badge(format!(
                                "全局缓存命中率 {}",
                                format_cache_hit_rate(ov.aggregate_cache_hit_rate)
                            ))
                            .tone(
                                if ov.aggregate_cache_hit_rate.is_some_and(|r| r >= 0.70) {
                                    Tone::Success
                                } else if ov.aggregate_cache_hit_rate.is_some_and(|r| r >= 0.35) {
                                    Tone::Warning
                                } else {
                                    Tone::Neutral
                                },
                            );
                            if ov.cache_anomaly_count > 0
                                && ui
                                    .button(format!("缓存异常 {}", ov.cache_anomaly_count))
                                    .outline()
                                    .small()
                                    .icon(IconName::Warning)
                                    .clicked()
                            {
                                clicked_scope_jump = Some(ScopeFilter::CacheAnomaly);
                            }
                            if ov.routing_change_count > 0
                                && ui
                                    .button(format!("路由异动 {}", ov.routing_change_count))
                                    .outline()
                                    .small()
                                    .icon(IconName::ArrowLeftRight)
                                    .clicked()
                            {
                                clicked_scope_jump = Some(ScopeFilter::RoutingChange);
                            }
                            ui.spacer();
                            ui.text(format!(
                                "总计 {}  (不重复计入思考链)",
                                format_compact_count(comp.total_tokens, unit)
                            ))
                            .text_size(11.5)
                            .text_color(rate_color.mix(palette.text_secondary, 0.75))
                            .tabular_nums(true);
                        });

                        ui.canvas(Sizing::FILL, 14)
                            .pointer_events_none()
                            .aria_label("Token 构成比例条")
                            .paint(|p| paint_token_composition_bar(p, &comp, &p_copy));

                        // 4-segment legend row
                        ui.grid_cols(4).w_fill().gap(10).children(|ui| {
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
                            for (label, count, ratio, color) in segments {
                                ui.row().w_fill().gap(7).items_center().children(|ui| {
                                    ui.canvas(9, 9).pointer_events_none().paint(|p| {
                                        let (w, h) = p.size();
                                        if w <= 1.0 || h <= 1.0 {
                                            return;
                                        }
                                        p.rounded(Rect::new(0.0, 0.0, w, h), 3.0, color);
                                    });
                                    ui.text(label)
                                        .text_size(12.0)
                                        .text_color(palette.text_secondary);
                                    ui.spacer();
                                    ui.text(format!(
                                        "{} ({:.1}%)",
                                        format_compact_count(count, unit),
                                        ratio * 100.0
                                    ))
                                    .text_size(12.0)
                                    .font_medium()
                                    .tabular_nums(true)
                                    .text_color(palette.text_primary);
                                });
                            }
                        });
                    });
            }

            // =========================================================================
            // 3. Interactive Time-Series Trend Chart (with metric toggle + click drill-down)
            // =========================================================================
            {
                let buckets = &ov.trend_buckets;
                let p_copy = *palette;
                let hovered_idx = app.hovered_trend_idx;
                let slice_lbl = active_slice_label.as_deref();

                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("时序趋势分析")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            ui.text("悬停预览指标 · 点击柱体下钻筛选该时段")
                                .text_size(11.5)
                                .muted();
                            ui.spacer();
                            ui.segmented(&mut next_metric)
                                .small()
                                .aria_label("图表指标维度")
                                .children(|g| {
                                    g.item(ChartMetric::Tokens, ChartMetric::Tokens.label_zh());
                                    g.item(ChartMetric::Requests, ChartMetric::Requests.label_zh());
                                    g.item(ChartMetric::Cost, ChartMetric::Cost.label_zh());
                                });
                        });

                        let chart_resp = ui
                            .canvas(Sizing::FILL, 184)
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
                        if chart_resp.hovered() {
                            if let Some((px, _)) = ui.pointer() {
                                let local_x = px - rect.x;
                                let hit = trend_bucket_at_x(local_x, rect.w, buckets.len());
                                app.hovered_trend_idx = hit;
                                if hit.is_some() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                            }
                        } else if app.hovered_trend_idx.is_some() {
                            app.hovered_trend_idx = None;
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
            // 4. 371-Cell Local Daily Activity Heatmap (click any day to drill down)
            // =========================================================================
            {
                let cells = &ov.heatmap_371;
                let p_copy = *palette;
                let hovered_cell = app.hovered_heatmap_idx;
                let slice_lbl = active_slice_label.as_deref();

                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(8)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("年度活跃热力图（近 371 天 · 本地时区）")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            ui.spacer();
                            ui.row().gap(4).items_center().children(|ui| {
                                ui.text("低").text_size(10.5).muted();
                                for &c in &palette.heatmap {
                                    ui.canvas(10, 10).pointer_events_none().paint(|p| {
                                        let (w, h) = p.size();
                                        if w <= 1.0 || h <= 1.0 {
                                            return;
                                        }
                                        p.rounded(Rect::new(0.0, 0.0, w, h), 2.0, c);
                                    });
                                }
                                ui.text("高").text_size(10.5).muted();
                            });
                        });

                        let hm_resp = ui
                            .canvas(Sizing::FILL, 122)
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
                        if hm_resp.hovered() {
                            if let Some((px, py)) = ui.pointer() {
                                let hit = heatmap_cell_at_pos(
                                    px - rect.x,
                                    py - rect.y,
                                    rect.w,
                                    rect.h,
                                    cells.len(),
                                    start_offset,
                                );
                                app.hovered_heatmap_idx = hit;
                                if hit.is_some() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                            }
                        } else if app.hovered_heatmap_idx.is_some() {
                            app.hovered_heatmap_idx = None;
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
            // 5. 32-Slice Model Health Timeline
            // =========================================================================
            if !ov.model_health.is_empty() {
                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.surface)
                    .border(1, palette.border)
                    .rounded(10)
                    .children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("模型健康度时间轴（32 分片）")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            ui.spacer();
                            for (lbl, col) in [
                                ("正常", palette.health_ok),
                                ("重试/降级", palette.health_degraded),
                                ("错误", palette.health_err),
                                ("空闲", palette.health_idle),
                            ] {
                                ui.row().gap(4).items_center().children(|ui| {
                                    ui.canvas(8, 8).pointer_events_none().paint(|p| {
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

                        for row in &ov.model_health {
                            let slices = row.slices;
                            let p_copy = *palette;
                            let rate_pct = row.success_rate * 100.0;
                            let rate_color = if row.success_rate >= 0.98 {
                                palette.success
                            } else if row.success_rate >= 0.90 {
                                palette.warning
                            } else {
                                palette.danger
                            };

                            ui.row().w_fill().gap(10).items_center().children(|ui| {
                                ui.text(&row.model)
                                    .w(188)
                                    .text_size(12.0)
                                    .font_medium()
                                    .text_color(palette.text_primary)
                                    .truncate();
                                ui.canvas(Sizing::FILL, 18)
                                    .pointer_events_none()
                                    .paint(|p| paint_model_health_strip(p, &slices, &p_copy));
                                ui.text(format!("{rate_pct:.1}%"))
                                    .w(52)
                                    .text_size(12.0)
                                    .font_semibold()
                                    .text_align(Align::End)
                                    .text_color(rate_color)
                                    .tabular_nums(true);
                                ui.text(format!("{} 次", row.total_requests))
                                    .w(64)
                                    .text_size(11.5)
                                    .text_align(Align::End)
                                    .muted()
                                    .tabular_nums(true);
                            });
                        }
                    });
            }

            // =========================================================================
            // 6. Two-Column Model Share & Project/Workspace Usage Cards
            // =========================================================================
            ui.grid_cols(2).w_fill().gap(12).children(|ui| {
                // Left: Model Share Card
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
                                ui.text("模型占比分布")
                                    .font_semibold()
                                    .text_color(palette.text_primary);
                                ui.text("点击行筛选模型").text_size(11.0).muted();
                            });

                        for (idx, row) in ov.model_shares.iter().take(7).enumerate() {
                            let color = palette.model_color(idx);
                            let track = palette.health_idle;
                            let share = row.token_share;
                            let is_selected = active_model_filter
                                .as_deref()
                                .is_some_and(|m| m.eq_ignore_ascii_case(&row.model));
                            let row_bg = if is_selected {
                                palette.accent.alpha(0.12)
                            } else {
                                palette.surface
                            };
                            let hover_bg = palette.surface_elevated;

                            let (jumped, resp) = ui
                                .column()
                                .w_fill()
                                .p(7)
                                .gap(5)
                                .bg(row_bg)
                                .rounded(7)
                                .hover(|s| s.bg(hover_bg))
                                .children_with_response(|ui| {
                                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                                        ui.canvas(8, 8).pointer_events_none().paint(|p| {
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
                                        .tabular_nums(true)
                                        .text_color(palette.text_secondary);
                                        ui.button("请求").ghost().small().clicked()
                                    })
                                });
                            if resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if jumped {
                                clicked_model_filter = Some((row.model.clone(), true));
                            } else if resp.clicked() {
                                clicked_model_filter = Some((row.model.clone(), false));
                            }
                            ui.canvas(Sizing::FILL, 6)
                                .pointer_events_none()
                                .paint(|p| paint_share_bar(p, share, color, track));
                        }
                    });

                // Right: Project / Workspace Usage Card (with 28-bucket micro-heatmap)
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
                                ui.text("项目 / 工作区分布")
                                    .font_semibold()
                                    .text_color(palette.text_primary);
                                ui.text("含 28 分片活跃度微缩条").text_size(11.0).muted();
                            });

                        for row in ov.project_usages.iter().take(7) {
                            let is_selected = active_project_filter
                                .as_deref()
                                .is_some_and(|p| p == row.project_label);
                            let row_bg = if is_selected {
                                palette.accent.alpha(0.12)
                            } else {
                                palette.surface
                            };
                            let hover_bg = palette.surface_elevated;
                            let micro = row.micro_heatmap;
                            let p_copy = *palette;

                            let (jumped, resp) = ui
                                .row()
                                .w_fill()
                                .p(7)
                                .gap(8)
                                .bg(row_bg)
                                .rounded(7)
                                .items_center()
                                .hover(|s| s.bg(hover_bg))
                                .children_with_response(|ui| {
                                    ui.column().w_fill().gap(2).children(|ui| {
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
                                        .muted()
                                        .tabular_nums(true)
                                        .truncate();
                                    });

                                    ui.canvas(96, 16)
                                        .pointer_events_none()
                                        .paint(|p| paint_project_micro_heatmap(p, &micro, &p_copy));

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
            // 7. Model Statistics Breakdown Table (Expandable ↳ responseModel variants)
            // =========================================================================
            ui.column()
                .w_fill()
                .p(14)
                .gap(8)
                .bg(palette.surface)
                .border(1, palette.border)
                .rounded(10)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("模型统计明细")
                                .font_semibold()
                                .text_color(palette.text_primary);
                            ui.text("点击含多路由变体的模型行可展开查看 ↳ responseModel 独立指标")
                                .text_size(11.5)
                                .muted();
                        });

                    // Table header row
                    ui.row()
                        .w_fill()
                        .px(8)
                        .py(6)
                        .gap(8)
                        .bg(palette.surface_elevated)
                        .rounded(6)
                        .items_center()
                        .children(|ui| {
                            ui.text("模型")
                                .w_fill()
                                .text_size(11.5)
                                .font_semibold()
                                .muted();
                            ui.text("请求数")
                                .w(64)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("总 Token")
                                .w(86)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("缓存命中率")
                                .w(78)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("预估费用")
                                .w(76)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("平均 TTFT")
                                .w(74)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("平均速度")
                                .w(86)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                            ui.text("峰值速度")
                                .w(86)
                                .text_size(11.5)
                                .font_semibold()
                                .muted()
                                .text_align(Align::End);
                        });

                    for row in &ov.model_breakdown {
                        let has_variants = !row.variants.is_empty();
                        let expanded = app.expanded_models.contains(&row.model);
                        let hover_bg = palette.surface_elevated;
                        let rate_color = palette.cache_rate_color(row.cache_hit_rate);

                        ui.key(("model-breakdown", row.model.as_str()), |ui| {
                            let (action_expand, resp) = ui
                                .row()
                                .w_fill()
                                .px(8)
                                .py(7)
                                .gap(8)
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
                                        if row.variants.len() > 1 {
                                            ui.badge(format!("{} 变体", row.variants.len()))
                                                .tone(Tone::Accent);
                                        }
                                    });
                                    ui.text(format_compact_count(row.requests as u64, unit))
                                        .w(64)
                                        .text_size(12.0)
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                    ui.text(format_compact_count(row.total_tokens, unit))
                                        .w(86)
                                        .text_size(12.0)
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                    ui.text(format_cache_hit_rate(row.cache_hit_rate))
                                        .w(78)
                                        .text_size(12.0)
                                        .font_medium()
                                        .tabular_nums(true)
                                        .text_color(rate_color)
                                        .text_align(Align::End);
                                    ui.text(format_usd(row.estimated_cost_usd))
                                        .w(76)
                                        .text_size(12.0)
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                    ui.text(format_duration_ms(
                                        row.avg_ttft_ms.map(|v| v.round() as u64),
                                    ))
                                    .w(74)
                                    .text_size(12.0)
                                    .muted()
                                    .tabular_nums(true)
                                    .text_align(Align::End);
                                    ui.text(format_tps(row.avg_tps))
                                        .w(86)
                                        .text_size(12.0)
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                    ui.text(format_tps(row.peak_tps))
                                        .w(86)
                                        .text_size(12.0)
                                        .muted()
                                        .tabular_nums(true)
                                        .text_align(Align::End);
                                    expand_clicked
                                });

                            if resp.hovered() && has_variants {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if action_expand || (resp.clicked() && has_variants) {
                                toggle_expand_model = Some(row.model.clone());
                            } else if resp.clicked() {
                                clicked_model_filter = Some((row.model.clone(), true));
                            }

                            // Indented ↳ <responseModel> child variant sub-rows
                            if expanded {
                                for variant in &row.variants {
                                    let v_rate_color =
                                        palette.cache_rate_color(variant.cache_hit_rate);
                                    let (_, v_resp) = ui
                                        .row()
                                        .w_fill()
                                        .pl(28)
                                        .pr(8)
                                        .py(5)
                                        .gap(8)
                                        .bg(palette.surface_elevated.alpha(0.65))
                                        .rounded(5)
                                        .items_center()
                                        .hover(|s| s.bg(palette.accent.alpha(0.10)))
                                        .children_with_response(|ui| {
                                            ui.text(format!("↳ {}", variant.response_model))
                                                .w_fill()
                                                .text_size(11.5)
                                                .mono()
                                                .text_color(palette.text_secondary)
                                                .truncate();
                                            ui.text(format_compact_count(
                                                variant.requests as u64,
                                                unit,
                                            ))
                                            .w(64)
                                            .text_size(11.5)
                                            .tabular_nums(true)
                                            .muted()
                                            .text_align(Align::End);
                                            ui.text(format_compact_count(
                                                variant.total_tokens,
                                                unit,
                                            ))
                                            .w(86)
                                            .text_size(11.5)
                                            .tabular_nums(true)
                                            .muted()
                                            .text_align(Align::End);
                                            ui.text(format_cache_hit_rate(variant.cache_hit_rate))
                                                .w(78)
                                                .text_size(11.5)
                                                .tabular_nums(true)
                                                .text_color(v_rate_color)
                                                .text_align(Align::End);
                                            ui.text(format_usd(variant.estimated_cost_usd))
                                                .w(76)
                                                .text_size(11.5)
                                                .tabular_nums(true)
                                                .muted()
                                                .text_align(Align::End);
                                            ui.text(format_duration_ms(
                                                variant.avg_ttft_ms.map(|v| v.round() as u64),
                                            ))
                                            .w(74)
                                            .text_size(11.5)
                                            .tabular_nums(true)
                                            .muted()
                                            .text_align(Align::End);
                                            ui.text(format_tps(variant.avg_tps))
                                                .w(86)
                                                .text_size(11.5)
                                                .tabular_nums(true)
                                                .muted()
                                                .text_align(Align::End);
                                            ui.text(format_tps(variant.peak_tps))
                                                .w(86)
                                                .text_size(11.5)
                                                .tabular_nums(true)
                                                .muted()
                                                .text_align(Align::End);
                                        });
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
        });

    // Apply discrete interaction mutations once outside closures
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
    icon: IconName,
    accent: cpui::Color,
    hero_value: &str,
    sparkline: &[f64],
    footer: impl FnOnce(&mut Ui<'_>),
) {
    ui.column()
        .w_fill()
        .p(14)
        .gap(8)
        .bg(palette.surface)
        .border(1, palette.border)
        .rounded(10)
        .children(|ui| {
            // Card header
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(title)
                        .text_size(12.0)
                        .font_medium()
                        .text_color(palette.text_secondary);
                    ui.row()
                        .size(24, 24)
                        .center()
                        .bg(accent.alpha(0.14))
                        .rounded(6)
                        .children(|ui| {
                            ui.icon(icon).size(13).text_color(accent);
                        });
                });

            // Hero tabular metric value
            ui.text(hero_value)
                .text_size(22.0)
                .font_bold()
                .text_color(palette.text_primary)
                .tabular_nums(true)
                .truncate();

            // 32-bucket area sparkline
            ui.canvas(Sizing::FILL, 32)
                .pointer_events_none()
                .paint(|p| paint_sparkline(p, sparkline, accent));

            // Sub-metrics breakdown row
            ui.row().w_fill().gap(6).items_center().children(footer);
        });
}
