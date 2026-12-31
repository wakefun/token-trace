use std::sync::Arc;

use chrono::{Local, TimeZone};
use cpui::accesskit::Role;
use cpui::{Align, CursorIcon, IconName, Key, Response, Sizing, Style, Tone, Ui, Widget};
use token_trace_core::{
    RequestRecord, RequestScope, RequestStatus, RoutingStatus, UnitMode, export_requests_json,
    format_cache_hit_rate, format_compact_count, format_duration_ms, format_tps, format_usd,
};
use token_trace_engine::{MAX_REQUEST_COL_WIDTH, TableDensity};

use crate::components::{MetricPillExt, MicroBarExt, MicroBarSegment, TokenUiExt};
use crate::state::TokenTraceApp;
use crate::theme::{TokenPalette, anomaly_tone};

/// Matches `cpui 0.4.3`'s `scroll::GUTTER` (`BAR_WIDE 10.0 + 2 * BAR_INSET 2.0`).
const SCROLLBAR_GUTTER: f32 = 14.0;
const ROW_PAD_X: f32 = 12.0;
const COL_GAP: f32 = 10.0;
const MIN_COL_WIDTH: f32 = 48.0;
/// Number of columns rendered in the `请求追踪` virtualized table.
pub const REQUEST_COLUMN_COUNT: usize = COLUMN_SPECS.len();
const RESIZE_HANDLE_W: f32 = 7.0;
/// Centers the 7px resize handle inside the 10px column gap without occupying flex width.
const RESIZE_HANDLE_PAST: f32 = 8.5;

#[derive(Clone, Copy)]
struct ColumnSpec {
    aria_title: &'static str,
    default_width: Option<f32>,
    min_width: f32,
    align: Align,
    thinking_highlight: bool,
}

