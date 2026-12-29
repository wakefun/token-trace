use chrono::Datelike;
use cpui::{
    Color, ColorStop, FillRule, Font, GradientShape, LineCap, Painter, Path, Rect, StrokeStyle,
};
use token_trace_core::{
    HealthSliceStatus, HeatmapCell, TokenComposition, TrendBucket, UnitMode, format_compact_count,
    format_usd,
};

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
        // Subtle flat baseline when all buckets are zero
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
    // Crisp terminal point dot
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

/// Paints the 4-segment proportional Token Composition bar summing to 100% of `total_tokens`.
pub fn paint_token_composition_bar(
    p: &mut Painter<'_>,
    comp: &TokenComposition,
    palette: &TokenPalette,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let radius = (h / 2.0).min(6.0);
    p.rounded(Rect::new(0.0, 0.0, w, h), radius, palette.health_idle);

    if comp.total_tokens == 0 {
        return;
    }

    let ratios = comp.ratios();
    let colors = [
        palette.cache_read,
        palette.uncached_input,
        palette.thinking,
        palette.visible_output,
    ];

    let active_segments: Vec<(usize, f32, Color)> = ratios
        .iter()
        .enumerate()
        .filter(|(_, r)| **r > 0.0)
        .map(|(i, r)| (i, *r as f32, colors[i]))
        .collect();

    if active_segments.is_empty() {
        return;
    }

    let gap = if active_segments.len() > 1 { 2.0 } else { 0.0 };
    let total_gap = gap * (active_segments.len() - 1) as f32;
    let avail_w = (w - total_gap).max(1.0);
    let mut x = 0.0_f32;

    for (idx, (_, ratio, color)) in active_segments.iter().enumerate() {
        let is_first = idx == 0;
        let is_last = idx + 1 == active_segments.len();
        let seg_w = if is_last {
            (w - x).max(0.0)
        } else {
            (avail_w * ratio).max(2.0).min((w - x).max(0.0))
        };
        if seg_w > 0.25 {
            let corners = [
                if is_first { radius } else { 2.0 },
                if is_last { radius } else { 2.0 },
                if is_last { radius } else { 2.0 },
                if is_first { radius } else { 2.0 },
            ];
            p.rounded(Rect::new(x, 0.0, seg_w, h), corners, *color);
        }
        x += seg_w + gap;
    }
}

/// Geometry constants for the Trend Chart canvas (shared between painting and hit-testing).
const TREND_PAD_LEFT: f32 = 58.0;
const TREND_PAD_RIGHT: f32 = 14.0;
const TREND_PAD_TOP: f32 = 14.0;
const TREND_PAD_BOTTOM: f32 = 24.0;

