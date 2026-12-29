use chrono::{Local, TimeZone};
use cpui::{Align, Key, TableColumn, Tone, Ui};
use token_trace_core::{
    RequestScope, RequestStatus, RoutingStatus, format_cache_hit_rate, format_compact_count,
    format_duration_ms, format_tps, format_usd,
};

use crate::state::TokenTraceApp;
use crate::theme::{TokenPalette, anomaly_tone};

/// Renders Tab 2 (`请求追踪`): a full-height virtualized 10-column sortable/resizable table
/// capable of smoothly scrolling `50,000+` requests with `event_id`-anchored selection.
pub fn render_requests_table(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let total_all = app.snapshot.requests.len();
    let row_count = app.view.filtered_indices.len();
    let ov = &app.view.overview;

    let columns = [
        TableColumn::new("时间").w(96).sortable().resizable(),
        TableColumn::new("会话 / 项目")
            .w_fill()
            .sortable()
            .resizable(),
        TableColumn::new("模型").w(168).sortable().resizable(),
        TableColumn::new("状态").w(70).sortable().resizable(),
        TableColumn::new("速度 / TTFT")
            .w(96)
            .align(Align::End)
            .sortable()
            .resizable(),
        TableColumn::new("未缓存输入")
            .w(80)
            .align(Align::End)
            .sortable()
            .resizable(),
        TableColumn::new("缓存读取")
            .w(72)
            .align(Align::End)
            .sortable()
            .resizable(),
        TableColumn::new("缓存命中率")
            .w(84)
            .align(Align::End)
            .sortable()
            .resizable(),
        TableColumn::new("输出 (含思考)")
            .w(96)
            .align(Align::End)
            .sortable()
            .resizable(),
        TableColumn::new("预估费用")
            .w(68)
            .align(Align::End)
            .sortable()
            .resizable(),
    ];

    let mut selected = app.selected_row;
    let mut table_sort = app.cpui_table_sort();
    let mut table_widths = std::mem::take(&mut app.table_column_widths);

    let snapshot = &app.snapshot;
    let filtered = &app.view.filtered_indices;

    let table_resp = ui.column().fill().px(14).py(10).gap(8).children(|ui| {
        // Compact telemetry summary strip above the virtual table
        ui.row()
            .w_fill()
            .px(4)
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(format!(
                    "显示 {} / {} 条请求 · 总 Token {} · 命中率 {} · 预估 {}",
                    format_compact_count(row_count as u64, unit),
                    format_compact_count(total_all as u64, unit),
                    format_compact_count(ov.total_tokens, unit),
                    format_cache_hit_rate(ov.aggregate_cache_hit_rate),
                    format_usd(ov.estimated_cost_usd),
                ))
                .text_size(12.0)
                .text_color(palette.text_secondary)
                .tabular_nums(true);

                ui.spacer();
                ui.text("↑↓ 选择行 · Enter 打开详情 · Esc 关闭面板")
                    .text_size(11.0)
                    .muted();
            });

        // Virtualized Table (`ui.table` only builds visible rows!)
        ui.table(&columns, row_count)
            .h_fill()
            .row_height(44)
            .scrollbar_gutter()
            .selected(&mut selected)
            .sort(&mut table_sort)
            .column_widths(&mut table_widths)
            .show(|row, i| {
                let req = &snapshot.requests[filtered[i] as usize];

                // Col 1: 时间
                let ts_str = Local
                    .timestamp_millis_opt(req.raw.timestamp_ms)
                    .single()
                    .map(|dt| dt.format("%m-%d %H:%M:%S").to_string())
                    .unwrap_or_else(|| "—".to_string());
                row.cell(|ui| {
                    ui.text(ts_str)
                        .text_size(11.0)
                        .mono()
                        .muted()
                        .tabular_nums(true)
                        .truncate();
                });

                // Col 2: 会话 / 项目 (with 子代理:<type> & 压缩 badges)
                row.cell(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.text(&req.session_title)
                            .text_size(12.0)
                            .font_medium()
                            .text_color(palette.text_primary)
                            .w_fill()
                            .truncate();
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            match req.raw.scope {
                                RequestScope::Subagent => {
                                    let badge = req
                                        .raw
                                        .subagent_type
                                        .as_deref()
                                        .map(|t| format!("子代理:{t}"))
                                        .unwrap_or_else(|| "子代理".to_string());
                                    ui.badge(badge).primary();
                                }
                                RequestScope::Compaction => {
                                    ui.badge("压缩").warning();
                                }
                                RequestScope::Primary => {}
                            }
                            let sub_line = match &req.git_branch {
                                Some(branch) => format!("{} · {}", req.project_label, branch),
                                None => req.project_label.clone(),
                            };
                            ui.text(sub_line)
                                .text_size(10.5)
                                .muted()
                                .w_fill()
                                .truncate();
                        });
                    });
                });

                // Col 3: 模型 (App/CLI + ↳ responseModel / 异族返回 / ⇄ badges)
                row.cell(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.text(&req.raw.requested_model)
                                .text_size(11.5)
                                .font_medium()
                                .text_color(palette.text_primary)
                                .w_fill()
                                .truncate();
                            ui.badge(req.raw.sub_source.short_badge())
                                .tone(Tone::Neutral);
                            if req.model_switched {
                                ui.badge("⇄").warning();
                            }
                        });

                        match req.routing_status {
                            RoutingStatus::Mismatch => {
                                ui.row().w_fill().gap(4).items_center().children(|ui| {
                                    ui.badge("异族返回").danger();
                                    if let Some(ref resp) = req.raw.response_model {
                                        ui.text(format!("↳ {resp}"))
                                            .text_size(10.5)
                                            .mono()
                                            .text_color(palette.danger)
                                            .truncate();
                                    }
                                });
                            }
                            RoutingStatus::Variant => {
                                if let Some(ref resp) = req.raw.response_model {
                                    ui.text(format!("↳ {resp}"))
                                        .text_size(10.5)
                                        .mono()
                                        .text_color(palette.accent)
                                        .truncate();
                                }
                            }
                            RoutingStatus::Matched => {
                                if let Some(ref resp) = req.raw.response_model {
                                    ui.text(resp).text_size(10.5).mono().muted().truncate();
                                }
                            }
                        }
                    });
                });

                // Col 4: 状态 (成功/错误/取消 + ↻N)
                row.cell(|ui| {
                    ui.row().gap(4).items_center().children(|ui| {
                        let tone = match req.raw.status {
                            RequestStatus::Success => Tone::Success,
                            RequestStatus::Error => Tone::Danger,
                            RequestStatus::Canceled => Tone::Warning,
                        };
                        ui.badge(req.raw.status.display_name_zh()).tone(tone);
                        if req.raw.retries > 0 {
                            ui.badge(format!("↻{}", req.raw.retries)).warning();
                        }
                    });
                });

                // Col 5: 速度 / TTFT
                row.cell(|ui| {
                    ui.column().w_fill().items_end().gap(2).children(|ui| {
                        let tps_lbl = if req.speed.buffered_tail {
                            format!("{} [尾]", format_tps(req.speed.display_tps))
                        } else {
                            format_tps(req.speed.display_tps)
                        };
                        ui.text(tps_lbl)
                            .text_size(12.0)
                            .font_medium()
                            .text_color(if req.speed.buffered_tail {
                                palette.warning
                            } else {
                                palette.text_primary
                            })
                            .tabular_nums(true)
                            .truncate();
                        ui.text(format!(
                            "TTFT {}",
                            format_duration_ms(req.raw.timing.ttft_ms)
                        ))
                        .text_size(10.5)
                        .muted()
                        .tabular_nums(true)
                        .truncate();
                    });
                });

                // Col 6: 未缓存输入
                row.cell(|ui| {
                    ui.text(format_compact_count(req.raw.tokens.uncached_input, unit))
                        .text_size(12.0)
                        .tabular_nums(true)
                        .text_color(palette.text_primary)
                        .truncate();
                });

                // Col 7: 缓存读取
                row.cell(|ui| {
                    ui.text(format_compact_count(req.raw.tokens.cache_read, unit))
                        .text_size(12.0)
                        .tabular_nums(true)
                        .text_color(if req.raw.tokens.cache_read > 0 {
                            palette.cache_read
                        } else {
                            palette.text_muted
                        })
                        .truncate();
                });

                // Col 8: 缓存命中率 (color-coded + anomaly badge)
                row.cell(|ui| {
                    ui.column().w_fill().items_end().gap(2).children(|ui| {
                        let c = palette.cache_rate_color(req.cache_hit_rate);
                        ui.text(format_cache_hit_rate(req.cache_hit_rate))
                            .text_size(12.0)
                            .font_semibold()
                            .text_color(c)
                            .tabular_nums(true)
                            .truncate();
                        if let Some(ref anomaly) = req.cache_anomaly {
                            ui.badge(anomaly.kind.display_name_zh())
                                .tone(anomaly_tone(anomaly.kind));
                        }
                    });
                });

                // Col 9: 输出 (含思考)
                row.cell(|ui| {
                    ui.column().w_fill().items_end().gap(2).children(|ui| {
                        ui.text(format_compact_count(req.raw.tokens.output_tokens, unit))
                            .text_size(12.0)
                            .font_medium()
                            .text_color(palette.text_primary)
                            .tabular_nums(true)
                            .truncate();
                        if req.raw.tokens.thinking_tokens > 0 {
                            ui.text(format!(
                                "思 {}",
                                format_compact_count(req.raw.tokens.thinking_tokens, unit)
                            ))
                            .text_size(10.5)
                            .text_color(palette.thinking)
                            .tabular_nums(true)
                            .truncate();
                        }
                    });
                });

                // Col 10: 预估费用
                row.cell(|ui| {
                    ui.text(format_usd(req.estimated_cost_usd))
                        .text_size(12.0)
                        .tabular_nums(true)
                        .text_color(palette.text_primary)
                        .truncate();
                });
            })
    });

    app.table_column_widths = table_widths;

    // Handle sort header clicks
    if table_resp.sort_changed() {
        app.apply_cpui_table_sort(table_sort);
    }

    // Handle selection changes (click or keyboard navigation)
    if table_resp.changed() {
        app.select_row(selected);
    }

    // Open Request Detail Sheet on Enter/double-click OR clicking any data row (including an already-selected row!).
    // Checking `!table_resp.sort_changed()` and `table_resp.hovered().is_some()` ensures header sorts and empty space clicks never falsely open the sheet.
    if !table_resp.sort_changed() {
        if let Some(row_idx) = table_resp.activated() {
            app.select_row(Some(row_idx));
            app.detail_sheet_requested = true;
            ui.open_dialog("request-detail");
        } else if table_resp.response().clicked()
            && let Some(row_idx) = table_resp.hovered()
        {
            app.select_row(Some(row_idx));
            app.detail_sheet_requested = true;
            ui.open_dialog("request-detail");
        }
    }

    // Global table keyboard navigation when no modal/sheet blocks input
    if !ui.is_dialog_open("request-detail")
        && !ui.is_dialog_open("settings")
        && !ui.is_dialog_open("harness-catalog")
        && row_count > 0
    {
        if ui.key_pressed(Key::Down) {
            app.step_selection(1);
        } else if ui.key_pressed(Key::Up) {
            app.step_selection(-1);
        } else if ui.key_pressed(Key::Enter) && app.selected_row.is_some() {
            app.detail_sheet_requested = true;
            ui.open_dialog("request-detail");
        }
    }
}