const COLUMN_SPECS: [ColumnSpec; 10] = [
    ColumnSpec {
        aria_title: "时间",
        default_width: Some(96.0),
        min_width: MIN_COL_WIDTH,
        align: Align::Start,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "会话",
        default_width: None,
        min_width: 188.0,
        align: Align::Start,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "模型",
        default_width: Some(204.0),
        min_width: MIN_COL_WIDTH,
        align: Align::Start,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "状态",
        default_width: Some(72.0),
        min_width: MIN_COL_WIDTH,
        align: Align::Start,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "速度 / TTFT",
        default_width: Some(148.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "未缓存输入",
        default_width: Some(80.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "缓存读取",
        default_width: Some(74.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "缓存命中率",
        default_width: Some(114.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: false,
    },
    ColumnSpec {
        aria_title: "输出(含思考)",
        default_width: Some(96.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: true,
    },
    ColumnSpec {
        aria_title: "预估费用",
        default_width: Some(76.0),
        min_width: MIN_COL_WIDTH,
        align: Align::End,
        thinking_highlight: false,
    },
];

/// Computes the minimum logical content width required by the 10-column table (including row
/// padding, scrollbar gutter, and inter-column gaps) given current user column overrides.
pub fn required_table_content_width(widths: &[f32]) -> f32 {
    let cols_min_sum: f32 = COLUMN_SPECS
        .iter()
        .enumerate()
        .map(|(idx, spec)| {
            let user_w = widths.get(idx).copied().unwrap_or(-1.0);
            if user_w >= 0.0 {
                user_w.max(MIN_COL_WIDTH)
            } else {
                spec.default_width.unwrap_or(spec.min_width)
            }
        })
        .sum();
    cols_min_sum
        + 2.0 * ROW_PAD_X
        + SCROLLBAR_GUTTER
        + (COLUMN_SPECS.len().saturating_sub(1) as f32) * COL_GAP
}

fn resolved_col_sizing(spec: ColumnSpec, user_width: f32) -> (Sizing, f32) {
    if user_width >= 0.0 {
        (Sizing::Fixed(user_width.max(MIN_COL_WIDTH)), MIN_COL_WIDTH)
    } else if let Some(fixed) = spec.default_width {
        (Sizing::Fixed(fixed), spec.min_width)
    } else {
        (Sizing::FILL, spec.min_width)
    }
}

fn cell_style(spec: ColumnSpec, user_width: f32) -> Style {
    let (sizing, min_w) = resolved_col_sizing(spec, user_width);
    let mut style = Style::row()
        .w(sizing)
        .min_w(min_w)
        .items_center()
        .overflow_hidden();
    style = match spec.align {
        Align::Center => style.justify_center(),
        Align::End => style.justify_end(),
        _ => style.justify_start(),
    };
    style
}

fn cell_style_with_micro_bar(spec: ColumnSpec, user_width: f32) -> Style {
    let (sizing, min_w) = resolved_col_sizing(spec, user_width);
    Style::row()
        .w(sizing)
        .min_w(min_w)
        .items_center()
        .justify_end()
}

fn micro_bar_width_for_col(spec: ColumnSpec, user_width: f32) -> f32 {
    let effective_w = if user_width >= 0.0 {
        user_width.max(MIN_COL_WIDTH)
    } else {
        spec.default_width.unwrap_or(spec.min_width)
    };
    (effective_w - 2.0).clamp(24.0, 56.0)
}

struct HeaderSortCell {
    spec: ColumnSpec,
    sort_dir: Option<cpui::SortDirection>,
    palette: TokenPalette,
}

impl Widget for HeaderSortCell {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let header_color = if self.sort_dir.is_some() {
            self.palette.text_primary
        } else {
            self.palette.text_secondary
        };
        let arrow_first = matches!(self.spec.align, Align::End);

        let mut container = ui
            .row()
            .w_fill()
            .h_fill()
            .gap(4)
            .items_center()
            .rounded(4)
            .hover(|s| s.bg(self.palette.border_subtle.alpha(0.65)));
        container = match self.spec.align {
            Align::Center => container.justify_center(),
            Align::End => container.justify_end(),
            _ => container.justify_start(),
        };

        let (_, resp) = container.children_with_response(|ui| {
            if arrow_first {
                render_sort_indicator(ui, self.sort_dir, &self.palette);
            }
            if self.spec.thinking_highlight {
                ui.row().gap(0).items_center().children(|ui| {
                    ui.text("输出(")
                        .text_size(11.5)
                        .font_semibold()
                        .text_color(header_color)
                        .truncate();
                    ui.text("含思考")
                        .text_size(11.5)
                        .font_semibold()
                        .text_color(self.palette.thinking)
                        .truncate();
                    ui.text(")")
                        .text_size(11.5)
                        .font_semibold()
                        .text_color(header_color)
                        .truncate();
                });
            } else {
                ui.text(self.spec.aria_title)
                    .text_size(11.5)
                    .font_semibold()
                    .text_color(header_color)
                    .truncate();
            }
            if !arrow_first {
                render_sort_indicator(ui, self.sort_dir, &self.palette);
            }
        });

        if resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}

fn render_sort_indicator(
    ui: &mut Ui<'_>,
    dir: Option<cpui::SortDirection>,
    palette: &TokenPalette,
) {
    if let Some(d) = dir {
        let icon = match d {
            cpui::SortDirection::Ascending => IconName::ArrowUp,
            cpui::SortDirection::Descending => IconName::ArrowDown,
        };
        ui.icon(icon).size(12).text_color(palette.text_primary);
    }
}

struct ResizeHandleWidget {
    active: bool,
    palette: TokenPalette,
}

impl Widget for ResizeHandleWidget {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let line_color = if self.active {
            self.palette.accent
        } else {
            self.palette.border
        };
        let bar_style = Style::row()
            .w(RESIZE_HANDLE_W)
            .px(3)
            .py(3)
            .absolute()
            .top(0)
            .bottom(0)
            .right(-RESIZE_HANDLE_PAST);
        let (_, resp) = ui
            .container(bar_style)
            .hover(|s| s.bg(self.palette.accent.alpha(0.10)))
            .children_with_response(|ui| {
                ui.container(Style::default().fill().rounded(2).bg(line_color))
                    .children(|_| {});
            });
        if resp.hovered() || resp.pressed() {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
        }
        resp
    }
}

struct TraceRowWidget<'a> {
    req: &'a RequestRecord,
    widths: &'a [f32],
    selected: bool,
    density: TableDensity,
    unit: UnitMode,
    palette: TokenPalette,
}

impl Widget for TraceRowWidget<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let req = self.req;
        let palette = &self.palette;
        let sel_bg = palette
            .accent
            .alpha(if palette.is_dark { 0.18 } else { 0.11 });
        let base_bg = if self.selected {
            sel_bg
        } else {
            palette.surface
        };
        let hover_bg = if self.selected {
            sel_bg
        } else {
            palette.surface_hover
        };
        let (pad_top, pad_bottom) = match self.density {
            TableDensity::Compact => (5.0_f32, 7.0_f32),
            TableDensity::Comfortable => (9.0_f32, 11.0_f32),
        };

        let (_, resp) = ui
            .column()
            .w_fill()
            .gap(0)
            .bg(base_bg)
            .hover(|s| s.bg(hover_bg))
            .children_with_response(|ui| {
                // Zero-width-impact orbital selection indicator bar on the left margin
                if self.selected {
                    ui.container(
                        Style::default()
                            .absolute()
                            .left(0)
                            .top(2)
                            .bottom(2)
                            .w(3)
                            .rounded_r(2)
                            .bg(palette.accent),
                    )
                    .children(|_| {});
                }

                ui.row()
                    .w_fill()
                    .px(ROW_PAD_X)
                    .pt(pad_top)
                    .pb(pad_bottom)
                    .gap(COL_GAP)
                    .items_center()
                    .children(|ui| {
                        // Col 0: 时间 (1 line)
                        let ts_str = Local
                            .timestamp_millis_opt(req.raw.timestamp_ms)
                            .single()
                            .map(|dt| dt.format("%m-%d %H:%M:%S").to_string())
                            .unwrap_or_else(|| "—".to_string());
                        ui.container(cell_style(COLUMN_SPECS[0], self.widths[0]))
                            .children(|ui| {
                                ui.text(ts_str)
                                    .text_size(11.0)
                                    .mono()
                                    .muted()
                                    .tabular_nums(true)
                                    .truncate();
                            });

                        // Col 1: 会话 (1 line: optional inline 子代理/压缩 badge + session title, zero project/branch)
                        ui.container(cell_style(COLUMN_SPECS[1], self.widths[1]))
                            .gap(5)
                            .children(|ui| {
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
                                ui.text(req.session_title.as_ref())
                                    .text_size(12.0)
                                    .font_medium()
                                    .text_color(palette.text_primary)
                                    .w_fill()
                                    .truncate();
                            });

                        // Col 2: 模型 (1 line on Matched; 2 lines strictly on Variant / Mismatch)
                        ui.container(cell_style(COLUMN_SPECS[2], self.widths[2]))
                            .children(|ui| match req.routing_status {
                                RoutingStatus::Matched => {
                                    render_model_line_one(ui, req, palette);
                                }
                                RoutingStatus::Variant => {
                                    ui.column().w_fill().gap(2).children(|ui| {
                                        render_model_line_one(ui, req, palette);
                                        if let Some(ref resp_model) = req.raw.response_model {
                                            ui.text(format!("↳ {resp_model}"))
                                                .text_size(10.5)
                                                .mono()
                                                .text_color(palette.accent)
                                                .w_fill()
                                                .truncate();
                                        }
                                    });
                                }
                                RoutingStatus::Mismatch => {
                                    ui.column().w_fill().gap(2).children(|ui| {
                                        render_model_line_one(ui, req, palette);
                                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                                            ui.badge("异族返回").danger();
                                            if let Some(ref resp_model) = req.raw.response_model {
                                                ui.text(format!("↳ {resp_model}"))
                                                    .text_size(10.5)
                                                    .mono()
                                                    .text_color(palette.danger)
                                                    .w_fill()
                                                    .truncate();
                                            }
                                        });
                                    });
                                }
                            });

                        // Col 3: 状态 (1 line: status badge + optional ↻N)
                        ui.container(cell_style(COLUMN_SPECS[3], self.widths[3]))
                            .gap(4)
                            .children(|ui| {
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

                        // Col 4: 速度 / TTFT (1 line: speed [尾] + inline muted · <ttft> when > 0)
                        ui.container(cell_style(COLUMN_SPECS[4], self.widths[4]))
                            .gap(4)
                            .children(|ui| {
                                let tps_lbl = if req.speed.buffered_tail {
                                    format!("{} [尾]", format_tps(req.speed.display_tps))
                                } else {
                                    format_tps(req.speed.display_tps)
                                };
                                ui.text(tps_lbl)
                                    .text_size(11.5)
                                    .font_medium()
                                    .text_color(if req.speed.buffered_tail {
                                        palette.warning
                                    } else {
                                        palette.text_primary
                                    })
                                    .tabular_nums(true)
                                    .truncate();
                                if let Some(ttft_ms) = req.raw.timing.ttft_ms.filter(|&ms| ms > 0) {
                                    ui.text(format!("· {}", format_duration_ms(Some(ttft_ms))))
                                        .text_size(10.5)
                                        .muted()
                                        .tabular_nums(true)
                                        .truncate();
                                }
                            });

                        // Col 5: 未缓存输入 (1 line)
                        ui.container(cell_style(COLUMN_SPECS[5], self.widths[5]))
                            .children(|ui| {
                                ui.text(format_compact_count(
                                    req.raw.tokens.uncached_input,
                                    self.unit,
                                ))
                                .text_size(12.0)
                                .tabular_nums(true)
                                .text_color(palette.text_primary)
                                .truncate();
                            });

                        // Col 6: 缓存读取 (1 line)
                        ui.container(cell_style(COLUMN_SPECS[6], self.widths[6]))
                            .children(|ui| {
                                ui.text(format_compact_count(req.raw.tokens.cache_read, self.unit))
                                    .text_size(12.0)
                                    .tabular_nums(true)
                                    .text_color(if req.raw.tokens.cache_read > 0 {
                                        palette.cache_read
                                    } else {
                                        palette.text_muted
                                    })
                                    .truncate();
                            });

                        // Col 7: 缓存命中率 (1 line: optional inline anomaly badge + hit rate + 2px absolute bottom MicroBar)
                        let cache_bar_w = micro_bar_width_for_col(COLUMN_SPECS[7], self.widths[7]);
                        ui.container(cell_style_with_micro_bar(COLUMN_SPECS[7], self.widths[7]))
                            .children(|ui| {
                                ui.row()
                                    .w_fill()
                                    .gap(4)
                                    .items_center()
                                    .justify_end()
                                    .overflow_hidden()
                                    .children(|ui| {
                                        if let Some(ref anomaly) = req.cache_anomaly {
                                            ui.badge(anomaly.kind.display_name_zh())
                                                .tone(anomaly_tone(anomaly.kind));
                                        }
                                        let c = palette.cache_rate_color(req.cache_hit_rate);
                                        ui.text(format_cache_hit_rate(req.cache_hit_rate))
                                            .text_size(12.0)
                                            .font_semibold()
                                            .text_color(c)
                                            .tabular_nums(true)
                                            .truncate();
                                    });
                                if let Some(rate) = req.cache_hit_rate.filter(|r| r.is_finite()) {
                                    ui.container(
                                        Style::row()
                                            .absolute()
                                            .right(0)
                                            .bottom(-4.5)
                                            .w(cache_bar_w)
                                            .h(2),
                                    )
                                    .children(|ui| {
                                        ui.micro_bar(
                                            rate.clamp(0.0, 1.0) as f32,
                                            palette.cache_rate_color(req.cache_hit_rate),
                                            palette.surface_sunken,
                                        )
                                        .w_fill()
                                        .h(2.0)
                                        .rounded(1.0)
                                        .aria_label(format!("{} 缓存命中率", req.raw.event_id));
                                    });
                                }
                            });

                        // Col 8: 输出(含思考) (1 line: <out>/<think> with purple <think> when > 0 + 2px absolute bottom MicroBar)
                        let out_bar_w = micro_bar_width_for_col(COLUMN_SPECS[8], self.widths[8]);
                        ui.container(cell_style_with_micro_bar(COLUMN_SPECS[8], self.widths[8]))
                            .children(|ui| {
                                ui.row()
                                    .w_fill()
                                    .gap(0)
                                    .items_center()
                                    .justify_end()
                                    .overflow_hidden()
                                    .children(|ui| {
                                        let out_str = format_compact_count(
                                            req.raw.tokens.output_tokens,
                                            self.unit,
                                        );
                                        if req.raw.tokens.thinking_tokens > 0 {
                                            let think_str = format_compact_count(
                                                req.raw.tokens.thinking_tokens,
                                                self.unit,
                                            );
                                            ui.text(out_str)
                                                .text_size(12.0)
                                                .font_medium()
                                                .text_color(palette.text_primary)
                                                .tabular_nums(true)
                                                .truncate();
                                            ui.text("/")
                                                .text_size(11.5)
                                                .text_color(palette.text_muted)
                                                .truncate();
                                            ui.text(think_str)
                                                .text_size(12.0)
                                                .font_medium()
                                                .text_color(palette.thinking)
                                                .tabular_nums(true)
                                                .truncate();
                                        } else {
                                            ui.text(out_str)
                                                .text_size(12.0)
                                                .font_medium()
                                                .text_color(palette.text_primary)
                                                .tabular_nums(true)
                                                .truncate();
                                        }
                                    });
                                if req.raw.tokens.output_tokens > 0 {
                                    let out = req.raw.tokens.output_tokens as f32;
                                    let think_frac = (req.raw.tokens.thinking_tokens as f32 / out)
                                        .clamp(0.0, 1.0);
                                    let vis_frac = (1.0 - think_frac).clamp(0.0, 1.0);
                                    let mut segments = Vec::with_capacity(2);
                                    if vis_frac > 0.0 {
                                        segments.push(MicroBarSegment::new(
                                            vis_frac,
                                            palette.visible_output,
                                        ));
                                    }
                                    if think_frac > 0.0 {
                                        segments.push(MicroBarSegment::new(
                                            think_frac,
                                            palette.thinking,
                                        ));
                                    }
                                    ui.container(
                                        Style::row()
                                            .absolute()
                                            .right(0)
                                            .bottom(-4.5)
                                            .w(out_bar_w)
                                            .h(2),
                                    )
                                    .children(|ui| {
                                        ui.micro_bar_segmented(segments, palette.surface_sunken)
                                            .w_fill()
                                            .h(2.0)
                                            .rounded(1.0)
                                            .segment_gap(1.0)
                                            .aria_label(format!("{} 输出构成", req.raw.event_id));
                                    });
                                }
                            });

                        // Col 9: 预估费用 (1 line)
                        ui.container(cell_style(COLUMN_SPECS[9], self.widths[9]))
                            .children(|ui| {
                                ui.text(format_usd(req.estimated_cost_usd))
                                    .text_size(12.0)
                                    .tabular_nums(true)
                                    .text_color(palette.text_primary)
                                    .truncate();
                            });
                    });

                // Crisp 1px row hairline divider
                ui.row()
                    .w_fill()
                    .h(1)
                    .bg(palette.border_subtle)
                    .children(|_| {});
            });

        if resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}

fn render_model_line_one(ui: &mut Ui<'_>, req: &RequestRecord, palette: &TokenPalette) {
    ui.row().w_fill().gap(4).items_center().children(|ui| {
        ui.text(req.raw.requested_model.as_ref())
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
}

enum RowContextAction {
    OpenDetail(usize),
    FilterSession(String),
    FilterParentSession(u32),
    FilterModel(String),
    CopyEventId(String),
    CopyFullJson(u32),
}

/// Renders Tab 2 (`请求追踪`): a full-height variable-height virtualized 10-column sortable &
/// resizable list capable of smoothly scrolling `50,000+` requests with `event_id`-anchored
/// selection (1-line compact rows on `Matched`, 2-line rows strictly on `Variant` / `Mismatch`).
pub fn render_requests_table(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let unit = app.settings.unit_mode;
    let total_all = app.snapshot.requests.len();
    let row_count = app.view.filtered_indices.len();
    let ov = &app.view.overview;

    if app.table_column_widths.len() != COLUMN_SPECS.len() {
        app.table_column_widths.resize(COLUMN_SPECS.len(), -1.0);
    }

    let current_sort = app.cpui_table_sort();
    let prev_density = app.settings.request_table_density;
    let mut next_density = prev_density;
    let has_custom_widths = app.has_custom_column_widths();
    let had_active_resize = app.active_column_resize.is_some();

    let mut table_widths = std::mem::take(&mut app.table_column_widths);
    let mut active_resize = app.active_column_resize;
    let pointer_x = ui.pointer().map(|(x, _)| x);
    let selected_row = app.selected_row;

    let mut clicked_sort_col: Option<usize> = None;
    let mut clicked_row_idx: Option<usize> = None;
    let mut right_clicked_row_idx: Option<usize> = None;
    let mut context_action: Option<RowContextAction> = None;
    let mut resize_still_pressed = false;
    let mut widths_reset_by_double_click = false;
    let mut reset_col_widths = false;

    let snapshot = &app.snapshot;
    let filtered = &app.view.filtered_indices;

    let list_resp = ui.column().fill().px(14).py(10).gap(8).children(|ui| {
        let toolbar_w = ui.available_width();
        let req_count_label = if row_count == total_all {
            format_compact_count(row_count as u64, unit)
        } else {
            format!(
                "{} / {}",
                format_compact_count(row_count as u64, unit),
                format_compact_count(total_all as u64, unit),
            )
        };
        let sort_col_idx = current_sort
            .map(|s| s.column)
            .unwrap_or(0)
            .min(COLUMN_SPECS.len() - 1);
        let sort_arrow = match current_sort.map(|s| s.direction) {
            Some(cpui::SortDirection::Ascending) => "↑",
            _ => "↓",
        };
        let sort_label = format!("{} {sort_arrow}", COLUMN_SPECS[sort_col_idx].aria_title);

        // Orbital Workbench Toolbar: live slice MetricPills + density switcher + reset column widths
        ui.telemetry_surface(palette)
            .elevated()
            .px(10.0)
            .py(6.0)
            .rounded(8.0)
            .children(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.metric_pill("请求数", req_count_label, palette);
                    ui.metric_pill(
                        "累计 Token",
                        format_compact_count(ov.total_tokens, unit),
                        palette,
                    );
                    ui.metric_pill(
                        "命中率",
                        format_cache_hit_rate(ov.aggregate_cache_hit_rate),
                        palette,
                    )
                    .value_color(palette.cache_rate_color(ov.aggregate_cache_hit_rate));
                    ui.metric_pill("预估费用", format_usd(ov.estimated_cost_usd), palette);

                    if toolbar_w >= 960.0 {
                        ui.metric_pill("排序", sort_label, palette)
                            .mono_value(false)
                            .value_color(palette.accent);
                    }

                    ui.spacer();

                    if toolbar_w >= 1160.0 {
                        ui.text("↑↓ 选择 · Enter 详情 · 右键取证")
                            .text_size(11.0)
                            .muted()
                            .truncate();
                    }

                    ui.segmented(&mut next_density)
                        .small()
                        .aria_label("表格密度")
                        .children(|g| {
                            g.item(TableDensity::Compact, "紧凑");
                            g.item(TableDensity::Comfortable, "舒适");
                        });

                    if ui
                        .button("重置列宽")
                        .outline()
                        .small()
                        .icon(IconName::RotateCcw)
                        .disabled(!has_custom_widths)
                        .tooltip("恢复 10 列默认宽度并清除自定义列宽")
                        .clicked()
                    {
                        reset_col_widths = true;
                    }
                });
            });

        // Framed Table Container: Outer horizontal scroll keeps sticky 10-column header and
        // variable-height virtual list in exact pixel lockstep whenever content exceeds viewport.
        ui.column()
            .fill()
            .bg(palette.surface)
            .border(1, palette.border)
            .rounded(8)
            .gap(0)
            .children(|ui| {
                let viewport_w = ui.available_width();
                let required_w = required_table_content_width(&table_widths);
                let content_w = viewport_w.max(required_w);
                let needs_h_scroll = required_w > viewport_w + 0.5;

                let mut h_scroll = ui.scroll().flex_row().fill();
                if needs_h_scroll {
                    h_scroll = h_scroll.scrollbar_gutter();
                }

                h_scroll.children(|ui| {
                    ui.column().w(content_w).h_fill().gap(0).children(|ui| {
                        // Sticky Header Row (right-padded by SCROLLBAR_GUTTER to match `ui.list.scrollbar_gutter()`)
                        ui.row()
                            .w_fill()
                            .pl(ROW_PAD_X)
                            .pr(ROW_PAD_X + SCROLLBAR_GUTTER)
                            .py(7)
                            .gap(COL_GAP)
                            .bg(palette.surface_elevated)
                            .items_center()
                            .children(|ui| {
                                for (col_idx, spec) in COLUMN_SPECS.iter().copied().enumerate() {
                                    let (sizing, min_w) =
                                        resolved_col_sizing(spec, table_widths[col_idx]);
                                    let sort_dir = current_sort
                                        .filter(|s| s.column == col_idx)
                                        .map(|s| s.direction);
                                    let is_resizing =
                                        active_resize.is_some_and(|(c, _, _)| c == col_idx);

                                    let wrap_style =
                                        Style::row().w(sizing).min_w(min_w).h(20).items_center();
                                    ui.container(wrap_style).children(|ui| {
                                        let header_resp = ui
                                            .add(HeaderSortCell {
                                                spec,
                                                sort_dir,
                                                palette: *palette,
                                            })
                                            .aria_role(Role::ColumnHeader)
                                            .aria_label(spec.aria_title)
                                            .response();

                                        if header_resp.clicked() {
                                            clicked_sort_col = Some(col_idx);
                                        }

                                        // Draggable resize handle centered in the column gap
                                        let handle_resp = ui
                                            .add(ResizeHandleWidget {
                                                active: is_resizing,
                                                palette: *palette,
                                            })
                                            .aria_role(Role::Splitter)
                                            .aria_label(spec.aria_title)
                                            .response();

                                        if handle_resp.double_clicked() {
                                            table_widths[col_idx] = -1.0;
                                            widths_reset_by_double_click = true;
                                            if active_resize.is_some_and(|(c, _, _)| c == col_idx) {
                                                active_resize = None;
                                            }
                                        } else if handle_resp.pressed() {
                                            resize_still_pressed = true;
                                            if let Some(cur_x) = pointer_x {
                                                let (grab_x, start_w) = match active_resize {
                                                    Some((c, gx, sw)) if c == col_idx => (gx, sw),
                                                    _ => {
                                                        let shown_w = if header_resp.rect().w > 0.0
                                                        {
                                                            header_resp.rect().w
                                                        } else if table_widths[col_idx] >= 0.0 {
                                                            table_widths[col_idx]
                                                        } else {
                                                            spec.default_width
                                                                .unwrap_or(spec.min_width)
                                                        };
                                                        active_resize =
                                                            Some((col_idx, cur_x, shown_w));
                                                        (cur_x, shown_w)
                                                    }
                                                };
                                                let delta = cur_x - grab_x;
                                                if delta.abs() >= 0.5 {
                                                    table_widths[col_idx] = (start_w + delta)
                                                        .clamp(
                                                            MIN_COL_WIDTH,
                                                            f32::from(MAX_REQUEST_COL_WIDTH),
                                                        );
                                                }
                                            }
                                        }
                                    });
                                }
                            });

                        // 1px Header Divider
                        ui.row().w_fill().h(1).bg(palette.border).children(|_| {});

                        let estimated_row_h = match next_density {
                            TableDensity::Compact => 30,
                            TableDensity::Comfortable => 38,
                        };

                        // Variable-Height Virtualized List (builds only visible rows even for 50,000+ entries)
                        ui.list(row_count)
                            .estimated_row_height(estimated_row_h)
                            .h_fill()
                            .scrollbar_gutter()
                            .row_key(|i| {
                                snapshot.requests[filtered[i] as usize]
                                    .raw
                                    .event_id
                                    .as_ref()
                            })
                            .show(|ui, i| {
                                let req = &snapshot.requests[filtered[i] as usize];
                                let is_selected = selected_row == Some(i);
                                let row_resp = ui
                                    .add(TraceRowWidget {
                                        req,
                                        widths: &table_widths,
                                        selected: is_selected,
                                        density: next_density,
                                        unit,
                                        palette: *palette,
                                    })
                                    .aria_role(Role::Row)
                                    .response();

                                if row_resp.clicked() {
                                    clicked_row_idx = Some(i);
                                }
                                if row_resp.secondary_clicked() {
                                    right_clicked_row_idx = Some(i);
                                }

                                let has_parent = req.raw.parent_cascade_id.is_some()
                                    || req.raw.root_cascade_id.is_some()
                                    || req.raw.scope == RequestScope::Subagent;

                                ui.context_menu(&row_resp).children(|ui| {
                                    if ui.menu_item("查看请求详情").icon(IconName::Eye).clicked()
                                    {
                                        context_action = Some(RowContextAction::OpenDetail(i));
                                    }
                                    if ui.menu_item("仅看此会话").icon(IconName::Filter).clicked()
                                    {
                                        context_action = Some(RowContextAction::FilterSession(
                                            req.raw.conversation_id.to_string(),
                                        ));
                                    }
                                    if has_parent
                                        && ui
                                            .menu_item("过滤父会话")
                                            .icon(IconName::Layers)
                                            .clicked()
                                    {
                                        context_action =
                                            Some(RowContextAction::FilterParentSession(req.id));
                                    }
                                    if ui.menu_item("按此模型筛选").icon(IconName::Cpu).clicked()
                                    {
                                        context_action = Some(RowContextAction::FilterModel(
                                            req.raw.requested_model.to_string(),
                                        ));
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("复制 Event ID").icon(IconName::Copy).clicked()
                                    {
                                        context_action = Some(RowContextAction::CopyEventId(
                                            req.raw.event_id.to_string(),
                                        ));
                                    }
                                    if ui
                                        .menu_item("复制完整 JSON")
                                        .icon(IconName::FileJson)
                                        .clicked()
                                    {
                                        context_action =
                                            Some(RowContextAction::CopyFullJson(req.id));
                                    }
                                });
                            })
                    })
                })
            })
    });

    app.table_column_widths = table_widths;
    app.active_column_resize = if resize_still_pressed {
        active_resize
    } else {
        None
    };

    if next_density != prev_density {
        app.set_request_table_density(next_density);
    }
    if reset_col_widths {
        app.reset_request_column_widths();
    } else if widths_reset_by_double_click || (had_active_resize && !resize_still_pressed) {
        app.sync_request_column_widths_to_settings();
    }

    // Apply sort header clicks without ever opening the detail sheet
    if let Some(col_idx) = clicked_sort_col {
        let next = match current_sort {
            Some(s) if s.column == col_idx => match s.direction {
                cpui::SortDirection::Ascending => Some(cpui::Sort::descending(col_idx)),
                cpui::SortDirection::Descending => Some(cpui::Sort::ascending(col_idx)),
            },
            _ => Some(cpui::Sort::descending(col_idx)),
        };
        app.apply_cpui_table_sort(next);
    }

    // Anchor row selection on right-click without opening the detail sheet automatically
    if let Some(row_idx) = right_clicked_row_idx {
        app.select_row(Some(row_idx));
    }

    // Execute forensic row context menu actions immediately
    let handled_context_action = context_action.is_some();
    if let Some(action) = context_action {
        match action {
            RowContextAction::OpenDetail(row_idx) => {
                app.select_row(Some(row_idx));
                app.detail_sheet_requested = true;
                ui.open_dialog("request-detail");
            }
            RowContextAction::FilterSession(conv_id) => {
                app.filter.conversation_id = Some(conv_id);
                app.rebuild_view_slice();
            }
            RowContextAction::FilterParentSession(req_id) => {
                let snapshot = Arc::clone(&app.snapshot);
                if let Some(rec) = snapshot.request_by_id(req_id) {
                    app.filter_parent_session_of(rec);
                }
            }
            RowContextAction::FilterModel(model) => {
                app.filter.model = Some(model);
                app.filter.response_model = None;
                app.rebuild_view_slice();
            }
            RowContextAction::CopyEventId(ev_id) => {
                ui.copy_text(&ev_id);
                ui.toast("已复制 Event ID").success();
            }
            RowContextAction::CopyFullJson(req_id) => {
                if let Some(rec) = app.snapshot.request_by_id(req_id) {
                    let payload = export_requests_json(&[rec]).unwrap_or_default();
                    ui.copy_text(&payload);
                    ui.toast("已复制完整请求 JSON").success();
                }
            }
        }
    }

    // Open Request Detail Sheet on any data row click (including re-clicking an already-selected row)
    if clicked_sort_col.is_none()
        && !handled_context_action
        && let Some(row_idx) = clicked_row_idx
    {
        app.select_row(Some(row_idx));
        app.detail_sheet_requested = true;
        ui.open_dialog("request-detail");
    }

    // Global list keyboard navigation when no modal/sheet blocks input
    if !handled_context_action
        && right_clicked_row_idx.is_none()
        && !ui.is_dialog_open("request-detail")
        && !ui.is_dialog_open("settings")
        && !ui.is_dialog_open("harness-catalog")
        && !ui.is_dialog_open("auto-update")
        && !ui.is_dialog_open(crate::components::COMMAND_PALETTE_DIALOG_ID)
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

    // Programmatically reveal off-screen selection when stepped via keyboard or detail sheet Prev/Next
    if app.scroll_to_selected {
        app.scroll_to_selected = false;
        if let Some(sel) = app.selected_row {
            ui.scroll_to_row(&list_resp, sel);
        }
    }
}