/// Maps a pointer `local_x` inside the Trend Chart canvas to the hovered bucket index.
pub fn trend_bucket_at_x(local_x: f32, width: f32, bucket_count: usize) -> Option<usize> {
    if bucket_count == 0 || width <= TREND_PAD_LEFT + TREND_PAD_RIGHT + 4.0 {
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
/// active slice highlight, hover crosshair, and in-canvas tooltip card.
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

    let max_val = buckets
        .iter()
        .map(|b| bucket_metric_value(b, metric))
        .fold(0.0_f64, f64::max);
    let y_max = if max_val > 0.0 { max_val * 1.12 } else { 1.0 };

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

    let series_color = match metric {
        ChartMetric::Tokens => palette.accent,
        ChartMetric::Requests => palette.cache_read,
        ChartMetric::Cost => palette.visible_output,
    };

    // Draw bars
    for (i, b) in buckets.iter().enumerate() {
        let val = bucket_metric_value(b, metric);
        let is_hovered = hovered_idx == Some(i);
        let is_selected = active_slice_label.is_some_and(|lbl| lbl == b.label);

        let cx = plot_x + i as f32 * slot_w + slot_w * 0.5;
        let bx = cx - bar_w * 0.5;

        if is_hovered {
            // Subtle hover column backdrop
            p.rounded(
                Rect::new(
                    plot_x + i as f32 * slot_w + 1.0,
                    plot_y,
                    (slot_w - 2.0).max(2.0),
                    plot_h,
                ),
                4.0,
                series_color.alpha(0.08),
            );
        }

        if val > 0.0 {
            let ratio = (val / y_max).clamp(0.0, 1.0) as f32;
            let bh = (plot_h * ratio).max(3.0);
            let by = plot_y + plot_h - bh;
            let bar_rect = Rect::new(bx, by, bar_w, bh);
            let top_color = if is_hovered || is_selected {
                series_color
            } else {
                series_color.alpha(0.86)
            };
            let bot_color = if is_hovered || is_selected {
                series_color.alpha(0.55)
            } else {
                series_color.alpha(0.28)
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
            // Zero bar baseline tick
            p.rounded(
                Rect::new(bx, plot_y + plot_h - 2.0, bar_w, 2.0),
                1.0,
                palette.grid_line,
            );
        }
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

    // Hover crosshair & in-canvas tooltip card
    if let Some(idx) = hovered_idx.filter(|&i| i < count) {
        let b = &buckets[idx];
        let cx = plot_x + idx as f32 * slot_w + slot_w * 0.5;
        p.line(
            (cx, plot_y),
            (cx, plot_y + plot_h),
            1.0,
            series_color.alpha(0.65),
        );

        let title = format!("{}  (点击下钻筛选)", b.label);
        let detail = format!(
            "Token {}  ·  {} 请求  ·  {}",
            format_compact_count(b.tokens, unit),
            b.requests,
            format_usd(Some(b.cost_usd))
        );
        paint_canvas_tooltip(p, (cx, plot_y + 4.0), (w, h), &title, &detail, palette);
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

/// Paints the 371-cell daily activity heatmap with month labels, weekday labels, hover ring, and tooltip.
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

    for (idx, cell) in cells.iter().enumerate() {
        let (col, row) = heatmap_cell_slot(idx, start_offset);
        let x = start_x + col as f32 * pitch;
        let y = start_y + row as f32 * pitch;

        // Place month label at the column where a new month begins (day 1) or on the first cell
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
                palette.accent
            } else {
                palette.text_primary
            };
            p.rounded(
                Rect::new(x - 1.5, y - 1.5, cell_sz + 3.0, cell_sz + 3.0),
                radius + 1.0,
                ring_color.alpha(0.35),
            );
            p.rounded(Rect::new(x, y, cell_sz, cell_sz), radius, fill);
        }
    }

    if let Some(idx) = hovered_idx.filter(|&i| i < cells.len()) {
        let c = &cells[idx];
        let (col, _) = heatmap_cell_slot(idx, start_offset);
        let cx = start_x + col as f32 * pitch + cell_sz * 0.5;
        let title = format!("{}  (点击筛选当日)", c.date.format("%Y-%m-%d"));
        let detail = format!(
            "{} 请求  ·  {} Token  ·  {}",
            c.requests,
            format_compact_count(c.tokens, unit),
            format_usd(Some(c.cost_usd))
        );
        paint_canvas_tooltip(p, (cx, 2.0), (w, h), &title, &detail, palette);
    }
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
    let gap = 2.5_f32;
    let total_gap = gap * (n - 1) as f32;
    let cell_w = ((w - total_gap) / n as f32).max(2.0);
    let pad_y = 2.0_f32;
    let cell_h = (h - pad_y * 2.0).max(4.0);

    for (i, &status) in slices.iter().enumerate() {
        let x = i as f32 * (cell_w + gap);
        let color = match status {
            HealthSliceStatus::Idle => palette.health_idle,
            HealthSliceStatus::Healthy => palette.health_ok,
            HealthSliceStatus::Degraded => palette.health_degraded,
            HealthSliceStatus::Error => palette.health_err,
        };
        p.rounded(Rect::new(x, pad_y, cell_w, cell_h), 2.5, color);
    }
}

/// Paints a 28-bucket project activity micro-heatmap strip.
pub fn paint_project_micro_heatmap(
    p: &mut Painter<'_>,
    buckets: &[u64; 28],
    palette: &TokenPalette,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let max_v = buckets.iter().copied().max().unwrap_or(0);
    let n = buckets.len();
    let gap = 1.5_f32;
    let cell_w = ((w - gap * (n - 1) as f32) / n as f32).max(1.5);
    let cell_h = (h - 2.0).max(4.0);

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
        let x = i as f32 * (cell_w + gap);
        p.rounded(
            Rect::new(x, 1.0, cell_w, cell_h),
            1.5,
            palette.heatmap[level],
        );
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

/// Draws a crisp, bounds-clamped tooltip card inside a chart canvas.
fn paint_canvas_tooltip(
    p: &mut Painter<'_>,
    anchor: (f32, f32),
    canvas_size: (f32, f32),
    title: &str,
    detail: &str,
    palette: &TokenPalette,
) {
    let (anchor_x, anchor_y) = anchor;
    let (canvas_w, canvas_h) = canvas_size;
    let title_font = Font::ui(11.0).bold();
    let mut detail_font = Font::mono(10.5);
    detail_font.tabular_nums = true;

    let tw1 = p.measure(title_font, title);
    let tw2 = p.measure(detail_font, detail);
    let box_w = tw1.max(tw2) + 18.0;
    let box_h = 38.0;

    let mut bx = anchor_x + 10.0;
    if bx + box_w > canvas_w - 6.0 {
        bx = (anchor_x - box_w - 10.0).max(6.0);
    }
    let by = anchor_y.clamp(2.0, (canvas_h - box_h - 4.0).max(2.0));

    let rect = Rect::new(bx, by, box_w, box_h);
    p.rounded(
        Rect::new(rect.x - 1.0, rect.y - 1.0, rect.w + 2.0, rect.h + 2.0),
        7.0,
        palette.tooltip_border,
    );
    p.rounded(rect, 6.0, palette.tooltip_bg);
    p.text(
        title_font,
        (bx + 9.0, by + 5.0),
        title,
        palette.tooltip_text,
    );
    p.text(
        detail_font,
        (bx + 9.0, by + 21.0),
        detail,
        palette.tooltip_muted,
    );
}

#[cfg(test)]
mod tests {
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
    fn heatmap_aligns_weekdays_when_today_is_tuesday_and_rejects_padding_slots() {
        use chrono::{Duration, NaiveDate};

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

        // Saturday 2026-12-19 is 10 days before Tuesday 2026-12-29 (idx = 360)
        let sat_date = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let sat_idx = cells.iter().position(|c| c.date == sat_date).unwrap();
        assert_eq!(sat_idx, 360);

        let (sat_col, sat_row) = heatmap_cell_slot(sat_idx, offset);
        assert_eq!(
            sat_row, 5,
            "Saturday 2026-12-19 must sit on Saturday row (5)"
        );

        // Verify exact coordinate hit-testing round-trips to sat_idx, and rejects leading/trailing padding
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
