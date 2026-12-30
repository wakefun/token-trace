use chrono::{Datelike, NaiveDate};
use cpui::{
    Color, ColorStop, FillRule, Font, GradientShape, LineCap, Painter, Path, Rect, StrokeStyle,
};
use token_trace_core::{
    HealthSliceStatus, HeatmapCell, ModelHealthSlice, TokenComposition, TrendBucket, UnitMode,
    format_compact_count, format_usd,
};

use crate::components::sparkline::append_monotone_cubic_curve;
use crate::state::ChartMetric;
use crate::theme::TokenPalette;

/// Paints a smooth 32-bucket area sparkline with a top highlight stroke and end dot.
pub fn paint_sparkline(p: &mut Painter<'_>, values: &[f64], color: Color) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 || values.is_empty() {
        return;
    }

    let max_v = values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0_f64, f64::max);

    let pad_top = 4.0;
    let pad_bottom = 2.0;
    let plot_h = (h - pad_top - pad_bottom).max(1.0);

    if max_v <= 0.0 {
        p.line(
            (0.0, h - pad_bottom - 1.0),
            (w, h - pad_bottom - 1.0),
            1.2,
            color.alpha(0.28),
        );
        return;
    }

    let count = values.len();
    let step_x = if count > 1 { w / (count - 1) as f32 } else { w };

    let mut line = Path::new();
    let mut area = Path::new();
    let mut last_pt = (0.0_f32, h - pad_bottom);

    for (i, &val) in values.iter().enumerate() {
        let ratio = (val.max(0.0) / max_v).clamp(0.0, 1.0) as f32;
        let x = (i as f32 * step_x).min(w);
        let y = pad_top + plot_h * (1.0 - ratio);
        if i == 0 {
            line.move_to(x, y);
            area.move_to(x, h - pad_bottom);
            area.line_to(x, y);
        } else {
            line.line_to(x, y);
            area.line_to(x, y);
        }
        last_pt = (x, y);
    }

    area.line_to(last_pt.0, h - pad_bottom);
    area.close();

    let stops = [
        ColorStop::new(color.alpha(0.30), 0.0),
        ColorStop::new(color.alpha(0.02), 1.0),
    ];
    p.fill_path_gradient(
        &area,
        FillRule::NonZero,
        GradientShape::Linear(180.0),
        &stops,
        Rect::new(0.0, 0.0, w, h),
    );
    p.stroke_path(&line, StrokeStyle::new(1.75).cap(LineCap::Round), color);
    p.rounded(
        Rect::new(
            (last_pt.0 - 2.5).max(0.0),
            (last_pt.1 - 2.5).max(0.0),
            5.0,
            5.0,
        ),
        2.5,
        color,
    );
}

// =============================================================================
// 4-Segment Interactive Token Composition Bar
// =============================================================================

const TOKEN_SEG_GAP: f32 = 2.0;

/// Computes `(segment_idx, x_start, seg_width)` spans for positive segments in the
/// 4-segment Token Composition bar. Shared identically between painting and hit-testing.
fn token_segment_spans(width: f32, comp: &TokenComposition) -> Vec<(usize, f32, f32)> {
    if width <= 1.0 || comp.total_tokens == 0 {
        return Vec::new();
    }
    let ratios = comp.ratios();
    let active: Vec<(usize, f32)> = ratios
        .iter()
        .enumerate()
        .filter(|(_, r)| **r > 0.0)
        .map(|(i, r)| (i, *r as f32))
        .collect();
    if active.is_empty() {
        return Vec::new();
    }

    let gap = if active.len() > 1 { TOKEN_SEG_GAP } else { 0.0 };
    let total_gap = gap * (active.len() - 1) as f32;
    let avail_w = (width - total_gap).max(1.0);

    let mut out = Vec::with_capacity(active.len());
    let mut x = 0.0_f32;
    for (pos, (seg_idx, ratio)) in active.iter().enumerate() {
        let is_last = pos + 1 == active.len();
        let seg_w = if is_last {
            (width - x).max(0.0)
        } else {
            (avail_w * *ratio).max(2.0).min((width - x).max(0.0))
        };
        out.push((*seg_idx, x, seg_w));
        x += seg_w + gap;
    }
    out
}

/// Maps a pointer `local_x` inside the 4-segment Token Composition bar to segment index (`0..=3`):
/// `0 = cache_read`, `1 = uncached_input`, `2 = thinking`, `3 = visible_output`.
pub fn token_segment_at_x(local_x: f32, width: f32, comp: &TokenComposition) -> Option<usize> {
    if !local_x.is_finite()
        || !width.is_finite()
        || width <= 1.0
        || local_x < 0.0
        || local_x > width
    {
        return None;
    }
    let spans = token_segment_spans(width, comp);
    if spans.is_empty() {
        return None;
    }
    for (idx, &(seg_idx, x, seg_w)) in spans.iter().enumerate() {
        let end = x + seg_w;
        if local_x >= x && local_x <= end {
            return Some(seg_idx);
        }
        // Smoothly assign the narrow 2px separator gap to the nearer adjacent segment
        if idx + 1 < spans.len() {
            let next_x = spans[idx + 1].1;
            if local_x > end && local_x < next_x {
                let mid = (end + next_x) * 0.5;
                return Some(if local_x <= mid {
                    seg_idx
                } else {
                    spans[idx + 1].0
                });
            }
        }
    }
    spans.last().map(|&(seg_idx, _, _)| seg_idx)
}

/// Paints the 4-segment proportional Token Composition bar summing to 100% of `total_tokens`.
pub fn paint_token_composition_bar(
    p: &mut Painter<'_>,
    comp: &TokenComposition,
    palette: &TokenPalette,
) {
    paint_token_composition_bar_interactive(p, comp, palette, None, 0.0);
}

/// Paints the 4-segment proportional Token Composition bar with optional smooth hover focus
/// (`focus_amount` in `[0.0, 1.0]`, typically driven by `ui.animate` for zero-motion safety).
pub fn paint_token_composition_bar_interactive(
    p: &mut Painter<'_>,
    comp: &TokenComposition,
    palette: &TokenPalette,
    hovered_segment: Option<usize>,
    focus_amount: f32,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let radius = (h / 2.0).min(7.0);
    p.rounded(Rect::new(0.0, 0.0, w, h), radius, palette.health_idle);

    let spans = token_segment_spans(w, comp);
    if spans.is_empty() {
        return;
    }

    let colors = [
        palette.cache_read,
        palette.uncached_input,
        palette.thinking,
        palette.visible_output,
    ];
    let focus = focus_amount.clamp(0.0, 1.0);

    for (pos, &(seg_idx, x, seg_w)) in spans.iter().enumerate() {
        if seg_w <= 0.25 {
            continue;
        }
        let is_first = pos == 0;
        let is_last = pos + 1 == spans.len();
        let corners = [
            if is_first { radius } else { 2.0 },
            if is_last { radius } else { 2.0 },
            if is_last { radius } else { 2.0 },
            if is_first { radius } else { 2.0 },
        ];
        let base_color = colors[seg_idx];
        let is_focused = hovered_segment == Some(seg_idx);

        if hovered_segment.is_some() && !is_focused {
            let dimmed_alpha = 1.0 - 0.58 * focus;
            p.rounded(
                Rect::new(x, 0.0, seg_w, h),
                corners,
                base_color.alpha(dimmed_alpha),
            );
        } else {
            let top_tint = base_color.mix(
                if palette.is_dark {
                    Color::hex(0xFFFFFF)
                } else {
                    base_color
                },
                if is_focused { 0.16 * focus } else { 0.08 },
            );
            let stops = [
                ColorStop::new(top_tint, 0.0),
                ColorStop::new(base_color, 1.0),
            ];
            p.fill_gradient(
                Rect::new(x, 0.0, seg_w, h),
                corners,
                GradientShape::Linear(180.0),
                &stops,
            );
            if is_focused && focus > 0.01 {
                // Crisp luminous top edge highlight on the active segment
                p.rounded(
                    Rect::new(x, 0.0, seg_w, 2.0),
                    [corners[0], corners[1], 0.0, 0.0],
                    palette.text_primary.alpha(0.65 * focus),
                );
            }
        }
    }
}

// =============================================================================
// Enhanced Time-Series Trend Chart (Moving Average + Peak Marker + Crosshair)
// =============================================================================

/// Geometry constants for the Trend Chart canvas (shared between painting and hit-testing).
const TREND_PAD_LEFT: f32 = 58.0;
const TREND_PAD_RIGHT: f32 = 16.0;
const TREND_PAD_TOP: f32 = 22.0;
const TREND_PAD_BOTTOM: f32 = 24.0;

/// Maps a pointer `local_x` inside the Trend Chart canvas to the hovered bucket index.
pub fn trend_bucket_at_x(local_x: f32, width: f32, bucket_count: usize) -> Option<usize> {
    if bucket_count == 0
        || !local_x.is_finite()
        || !width.is_finite()
        || width <= TREND_PAD_LEFT + TREND_PAD_RIGHT + 4.0
    {
        return None;
    }
    let plot_w = width - TREND_PAD_LEFT - TREND_PAD_RIGHT;
    if local_x < TREND_PAD_LEFT || local_x > TREND_PAD_LEFT + plot_w {
        return None;
    }
    let rel = (local_x - TREND_PAD_LEFT) / plot_w;
    let idx = (rel * bucket_count as f32).floor() as usize;
    Some(idx.min(bucket_count - 1))
}

/// Computes an adaptive centered moving average over `values` without zero-padding boundaries
/// (3-point window for `<= 12` buckets, 5-point window for `> 12` buckets).
pub fn compute_moving_average(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let radius = if n <= 12 { 1 } else { 2 };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let lo = i.saturating_sub(radius);
        let hi = (i + radius).min(n - 1);
        let mut sum = 0.0_f64;
        let mut count = 0usize;
        for &v in &values[lo..=hi] {
            if v.is_finite() {
                sum += v;
                count += 1;
            }
        }
        out.push(if count > 0 { sum / count as f64 } else { 0.0 });
    }
    out
}

fn bucket_metric_value(b: &TrendBucket, metric: ChartMetric) -> f64 {
    match metric {
        ChartMetric::Tokens => b.tokens as f64,
        ChartMetric::Requests => b.requests as f64,
        ChartMetric::Cost => b.cost_usd,
    }
}

fn format_metric_axis(value: f64, metric: ChartMetric, unit: UnitMode) -> String {
    match metric {
        ChartMetric::Tokens => format_compact_count(value.round().max(0.0) as u64, unit),
        ChartMetric::Requests => format_compact_count(value.round().max(0.0) as u64, unit),
        ChartMetric::Cost => format_usd(Some(value.max(0.0))),
    }
}

/// Paints the interactive Time-Series Trend Chart with Y-axis gridlines, gradient bars,
/// smooth moving-average curve overlay, peak bucket beacon, active slice highlight,
/// hover crosshair, and four-way bounds-clamped multi-metric tooltip card.
pub fn paint_trend_chart(
    p: &mut Painter<'_>,
    buckets: &[TrendBucket],
    metric: ChartMetric,
    unit: UnitMode,
    palette: &TokenPalette,
    hovered_idx: Option<usize>,
    active_slice_label: Option<&str>,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let plot_x = TREND_PAD_LEFT;
    let plot_y = TREND_PAD_TOP;
    let plot_w = (w - TREND_PAD_LEFT - TREND_PAD_RIGHT).max(1.0);
    let plot_h = (h - TREND_PAD_TOP - TREND_PAD_BOTTOM).max(1.0);

    let values: Vec<f64> = buckets
        .iter()
        .map(|b| bucket_metric_value(b, metric).max(0.0))
        .collect();
    let total_val: f64 = values.iter().copied().sum();

    let mut max_val = 0.0_f64;
    let mut peak_idx: Option<usize> = None;
    for (i, &val) in values.iter().enumerate() {
        if val.is_finite() && val > max_val {
            max_val = val;
            peak_idx = Some(i);
        }
    }

    let y_max = if max_val > 0.0 { max_val * 1.16 } else { 1.0 };

    let mut axis_font = Font::mono(10.5);
    axis_font.tabular_nums = true;

    // Horizontal grid lines & Y-axis ticks (4 rows: 0%, 33%, 66%, 100%)
    for step in 0..=3 {
        let frac = step as f32 / 3.0;
        let y = plot_y + plot_h * (1.0 - frac);
        p.line((plot_x, y), (plot_x + plot_w, y), 1.0, palette.grid_line);
        let tick_val = y_max * frac as f64;
        let label = format_metric_axis(tick_val, metric, unit);
        let tw = p.measure(axis_font, &label);
        let lx = (plot_x - tw - 8.0).max(2.0);
        p.text(axis_font, (lx, y - 6.0), label, palette.text_muted);
    }

    if buckets.is_empty() {
        return;
    }

    let count = buckets.len();
    let slot_w = plot_w / count as f32;
    let bar_gap = (slot_w * 0.22).clamp(2.0, 8.0);
    let bar_w = (slot_w - bar_gap).max(3.0);

    let (series_color, ma_color) = match metric {
        ChartMetric::Tokens => (palette.prism_blue, palette.prism_pink),
        ChartMetric::Requests => (palette.prism_cyan, palette.prism_violet),
        ChartMetric::Cost => (palette.visible_output, palette.prism_cyan),
    };

    // Draw gradient bars
    let mut bar_tops: Vec<(f32, f32)> = Vec::with_capacity(count);
    for (i, b) in buckets.iter().enumerate() {
        let val = values[i];
        let is_hovered = hovered_idx == Some(i);
        let is_selected = active_slice_label.is_some_and(|lbl| lbl == b.label);

        let cx = plot_x + i as f32 * slot_w + slot_w * 0.5;
        let bx = cx - bar_w * 0.5;

        if is_hovered {
            p.rounded(
                Rect::new(
                    plot_x + i as f32 * slot_w + 1.0,
                    plot_y,
                    (slot_w - 2.0).max(2.0),
                    plot_h,
                ),
                4.0,
                series_color.alpha(if palette.is_dark { 0.11 } else { 0.08 }),
            );
        }

        if val > 0.0 {
            let ratio = (val / y_max).clamp(0.0, 1.0) as f32;
            let bh = (plot_h * ratio).max(3.0);
            let by = plot_y + plot_h - bh;
            bar_tops.push((cx, by));
            let bar_rect = Rect::new(bx, by, bar_w, bh);
            let top_color = if is_hovered || is_selected {
                series_color
            } else {
                series_color.alpha(0.86)
            };
            let bot_color = if is_hovered || is_selected {
                series_color.alpha(0.48)
            } else {
                series_color.alpha(0.22)
            };
            let stops = [
                ColorStop::new(top_color, 0.0),
                ColorStop::new(bot_color, 1.0),
            ];
            p.fill_gradient(
                bar_rect,
                [4.0, 4.0, 1.0, 1.0],
                GradientShape::Linear(180.0),
                &stops,
            );

            if is_selected {
                p.rounded(Rect::new(bx, by, bar_w, 2.5), 1.0, palette.text_primary);
            }
        } else {
            bar_tops.push((cx, plot_y + plot_h));
            p.rounded(
                Rect::new(bx, plot_y + plot_h - 2.0, bar_w, 2.0),
                1.0,
                palette.grid_line,
            );
        }
    }

    // Smooth Moving-Average Curve Overlay
    let ma_values = compute_moving_average(&values);
    let ma_pts: Vec<(f32, f32)> = ma_values
        .iter()
        .enumerate()
        .map(|(i, &mv)| {
            let cx = plot_x + i as f32 * slot_w + slot_w * 0.5;
            let ratio = (mv.max(0.0) / y_max).clamp(0.0, 1.0) as f32;
            let y = plot_y + plot_h * (1.0 - ratio);
            (cx, y)
        })
        .collect();

    if max_val > 0.0 && ma_pts.len() >= 2 {
        let mut ma_path = Path::new();
        ma_path.move_to(ma_pts[0].0, ma_pts[0].1);
        append_monotone_cubic_curve(&mut ma_path, &ma_pts);
        // Subtle glow underlay + crisp foreground curve
        p.stroke_path(
            &ma_path,
            StrokeStyle::new(4.0).cap(LineCap::Round),
            ma_color.alpha(0.18),
        );
        p.stroke_path(
            &ma_path,
            StrokeStyle::new(1.8).cap(LineCap::Round),
            ma_color.alpha(0.92),
        );

        if count <= 32 {
            for &(mx, my) in &ma_pts {
                p.rounded(
                    Rect::new(mx - 1.8, my - 1.8, 3.6, 3.6),
                    1.8,
                    ma_color.alpha(0.85),
                );
            }
        }
    }

    // Peak Bucket Beacon Marker
    if let Some(pi) = peak_idx
        && max_val > 0.0
    {
        let (px, py) = bar_tops[pi];
        p.rounded(
            Rect::new(px - 5.5, py - 5.5, 11.0, 11.0),
            5.5,
            series_color.alpha(0.24),
        );
        p.rounded(
            Rect::new(px - 3.0, py - 3.0, 6.0, 6.0),
            3.0,
            palette.surface,
        );
        p.rounded(Rect::new(px - 2.0, py - 2.0, 4.0, 4.0), 2.0, series_color);

        let mut peak_font = Font::mono(9.5).bold();
        peak_font.tabular_nums = true;
        let peak_lbl = format!("峰值 {}", format_metric_axis(max_val, metric, unit));
        let pw = p.measure(peak_font, &peak_lbl) + 10.0;
        let lx = (px - pw * 0.5).clamp(plot_x, (plot_x + plot_w - pw).max(plot_x));
        let ly = (py - 20.0).max(2.0);
        p.rounded(Rect::new(lx, ly, pw, 15.0), 4.0, series_color.alpha(0.16));
        p.text(peak_font, (lx + 5.0, ly + 2.0), peak_lbl, series_color);
    }

    // X-axis labels evenly spaced so zero labels overlap
    let max_labels = ((plot_w / 56.0).floor() as usize).clamp(2, 10);
    let stride = count.div_ceil(max_labels).max(1);
    for i in (0..count).step_by(stride) {
        let lbl = &buckets[i].label;
        let cx = plot_x + i as f32 * slot_w + slot_w * 0.5;
        let tw = p.measure(axis_font, lbl);
        let lx = (cx - tw * 0.5).clamp(plot_x, (w - tw - 4.0).max(plot_x));
        p.text(
            axis_font,
            (lx, plot_y + plot_h + 6.0),
            lbl,
            palette.text_muted,
        );
    }

    // Hover crosshair + MA node highlight + four-way clamped multi-metric tooltip
    if let Some(idx) = hovered_idx.filter(|&i| i < count) {
        let b = &buckets[idx];
        let val = values[idx];
        let (cx, by) = bar_tops[idx];

        p.line(
            (cx, plot_y),
            (cx, plot_y + plot_h),
            1.0,
            series_color.alpha(0.70),
        );
        if val > 0.0 {
            p.line(
                (plot_x, by),
                (plot_x + plot_w, by),
                0.75,
                series_color.alpha(0.26),
            );
        }
        if let Some(&(mx, my)) = ma_pts.get(idx)
            && max_val > 0.0
        {
            p.rounded(
                Rect::new(mx - 4.5, my - 4.5, 9.0, 9.0),
                4.5,
                ma_color.alpha(0.28),
            );
            p.rounded(Rect::new(mx - 2.5, my - 2.5, 5.0, 5.0), 2.5, ma_color);
        }

        let primary_str = format_metric_axis(val, metric, unit);
        let total_pct = if total_val > 0.0 {
            (val / total_val) * 100.0
        } else {
            0.0
        };
        let peak_pct = if max_val > 0.0 {
            (val / max_val) * 100.0
        } else {
            0.0
        };
        let ma_str = format_metric_axis(ma_values[idx], metric, unit);

        let title = format!("{}  ·  {}", b.label, primary_str);
        let line2 = format!(
            "Token {}  ·  {} 请求  ·  {}",
            format_compact_count(b.tokens, unit),
            b.requests,
            format_usd(Some(b.cost_usd))
        );
        let line3 =
            format!("占窗口 {total_pct:.1}% · 峰值比 {peak_pct:.0}% · 均线 {ma_str} · 点击下钻");
        paint_canvas_tooltip_lines(
            p,
            (cx, (by - 6.0).max(plot_y + 4.0)),
            (w, h),
            &title,
            &[line2.as_str(), line3.as_str()],
            palette,
        );
    }
}

// =============================================================================
// 371-Cell Local Daily Activity Heatmap & Vitals
// =============================================================================

/// Computed activity vitals for the 371-day local calendar heatmap header.
#[derive(Debug, Clone, PartialEq)]
pub struct HeatmapVitals {
    pub active_days: usize,
    pub current_streak: usize,
    pub max_streak: usize,
    pub peak_day_date: Option<NaiveDate>,
    pub peak_day_value: f64,
    pub peak_day_label: String,
}

/// Computes `活跃天数`, `当前/最长连续活跃`, and `单日峰值` for the 371-cell daily heatmap.
pub fn compute_heatmap_vitals(
    cells: &[HeatmapCell],
    metric: ChartMetric,
    unit: UnitMode,
) -> HeatmapVitals {
    let mut active_days = 0usize;
    let mut max_streak = 0usize;
    let mut run = 0usize;
    let mut peak_date: Option<NaiveDate> = None;
    let mut peak_val = 0.0_f64;

    for cell in cells {
        if cell.requests > 0 {
            active_days += 1;
            run += 1;
            if run > max_streak {
                max_streak = run;
            }
        } else {
            run = 0;
        }
        let v = match metric {
            ChartMetric::Tokens => cell.tokens as f64,
            ChartMetric::Requests => cell.requests as f64,
            ChartMetric::Cost => cell.cost_usd,
        };
        if v.is_finite() && v > peak_val {
            peak_val = v;
            peak_date = Some(cell.date);
        }
    }

    // Current streak: start from today (last cell); if today has 0 requests yet, allow
    // continuing from yesterday so an ongoing daily streak doesn't reset at midnight.
    let current_streak = if cells.is_empty() {
        0
    } else {
        let start_idx = if cells.last().is_some_and(|c| c.requests > 0) {
            Some(cells.len() - 1)
        } else if cells.len() >= 2 && cells[cells.len() - 2].requests > 0 {
            Some(cells.len() - 2)
        } else {
            None
        };
        match start_idx {
            Some(mut i) => {
                let mut streak = 0usize;
                loop {
                    if cells[i].requests > 0 {
                        streak += 1;
                    } else {
                        break;
                    }
                    if i == 0 {
                        break;
                    }
                    i -= 1;
                }
                streak
            }
            None => 0,
        }
    };

    let peak_day_label = match peak_date {
        Some(d) if peak_val > 0.0 => {
            format!(
                "{} · {}",
                d.format("%m-%d"),
                format_metric_axis(peak_val, metric, unit)
            )
        }
        _ => "—".to_string(),
    };

    HeatmapVitals {
        active_days,
        current_streak,
        max_streak,
        peak_day_date: peak_date,
        peak_day_value: peak_val,
        peak_day_label,
    }
}

/// Geometry layout for the 371-Cell (53 weeks x 7 days) local wall-clock activity heatmap.
const HEATMAP_PAD_LEFT: f32 = 28.0;
const HEATMAP_PAD_TOP: f32 = 20.0;
const HEATMAP_PAD_RIGHT: f32 = 8.0;
const HEATMAP_PAD_BOTTOM: f32 = 8.0;
const HEATMAP_GAP: f32 = 3.0;

fn heatmap_grid_metrics(
    width: f32,
    height: f32,
    cell_count: usize,
    start_weekday_offset: usize,
) -> Option<(usize, f32, f32, f32)> {
    if cell_count == 0
        || width <= HEATMAP_PAD_LEFT + HEATMAP_PAD_RIGHT + 20.0
        || height <= HEATMAP_PAD_TOP + 20.0
    {
        return None;
    }
    let cols = (cell_count + start_weekday_offset).div_ceil(7).max(1);
    let avail_w = width - HEATMAP_PAD_LEFT - HEATMAP_PAD_RIGHT;
    let avail_h = height - HEATMAP_PAD_TOP - HEATMAP_PAD_BOTTOM;
    let cell_w = (avail_w - (cols - 1) as f32 * HEATMAP_GAP) / cols as f32;
    let cell_h = (avail_h - 6.0 * HEATMAP_GAP) / 7.0;
    let cell = cell_w.min(cell_h).clamp(4.0, 16.0);
    let total_w = cols as f32 * cell + (cols - 1) as f32 * HEATMAP_GAP;
    let start_x = HEATMAP_PAD_LEFT + ((avail_w - total_w) * 0.5).max(0.0);
    Some((cols, cell, start_x, HEATMAP_PAD_TOP))
}

/// Returns the `(col, row)` grid coordinates (`row` in `0..7`, Monday = `0` .. Sunday = `6`)
/// for cell `idx` when `cells[0]` begins at `start_weekday_offset` days after Monday.
pub fn heatmap_cell_slot(idx: usize, start_weekday_offset: usize) -> (usize, usize) {
    let slot = idx + start_weekday_offset;
    (slot / 7, slot % 7)
}

/// Computes the Monday-based weekday offset (`0..=6`) of the first heatmap cell.
pub fn heatmap_start_weekday_offset(cells: &[HeatmapCell]) -> usize {
    cells
        .first()
        .map(|c| c.date.weekday().num_days_from_monday() as usize)
        .unwrap_or(0)
}

/// Hit-tests `(local_x, local_y)` inside the 371-cell heatmap canvas to a cell index,
/// accounting for the Monday-based leading weekday offset and rejecting leading/trailing padding slots.
pub fn heatmap_cell_at_pos(
    local_x: f32,
    local_y: f32,
    width: f32,
    height: f32,
    cell_count: usize,
    start_weekday_offset: usize,
) -> Option<usize> {
    let (cols, cell, start_x, start_y) =
        heatmap_grid_metrics(width, height, cell_count, start_weekday_offset)?;
    let pitch = cell + HEATMAP_GAP;
    let total_w = cols as f32 * cell + (cols - 1) as f32 * HEATMAP_GAP;
    let total_h = 7.0 * cell + 6.0 * HEATMAP_GAP;
    if local_x < start_x
        || local_y < start_y
        || local_x > start_x + total_w
        || local_y > start_y + total_h
    {
        return None;
    }
    let col = ((local_x - start_x) / pitch).floor() as usize;
    let row = ((local_y - start_y) / pitch).floor() as usize;
    if col >= cols || row >= 7 {
        return None;
    }
    let slot = col * 7 + row;
    if slot < start_weekday_offset {
        return None;
    }
    let idx = slot - start_weekday_offset;
    (idx < cell_count).then_some(idx)
}

fn heatmap_level_for_metric(cell: &HeatmapCell, metric: ChartMetric, max_v: f64) -> usize {
    let v = match metric {
        ChartMetric::Tokens => cell.tokens as f64,
        ChartMetric::Requests => cell.requests as f64,
        ChartMetric::Cost => cell.cost_usd,
    };
    if v <= 0.0 || max_v <= 0.0 {
        return 0;
    }
    let ratio = (v / max_v).clamp(0.0, 1.0);
    if ratio < 0.25 {
        1
    } else if ratio < 0.50 {
        2
    } else if ratio < 0.75 {
        3
    } else {
        4
    }
}

/// Paints the 371-cell daily activity heatmap with month labels, weekday labels,
/// crisp double-ring hover/selection highlights, and four-way clamped tooltip.
pub fn paint_heatmap_371(
    p: &mut Painter<'_>,
    cells: &[HeatmapCell],
    metric: ChartMetric,
    unit: UnitMode,
    palette: &TokenPalette,
    hovered_idx: Option<usize>,
    active_date_label: Option<&str>,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 || cells.is_empty() {
        return;
    }

    let start_offset = heatmap_start_weekday_offset(cells);
    let Some((_cols, cell_sz, start_x, start_y)) =
        heatmap_grid_metrics(w, h, cells.len(), start_offset)
    else {
        return;
    };
    let pitch = cell_sz + HEATMAP_GAP;
    let label_font = Font::ui(10.0);

    // Weekday row markers (Mon / Wed / Fri) anchored right beside the grid start
    let weekday_x = (start_x - 18.0).max(4.0);
    for (row, label) in [(0usize, "一"), (2, "三"), (4, "五")] {
        let y = start_y + row as f32 * pitch + (cell_sz - 10.0) * 0.5;
        p.text(label_font, (weekday_x, y), label, palette.text_muted);
    }

    let max_v = cells
        .iter()
        .map(|c| match metric {
            ChartMetric::Tokens => c.tokens as f64,
            ChartMetric::Requests => c.requests as f64,
            ChartMetric::Cost => c.cost_usd,
        })
        .fold(0.0_f64, f64::max);

    let mut last_month = 0u32;
    let mut last_month_x = -100.0_f32;
    let radius = (cell_sz * 0.24).clamp(1.5, 3.0);

    let mut highlight_cells: Vec<(f32, f32, Color, Color)> = Vec::new();

    for (idx, cell) in cells.iter().enumerate() {
        let (col, row) = heatmap_cell_slot(idx, start_offset);
        let x = start_x + col as f32 * pitch;
        let y = start_y + row as f32 * pitch;

        let m = cell.date.month();
        if (idx == 0 || cell.date.day() == 1) && m != last_month && x - last_month_x >= 28.0 {
            last_month = m;
            last_month_x = x;
            p.text(label_font, (x, 3.0), format!("{m}月"), palette.text_muted);
        }

        let level = heatmap_level_for_metric(cell, metric, max_v);
        let fill = palette.heatmap[level.min(4)];
        p.rounded(Rect::new(x, y, cell_sz, cell_sz), radius, fill);

        let date_str = cell.date.format("%Y-%m-%d").to_string();
        let is_selected = active_date_label.is_some_and(|lbl| lbl == date_str);
        if is_selected || hovered_idx == Some(idx) {
            let ring_color = if is_selected {
                palette.prism_cyan
            } else {
                palette.text_primary
            };
            highlight_cells.push((x, y, fill, ring_color));
        }
    }

    // Paint double-ring highlight frames last so neighboring cells never clip them
    for (x, y, fill, ring_color) in highlight_cells {
        p.rounded(
            Rect::new(x - 2.4, y - 2.4, cell_sz + 4.8, cell_sz + 4.8),
            radius + 2.0,
            ring_color.alpha(0.30),
        );
        p.rounded(
            Rect::new(x - 1.3, y - 1.3, cell_sz + 2.6, cell_sz + 2.6),
            radius + 1.0,
            ring_color,
        );
        p.rounded(
            Rect::new(x - 0.4, y - 0.4, cell_sz + 0.8, cell_sz + 0.8),
            radius + 0.4,
            palette.surface,
        );
        p.rounded(Rect::new(x, y, cell_sz, cell_sz), radius, fill);
    }

    if let Some(idx) = hovered_idx.filter(|&i| i < cells.len()) {
        let c = &cells[idx];
        let (col, row) = heatmap_cell_slot(idx, start_offset);
        let cx = start_x + col as f32 * pitch + cell_sz * 0.5;
        let cy = start_y + row as f32 * pitch + cell_sz * 0.5;
        let title = format!("{}  (点击筛选当日)", c.date.format("%Y-%m-%d"));
        let detail = format!(
            "{} 请求  ·  {} Token  ·  {}",
            c.requests,
            format_compact_count(c.tokens, unit),
            format_usd(Some(c.cost_usd))
        );
        paint_canvas_tooltip_lines(p, (cx, cy), (w, h), &title, &[detail.as_str()], palette);
    }
}

// =============================================================================
// Interactive 32-Slice Model Health Timeline
// =============================================================================

const HEALTH_SLICE_GAP: f32 = 2.5;

/// Maps a pointer `local_x` inside a 32-slice Model Health strip to the hovered slice index.
pub fn health_slice_at_x(local_x: f32, width: f32, count: usize) -> Option<usize> {
    if count == 0 || !local_x.is_finite() || !width.is_finite() || width <= 1.0 {
        return None;
    }
    if local_x < 0.0 || local_x > width {
        return None;
    }
    let total_gap = HEALTH_SLICE_GAP * count.saturating_sub(1) as f32;
    let cell_w = ((width - total_gap) / count as f32).max(2.0);
    let pitch = cell_w + HEALTH_SLICE_GAP;
    let idx = (local_x / pitch).floor() as usize;
    Some(idx.min(count - 1))
}

/// Paints a 32-slice horizontal health timeline strip for one model.
pub fn paint_model_health_strip(
    p: &mut Painter<'_>,
    slices: &[HealthSliceStatus; 32],
    palette: &TokenPalette,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let n = slices.len();
    let total_gap = HEALTH_SLICE_GAP * (n - 1) as f32;
    let cell_w = ((w - total_gap) / n as f32).max(2.0);
    let pad_y = 2.5_f32;
    let cell_h = (h - pad_y * 2.0).max(4.0);

    for (i, &status) in slices.iter().enumerate() {
        let x = i as f32 * (cell_w + HEALTH_SLICE_GAP);
        let color = health_status_color(status, palette);
        p.rounded(Rect::new(x, pad_y, cell_w, cell_h), 2.5, color);
    }
}

/// Paints an interactive 32-slice Model Health strip with active-slice framing and hover ring.
pub fn paint_model_health_strip_interactive(
    p: &mut Painter<'_>,
    details: &[ModelHealthSlice; 32],
    palette: &TokenPalette,
    hovered_slice: Option<usize>,
    active_time_slice: Option<(i64, i64)>,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let n = details.len();
    let total_gap = HEALTH_SLICE_GAP * (n - 1) as f32;
    let cell_w = ((w - total_gap) / n as f32).max(2.0);
    let pad_y = 3.0_f32;
    let cell_h = (h - pad_y * 2.0).max(4.0);

    for (i, slice) in details.iter().enumerate() {
        let x = i as f32 * (cell_w + HEALTH_SLICE_GAP);
        let color = health_status_color(slice.status, palette);
        let is_hovered = hovered_slice == Some(i);
        let is_active =
            active_time_slice.is_some_and(|(s, e)| s == slice.start_ms && e == slice.end_ms);

        if is_hovered || is_active {
            let pop_y = (pad_y - 1.5).max(1.0);
            let pop_h = (h - pop_y * 2.0).max(cell_h);
            let ring = if is_active {
                palette.prism_cyan
            } else {
                palette.text_primary
            };
            p.rounded(
                Rect::new(x - 1.5, pop_y - 1.5, cell_w + 3.0, pop_h + 3.0),
                4.0,
                ring.alpha(0.32),
            );
            p.rounded(
                Rect::new(x - 0.8, pop_y - 0.8, cell_w + 1.6, pop_h + 1.6),
                3.2,
                ring,
            );
            p.rounded(Rect::new(x, pop_y, cell_w, pop_h), 2.5, color);
        } else {
            p.rounded(Rect::new(x, pad_y, cell_w, cell_h), 2.5, color);
        }
    }
}

fn health_status_color(status: HealthSliceStatus, palette: &TokenPalette) -> Color {
    match status {
        HealthSliceStatus::Idle => palette.health_idle,
        HealthSliceStatus::Healthy => palette.health_ok,
        HealthSliceStatus::Degraded => palette.health_degraded,
        HealthSliceStatus::Error => palette.health_err,
    }
}

// =============================================================================
// Interactive 28-Bucket Project Micro-Heatmap
// =============================================================================

const MICRO_HEATMAP_GAP: f32 = 1.5;

/// Maps a pointer `local_x` inside a 28-bucket project micro-heatmap strip to its bucket index.
pub fn micro_heatmap_bucket_at_x(local_x: f32, width: f32, count: usize) -> Option<usize> {
    if count == 0 || !local_x.is_finite() || !width.is_finite() || width <= 1.0 {
        return None;
    }
    if local_x < 0.0 || local_x > width {
        return None;
    }
    let total_gap = MICRO_HEATMAP_GAP * count.saturating_sub(1) as f32;
    let cell_w = ((width - total_gap) / count as f32).max(1.5);
    let pitch = cell_w + MICRO_HEATMAP_GAP;
    let idx = (local_x / pitch).floor() as usize;
    Some(idx.min(count - 1))
}

/// Paints a 28-bucket project activity micro-heatmap strip.
pub fn paint_project_micro_heatmap(
    p: &mut Painter<'_>,
    buckets: &[u64; 28],
    palette: &TokenPalette,
) {
    paint_project_micro_heatmap_interactive(p, buckets, palette, None);
}

/// Paints a 28-bucket project activity micro-heatmap strip with optional hovered bucket highlight.
pub fn paint_project_micro_heatmap_interactive(
    p: &mut Painter<'_>,
    buckets: &[u64; 28],
    palette: &TokenPalette,
    hovered_bucket: Option<usize>,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let max_v = buckets.iter().copied().max().unwrap_or(0);
    let n = buckets.len();
    let cell_w = ((w - MICRO_HEATMAP_GAP * (n - 1) as f32) / n as f32).max(1.5);
    let pad_y = 2.0_f32;
    let cell_h = (h - pad_y * 2.0).max(4.0);

    for (i, &v) in buckets.iter().enumerate() {
        let level = if v == 0 || max_v == 0 {
            0
        } else {
            let ratio = v as f64 / max_v as f64;
            if ratio < 0.25 {
                1
            } else if ratio < 0.50 {
                2
            } else if ratio < 0.75 {
                3
            } else {
                4
            }
        };
        let x = i as f32 * (cell_w + MICRO_HEATMAP_GAP);
        let fill = palette.heatmap[level];
        if hovered_bucket == Some(i) {
            p.rounded(
                Rect::new(x - 1.0, 0.5, cell_w + 2.0, (h - 1.0).max(cell_h)),
                2.5,
                palette.prism_cyan.alpha(0.35),
            );
            p.rounded(
                Rect::new(x - 0.5, 1.0, cell_w + 1.0, (h - 2.0).max(cell_h)),
                2.0,
                palette.text_primary,
            );
            p.rounded(Rect::new(x, pad_y, cell_w, cell_h), 1.5, fill);
        } else {
            p.rounded(Rect::new(x, pad_y, cell_w, cell_h), 1.5, fill);
        }
    }
}

/// Paints a sleek proportional horizontal progress/share bar.
pub fn paint_share_bar(p: &mut Painter<'_>, fraction: f64, color: Color, track: Color) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let r = (h * 0.5).min(4.0);
    p.rounded(Rect::new(0.0, 0.0, w, h), r, track);
    let clamped = fraction.clamp(0.0, 1.0) as f32;
    if clamped > 0.0 {
        let fw = (w * clamped).max(h.min(w));
        p.rounded(Rect::new(0.0, 0.0, fw, h), r, color);
    }
}

/// Paints an accented tree guide connector for expanded `↳ responseModel` child rows.
pub fn paint_tree_guide(p: &mut Painter<'_>, is_last: bool, color: Color) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let trunk_x = (w * 0.42).clamp(6.0, w - 6.0);
    let mid_y = h * 0.5;
    let end_x = (w - 3.0).max(trunk_x + 2.0);
    let stroke = StrokeStyle::new(1.6).cap(LineCap::Round);

    if is_last {
        let corner_r = 4.0_f32.min(mid_y).min((end_x - trunk_x) * 0.5);
        let mut elbow = Path::new();
        elbow.move_to(trunk_x, 0.0);
        elbow.line_to(trunk_x, (mid_y - corner_r).max(0.0));
        elbow.quad_to(trunk_x, mid_y, trunk_x + corner_r, mid_y);
        elbow.line_to(end_x, mid_y);
        p.stroke_path(&elbow, stroke, color);
    } else {
        p.line((trunk_x, 0.0), (trunk_x, h), 1.6, color);
        p.line((trunk_x, mid_y), (end_x, mid_y), 1.6, color);
    }
    p.rounded(Rect::new(end_x - 2.0, mid_y - 2.0, 4.0, 4.0), 2.0, color);
}

// =============================================================================
// Four-Way Bounds-Clamped Floating Canvas Tooltip
// =============================================================================

/// Computes a four-way bounds-clamped rectangle for an in-canvas floating tooltip,
/// automatically flipping horizontally (right <-> left) and vertically (below <-> above)
/// around `anchor` so the tooltip never clips at any of the four canvas edges.
pub fn clamped_tooltip_rect(
    anchor: (f32, f32),
    box_size: (f32, f32),
    canvas_size: (f32, f32),
    margin: f32,
    offset: (f32, f32),
) -> Rect {
    let (ax, ay) = anchor;
    let (bw, bh) = box_size;
    let (cw, ch) = canvas_size;
    let (ox, oy) = offset;

    let mut bx = ax + ox;
    if bx + bw > cw - margin {
        bx = ax - bw - ox;
    }
    bx = bx.clamp(margin, (cw - bw - margin).max(margin));

    let mut by = ay + oy;
    if by + bh > ch - margin {
        by = ay - bh - oy;
    }
    by = by.clamp(margin, (ch - bh - margin).max(margin));

    Rect::new(bx, by, bw, bh)
}

/// Draws a crisp, four-way bounds-clamped multi-line tooltip card inside a chart canvas.
fn paint_canvas_tooltip_lines(
    p: &mut Painter<'_>,
    anchor: (f32, f32),
    canvas_size: (f32, f32),
    title: &str,
    details: &[&str],
    palette: &TokenPalette,
) {
    let title_font = Font::ui(11.0).bold();
    let mut detail_font = Font::mono(10.0);
    detail_font.tabular_nums = true;

    let mut max_text_w = p.measure(title_font, title);
    for line in details {
        max_text_w = max_text_w.max(p.measure(detail_font, line));
    }

    let pad_x = 9.0_f32;
    let pad_y = 6.0_f32;
    let line_h = 15.0_f32;
    let box_w = (max_text_w + pad_x * 2.0).min((canvas_size.0 - 8.0).max(40.0));
    let box_h = pad_y * 2.0 + 16.0 + details.len() as f32 * line_h;

    let rect = clamped_tooltip_rect(anchor, (box_w, box_h), canvas_size, 4.0, (10.0, 6.0));
    p.rounded(
        Rect::new(rect.x - 1.0, rect.y - 1.0, rect.w + 2.0, rect.h + 2.0),
        7.0,
        palette.tooltip_border,
    );
    p.rounded(rect, 6.0, palette.tooltip_bg);
    p.text(
        title_font,
        (rect.x + pad_x, rect.y + pad_y - 1.0),
        title,
        palette.tooltip_text,
    );
    for (idx, line) in details.iter().enumerate() {
        let ly = rect.y + pad_y + 16.0 + idx as f32 * line_h;
        p.text(
            detail_font,
            (rect.x + pad_x, ly),
            line,
            palette.tooltip_muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    #[test]
    fn trend_and_heatmap_hit_testing_maps_edges_and_rejects_out_of_bounds() {
        assert_eq!(trend_bucket_at_x(10.0, 600.0, 12), None); // left of Y axis
        assert_eq!(trend_bucket_at_x(595.0, 600.0, 12), None); // right of plot
        assert_eq!(trend_bucket_at_x(60.0, 600.0, 12), Some(0));
        assert_eq!(trend_bucket_at_x(580.0, 600.0, 12), Some(11));
        assert_eq!(trend_bucket_at_x(300.0, 600.0, 0), None);

        assert_eq!(heatmap_cell_at_pos(5.0, 5.0, 800.0, 120.0, 371, 0), None);
        let hit = heatmap_cell_at_pos(120.0, 40.0, 800.0, 120.0, 371, 0);
        assert!(hit.is_some());
        assert!(hit.unwrap() < 371);
        assert_eq!(heatmap_cell_at_pos(120.0, 40.0, 0.0, 0.0, 371, 0), None);
    }

    #[test]
    fn token_segment_health_slice_and_micro_heatmap_hit_tests_respect_bounds() {
        let comp = TokenComposition {
            cache_read: 500,
            uncached_input: 250,
            thinking: 150,
            visible_output: 100,
            total_tokens: 1000,
        };
        assert_eq!(token_segment_at_x(-1.0, 400.0, &comp), None);
        assert_eq!(token_segment_at_x(401.0, 400.0, &comp), None);
        assert_eq!(token_segment_at_x(50.0, 400.0, &comp), Some(0)); // cache_read (0..50%)
        assert_eq!(token_segment_at_x(250.0, 400.0, &comp), Some(1)); // uncached_input (50..75%)
        assert_eq!(token_segment_at_x(330.0, 400.0, &comp), Some(2)); // thinking (75..90%)
        assert_eq!(token_segment_at_x(385.0, 400.0, &comp), Some(3)); // visible_output (90..100%)

        let empty_comp = TokenComposition::default();
        assert_eq!(token_segment_at_x(100.0, 400.0, &empty_comp), None);

        // 32-slice Model Health Timeline hit test
        assert_eq!(health_slice_at_x(-0.5, 640.0, 32), None);
        assert_eq!(health_slice_at_x(640.5, 640.0, 32), None);
        assert_eq!(health_slice_at_x(0.0, 640.0, 32), Some(0));
        assert_eq!(health_slice_at_x(639.0, 640.0, 32), Some(31));
        assert_eq!(health_slice_at_x(100.0, 640.0, 0), None);

        // 28-bucket Project Micro-Heatmap hit test
        assert_eq!(micro_heatmap_bucket_at_x(-1.0, 112.0, 28), None);
        assert_eq!(micro_heatmap_bucket_at_x(113.0, 112.0, 28), None);
        assert_eq!(micro_heatmap_bucket_at_x(0.0, 112.0, 28), Some(0));
        assert_eq!(micro_heatmap_bucket_at_x(111.5, 112.0, 28), Some(27));
        assert_eq!(micro_heatmap_bucket_at_x(50.0, 112.0, 0), None);
    }

    #[test]
    fn moving_average_adapts_window_without_zero_padding_edges() {
        assert!(compute_moving_average(&[]).is_empty());
        assert_eq!(compute_moving_average(&[42.0]), vec![42.0]);

        // <= 12 points uses 3-point centered window (radius 1)
        let small = compute_moving_average(&[0.0, 6.0, 12.0, 6.0]);
        assert_eq!(small.len(), 4);
        assert!((small[0] - 3.0).abs() < 1e-9);
        assert!((small[1] - 6.0).abs() < 1e-9);
        assert!((small[2] - 8.0).abs() < 1e-9);
        assert!((small[3] - 9.0).abs() < 1e-9);

        // > 12 points uses 5-point centered window (radius 2)
        let ramp: Vec<f64> = (1..=15).map(|x| x as f64).collect();
        let ma = compute_moving_average(&ramp);
        assert_eq!(ma.len(), 15);
        // i=0 averages [1, 2, 3] = 2.0 (no zero padding!)
        assert!((ma[0] - 2.0).abs() < 1e-9);
        // i=7 averages [6, 7, 8, 9, 10] = 8.0
        assert!((ma[7] - 8.0).abs() < 1e-9);
        // i=14 averages [13, 14, 15] = 14.0
        assert!((ma[14] - 14.0).abs() < 1e-9);
    }

    #[test]
    fn heatmap_vitals_computes_active_days_streaks_and_peak_day() {
        let base = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let mut cells: Vec<HeatmapCell> = (0..10)
            .map(|d| HeatmapCell {
                date: base + Duration::days(d),
                start_ms: 0,
                end_ms: 0,
                requests: 0,
                tokens: 0,
                cost_usd: 0.0,
                level: 0,
            })
            .collect();

        // Streak 1: days 1, 2, 3, 4 (length 4); day 3 is peak
        for cell in &mut cells[1..=4] {
            cell.requests = 2;
            cell.tokens = 5_000;
            cell.cost_usd = 0.25;
        }
        cells[3].tokens = 48_000;
        cells[3].requests = 9;
        cells[3].cost_usd = 2.40;

        // Current ongoing streak: days 7, 8 (length 2), with today (day 9) at 0 requests yet
        for cell in &mut cells[7..=8] {
            cell.requests = 3;
            cell.tokens = 12_000;
            cell.cost_usd = 0.60;
        }

        let vitals = compute_heatmap_vitals(&cells, ChartMetric::Tokens, UnitMode::Km);
        assert_eq!(vitals.active_days, 6);
        assert_eq!(vitals.max_streak, 4);
        assert_eq!(vitals.current_streak, 2);
        assert_eq!(vitals.peak_day_date, Some(base + Duration::days(3)));
        assert_eq!(vitals.peak_day_label, "06-04 · 48.0K");

        // Adding activity on today (day 9) extends current streak to 3
        cells[9].requests = 1;
        cells[9].tokens = 2_000;
        let vitals2 = compute_heatmap_vitals(&cells, ChartMetric::Requests, UnitMode::Km);
        assert_eq!(vitals2.active_days, 7);
        assert_eq!(vitals2.current_streak, 3);
        assert_eq!(vitals2.max_streak, 4);
        assert_eq!(vitals2.peak_day_label, "06-04 · 9");

        // Gap of 2 days at end resets current streak to 0
        cells[8].requests = 0;
        cells[9].requests = 0;
        let vitals3 = compute_heatmap_vitals(&cells, ChartMetric::Cost, UnitMode::Km);
        assert_eq!(vitals3.current_streak, 0);
        assert_eq!(vitals3.peak_day_label, "06-04 · $2.40");
    }

    #[test]
    fn clamped_tooltip_rect_stays_inside_all_four_canvas_edges() {
        let canvas = (400.0, 140.0);
        let box_sz = (180.0, 48.0);
        let margin = 4.0;
        for anchor in [
            (0.0, 0.0),
            (399.0, 0.0),
            (0.0, 139.0),
            (399.0, 139.0),
            (200.0, 70.0),
        ] {
            let r = clamped_tooltip_rect(anchor, box_sz, canvas, margin, (10.0, 6.0));
            assert!(
                r.x >= margin - 0.01
                    && r.y >= margin - 0.01
                    && r.x + r.w <= canvas.0 - margin + 0.01
                    && r.y + r.h <= canvas.1 - margin + 0.01,
                "tooltip clipped for anchor {anchor:?}: {r:?}"
            );
        }
    }

    #[test]
    fn heatmap_aligns_weekdays_when_today_is_tuesday_and_rejects_padding_slots() {
        // Tuesday 2026-12-29 -> 371 days starts Wednesday 2025-12-24 (offset = 2)
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let start = today - Duration::days(370);
        let cells: Vec<HeatmapCell> = (0..371)
            .map(|i| HeatmapCell {
                date: start + Duration::days(i as i64),
                start_ms: 0,
                end_ms: 0,
                requests: 0,
                tokens: 0,
                cost_usd: 0.0,
                level: 0,
            })
            .collect();

        let offset = heatmap_start_weekday_offset(&cells);
        assert_eq!(offset, 2); // Wednesday

        let sat_date = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let sat_idx = cells.iter().position(|c| c.date == sat_date).unwrap();
        assert_eq!(sat_idx, 360);

        let (sat_col, sat_row) = heatmap_cell_slot(sat_idx, offset);
        assert_eq!(
            sat_row, 5,
            "Saturday 2026-12-19 must sit on Saturday row (5)"
        );

        let (w, h) = (960.0_f32, 122.0_f32);
        let (cols, cell_sz, start_x, start_y) =
            heatmap_grid_metrics(w, h, cells.len(), offset).unwrap();
        let pitch = cell_sz + HEATMAP_GAP;

        let sat_cx = start_x + sat_col as f32 * pitch + cell_sz * 0.5;
        let sat_cy = start_y + sat_row as f32 * pitch + cell_sz * 0.5;
        assert_eq!(
            heatmap_cell_at_pos(sat_cx, sat_cy, w, h, cells.len(), offset),
            Some(sat_idx)
        );

        // Leading padding slots (col 0, row 0 = Mon and row 1 = Tue) must return None
        assert_eq!(
            heatmap_cell_at_pos(
                start_x + cell_sz * 0.5,
                start_y + cell_sz * 0.5,
                w,
                h,
                cells.len(),
                offset
            ),
            None
        );
        assert_eq!(
            heatmap_cell_at_pos(
                start_x + cell_sz * 0.5,
                start_y + pitch + cell_sz * 0.5,
                w,
                h,
                cells.len(),
                offset
            ),
            None
        );

        // Trailing padding slot after Tuesday 2026-12-29 (last col, row 2 = Wed) must return None
        let last_col = cols - 1;
        assert_eq!(
            heatmap_cell_at_pos(
                start_x + last_col as f32 * pitch + cell_sz * 0.5,
                start_y + 2.0 * pitch + cell_sz * 0.5,
                w,
                h,
                cells.len(),
                offset
            ),
            None
        );
    }
}
