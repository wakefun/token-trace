use chrono::{Local, TimeZone};
use cpui::{
    Color, ColorStop, CursorIcon, Element, FillRule, Font, GradientShape, LineCap, Painter, Path,
    Rect, Response, Sizing, StrokeStyle, Ui, Widget,
};
use token_trace_core::{UnitMode, format_compact_count, format_usd, slice_time_bounds};

use crate::theme::TokenPalette;

/// Semantic formatting kind for values displayed when hovering a [`Sparkline`] bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SparklineValueKind {
    Requests(UnitMode),
    Tokens(UnitMode),
    ThroughputTps,
    CostUsd,
}

/// Formatted readout for a single hovered bucket in a [`Sparkline`].
#[derive(Debug, Clone, PartialEq)]
pub struct SparklinePreview {
    pub bucket_index: usize,
    pub value: f64,
    pub time_window: String,
    pub formatted_value: String,
    pub summary: String,
}

/// Maps a pointer `local_x` inside the Sparkline canvas to the nearest bucket index (`0..count`).
pub fn sparkline_bucket_at_x(local_x: f32, width: f32, count: usize) -> Option<usize> {
    if count == 0 || !local_x.is_finite() || !width.is_finite() || width <= 1.0 {
        return None;
    }
    if local_x < 0.0 || local_x > width {
        return None;
    }
    if count == 1 {
        return Some(0);
    }
    let step = width / (count - 1) as f32;
    let idx = (local_x / step).round() as usize;
    Some(idx.min(count - 1))
}

/// Resolves the hovered bucket index from a canvas [`Response`] and current window pointer.
pub fn hovered_sparkline_bucket(
    resp: &Response,
    pointer: Option<(f32, f32)>,
    count: usize,
) -> Option<usize> {
    if !resp.hovered() {
        return None;
    }
    let (px, _) = pointer?;
    let rect = resp.rect();
    sparkline_bucket_at_x(px - rect.x, rect.w, count)
}

/// Formats a sparkline bucket's scalar value according to its metric kind.
pub fn format_sparkline_value(value: f64, kind: SparklineValueKind) -> String {
    let safe = if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    };
    match kind {
        SparklineValueKind::Requests(unit) => {
            format!("{} 次", format_compact_count(safe.round() as u64, unit))
        }
        SparklineValueKind::Tokens(unit) => format_compact_count(safe.round() as u64, unit),
        SparklineValueKind::ThroughputTps => {
            if safe > 0.0 {
                format!("{safe:.1} tok/s")
            } else {
                "—".to_string()
            }
        }
        SparklineValueKind::CostUsd => format_usd(Some(safe)),
    }
}

/// Formats a local-timezone `[start_ms, end_ms)` slice window concisely for hover tooltips and
/// cross-filter chip labels.
pub fn format_local_slice_window(start_ms: i64, end_ms: i64) -> String {
    let safe_end = end_ms.max(start_ms);
    let span_ms = safe_end.saturating_sub(start_ms);
    let start_dt = Local.timestamp_millis_opt(start_ms).single();
    let end_dt = Local.timestamp_millis_opt(safe_end).single();
    match (start_dt, end_dt) {
        (Some(s), Some(e)) => {
            let s_date = s.date_naive();
            let e_date = e.date_naive();
            if span_ms >= 23 * 3_600_000 {
                if s_date == e_date {
                    s.format("%m-%d").to_string()
                } else {
                    format!("{}–{}", s.format("%m-%d"), e.format("%m-%d"))
                }
            } else if s_date == e_date {
                if span_ms >= 30 * 60_000 {
                    format!(
                        "{} {}–{}",
                        s.format("%m-%d"),
                        s.format("%H:%M"),
                        e.format("%H:%M")
                    )
                } else {
                    format!("{}–{}", s.format("%H:%M"), e.format("%H:%M"))
                }
            } else {
                format!("{}–{}", s.format("%m-%d %H:%M"), e.format("%m-%d %H:%M"))
            }
        }
        _ => "当前分片".to_string(),
    }
}

/// Computes the formatted hover preview for `values[bucket_index]`.
pub fn sparkline_bucket_preview(
    values: &[f64],
    bucket_index: usize,
    kind: SparklineValueKind,
    span_bounds: Option<(i64, i64)>,
) -> Option<SparklinePreview> {
    let &val = values.get(bucket_index)?;
    let time_window = match span_bounds {
        Some((start_ms, end_ms)) if end_ms > start_ms => {
            let (s, e) = slice_time_bounds(start_ms, end_ms, bucket_index, values.len());
            format_local_slice_window(s, e)
        }
        _ => format!("#{}/{}", bucket_index + 1, values.len()),
    };
    let formatted_value = format_sparkline_value(val, kind);
    let summary = format!("{time_window} · {formatted_value}");
    Some(SparklinePreview {
        bucket_index,
        value: val,
        time_window,
        formatted_value,
        summary,
    })
}

/// Appends monotone cubic Hermite segments (Fritsch-Carlson) through `pts` onto `path` so the
/// rendered curve interpolates every data point smoothly without overshooting `[min, max]`.
pub(crate) fn append_monotone_cubic_curve(path: &mut Path, pts: &[(f32, f32)]) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    if n == 2 {
        path.line_to(pts[1].0, pts[1].1);
        return;
    }

    let mut dx = Vec::with_capacity(n - 1);
    let mut slope = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let step = (pts[i + 1].0 - pts[i].0).max(1e-4);
        dx.push(step);
        slope.push((pts[i + 1].1 - pts[i].1) / step);
    }

    let mut m = vec![0.0_f32; n];
    m[0] = slope[0];
    m[n - 1] = slope[n - 2];
    for i in 1..(n - 1) {
        if slope[i - 1] * slope[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (slope[i - 1] + slope[i]);
        }
    }

    // Fritsch-Carlson monotonicity constraint
    for i in 0..(n - 1) {
        if slope[i].abs() < 1e-6 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / slope[i];
            let b = m[i + 1] / slope[i];
            let sq = a * a + b * b;
            if sq > 9.0 {
                let tau = 3.0 / sq.sqrt();
                m[i] = tau * a * slope[i];
                m[i + 1] = tau * b * slope[i];
            }
        }
    }

    for i in 0..(n - 1) {
        let step = dx[i];
        let cp1_x = pts[i].0 + step / 3.0;
        let cp1_y = pts[i].1 + m[i] * step / 3.0;
        let cp2_x = pts[i + 1].0 - step / 3.0;
        let cp2_y = pts[i + 1].1 - m[i + 1] * step / 3.0;
        path.cubic_to(cp1_x, cp1_y, cp2_x, cp2_y, pts[i + 1].0, pts[i + 1].1);
    }
}

/// Interactive 32-bucket area sparkline widget with smooth monotone curve, gradient area fill,
/// peak & terminal anchors, and zero-layout-shift pointer hover crosshair + in-canvas preview.
#[derive(Debug, Clone)]
pub struct Sparkline<'s> {
    values: &'s [f64],
    color: Color,
    palette: TokenPalette,
    width: Sizing,
    height: f32,
    span_bounds: Option<(i64, i64)>,
    value_kind: SparklineValueKind,
    interactive: bool,
}

impl<'s> Sparkline<'s> {
    pub fn new(values: &'s [f64], color: Color, palette: TokenPalette) -> Self {
        Self {
            values,
            color,
            palette,
            width: Sizing::FILL,
            height: 40.0,
            span_bounds: None,
            value_kind: SparklineValueKind::Requests(UnitMode::Km),
            interactive: true,
        }
    }
}

/// Chainable modifiers on `Element<'_, '_, Sparkline<'_>>`.
pub trait SparklineExt {
    fn w(self, width: impl Into<Sizing>) -> Self;
    fn h(self, height: f32) -> Self;
    fn span_bounds(self, start_ms: i64, end_ms: i64) -> Self;
    fn value_kind(self, kind: SparklineValueKind) -> Self;
    fn interactive(self, interactive: bool) -> Self;
}

impl SparklineExt for Element<'_, '_, Sparkline<'_>> {
    fn w(self, width: impl Into<Sizing>) -> Self {
        self.with(|w| w.width = width.into())
    }

    fn h(self, height: f32) -> Self {
        self.with(|w| w.height = height.max(18.0))
    }

    fn span_bounds(self, start_ms: i64, end_ms: i64) -> Self {
        self.with(|w| w.span_bounds = Some((start_ms, end_ms)))
    }

    fn value_kind(self, kind: SparklineValueKind) -> Self {
        self.with(|w| w.value_kind = kind)
    }

    fn interactive(self, interactive: bool) -> Self {
        self.with(|w| w.interactive = interactive)
    }
}

impl Widget for Sparkline<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let values = self.values;
        let color = self.color;
        let palette = self.palette;
        let span_bounds = self.span_bounds;
        let value_kind = self.value_kind;
        let interactive = self.interactive;
        let pointer = ui.pointer();

        let canvas = ui.canvas(self.width, self.height);
        let resp = if interactive {
            canvas.track_pointer().paint(|p| {
                let (w, _h) = p.size();
                let hovered_idx = if p.response().hovered() {
                    let rect = p.response().rect();
                    pointer.and_then(|(px, _)| sparkline_bucket_at_x(px - rect.x, w, values.len()))
                } else {
                    None
                };
                paint_interactive_sparkline(
                    p,
                    values,
                    color,
                    &palette,
                    hovered_idx,
                    span_bounds,
                    value_kind,
                );
            })
        } else {
            canvas.pointer_events_none().paint(|p| {
                paint_interactive_sparkline(
                    p,
                    values,
                    color,
                    &palette,
                    None,
                    span_bounds,
                    value_kind,
                );
            })
        };

        if interactive && resp.hovered() {
            ui.set_cursor(CursorIcon::Crosshair);
        }
        resp
    }
}

/// Core painter shared by [`Sparkline`] and chart helpers: renders smooth gradient fill,
/// monotone curve, peak & terminal markers, plus optional hover crosshair and clamped pill.
pub fn paint_interactive_sparkline(
    p: &mut Painter<'_>,
    values: &[f64],
    color: Color,
    palette: &TokenPalette,
    hovered_idx: Option<usize>,
    span_bounds: Option<(i64, i64)>,
    value_kind: SparklineValueKind,
) {
    let (w, h) = p.size();
    if w <= 1.0 || h <= 1.0 || values.is_empty() {
        return;
    }

    let pad_x = 3.0_f32;
    let pad_top = 8.0_f32;
    let pad_bottom = 4.0_f32;
    let plot_w = (w - pad_x * 2.0).max(1.0);
    let plot_h = (h - pad_top - pad_bottom).max(1.0);
    let base_y = h - pad_bottom;

    // Subtle midpoint telemetry guide line
    let mid_y = pad_top + plot_h * 0.5;
    p.line(
        (pad_x, mid_y),
        (w - pad_x, mid_y),
        0.75,
        palette.grid_line.alpha(0.55),
    );

    let mut max_v = 0.0_f64;
    let mut peak_idx: Option<usize> = None;
    for (i, &val) in values.iter().enumerate() {
        if val.is_finite() && val > max_v {
            max_v = val;
            peak_idx = Some(i);
        }
    }

    let count = values.len();
    let step_x = if count > 1 {
        plot_w / (count - 1) as f32
    } else {
        0.0
    };

    let pts: Vec<(f32, f32)> = values
        .iter()
        .enumerate()
        .map(|(i, &val)| {
            let x = if count > 1 {
                pad_x + i as f32 * step_x
            } else {
                w * 0.5
            };
            let y = if max_v > 0.0 && val.is_finite() {
                let ratio = (val.max(0.0) / max_v).clamp(0.0, 1.0) as f32;
                pad_top + plot_h * (1.0 - ratio)
            } else {
                base_y - 1.0
            };
            (x, y)
        })
        .collect();

    if max_v <= 0.0 {
        p.line(
            (pad_x, base_y - 1.0),
            (w - pad_x, base_y - 1.0),
            1.25,
            color.alpha(0.32),
        );
    } else {
        let mut line = Path::new();
        let mut area = Path::new();
        line.move_to(pts[0].0, pts[0].1);
        area.move_to(pts[0].0, base_y);
        area.line_to(pts[0].0, pts[0].1);

        append_monotone_cubic_curve(&mut line, &pts);
        append_monotone_cubic_curve(&mut area, &pts);

        let last_pt = *pts.last().unwrap();
        area.line_to(last_pt.0, base_y);
        area.close();

        let stops = [
            ColorStop::new(color.alpha(if palette.is_dark { 0.34 } else { 0.24 }), 0.0),
            ColorStop::new(color.alpha(0.02), 1.0),
        ];
        p.fill_path_gradient(
            &area,
            FillRule::NonZero,
            GradientShape::Linear(180.0),
            &stops,
            Rect::new(0.0, pad_top, w, base_y - pad_top),
        );
        p.stroke_path(&line, StrokeStyle::new(1.85).cap(LineCap::Round), color);

        // Peak bucket highlight dot
        if let Some(p_idx) = peak_idx {
            let (px, py) = pts[p_idx];
            p.rounded(
                Rect::new(px - 4.5, py - 4.5, 9.0, 9.0),
                4.5,
                color.alpha(0.24),
            );
            p.rounded(Rect::new(px - 2.4, py - 2.4, 4.8, 4.8), 2.4, color);
        }

        // Terminal endpoint dot
        let last_idx = pts.len() - 1;
        if peak_idx != Some(last_idx) {
            let (lx, ly) = pts[last_idx];
            p.rounded(
                Rect::new(lx - 2.2, ly - 2.2, 4.4, 4.4),
                2.2,
                color.alpha(0.92),
            );
        }
    }

    // Interactive hover tracking crosshair + double-ring focus marker + clamped preview pill
    if let Some(idx) = hovered_idx.filter(|&i| i < pts.len()) {
        let (hx, hy) = pts[idx];
        p.line((hx, 2.0), (hx, base_y), 1.0, color.alpha(0.68));
        p.rounded(
            Rect::new(hx - 5.5, hy - 5.5, 11.0, 11.0),
            5.5,
            color.alpha(0.24),
        );
        p.rounded(
            Rect::new(hx - 3.3, hy - 3.3, 6.6, 6.6),
            3.3,
            palette.surface,
        );
        p.rounded(Rect::new(hx - 2.2, hy - 2.2, 4.4, 4.4), 2.2, color);

        if let Some(preview) = sparkline_bucket_preview(values, idx, value_kind, span_bounds) {
            paint_sparkline_preview_pill(p, hx, (w, h), &preview, palette);
        }
    }
}

fn paint_sparkline_preview_pill(
    p: &mut Painter<'_>,
    anchor_x: f32,
    canvas_size: (f32, f32),
    preview: &SparklinePreview,
    palette: &TokenPalette,
) {
    let (w, h) = canvas_size;
    let mut font = Font::mono(9.5);
    font.tabular_nums = true;

    let full_w = p.measure(font, &preview.summary) + 10.0;
    let text = if full_w <= w - 4.0 {
        preview.summary.as_str()
    } else {
        preview.formatted_value.as_str()
    };
    let pill_w = (p.measure(font, text) + 10.0).min((w - 4.0).max(12.0));
    let pill_h = 15.0_f32.min((h - 2.0).max(12.0));

    // Place pill on the opposite side of the crosshair so the active marker remains unobscured
    let bx = if anchor_x > w * 0.52 {
        (anchor_x - pill_w - 8.0).clamp(2.0, (w - pill_w - 2.0).max(2.0))
    } else {
        (anchor_x + 8.0).clamp(2.0, (w - pill_w - 2.0).max(2.0))
    };
    let by = 1.0_f32;

    let rect = Rect::new(bx, by, pill_w, pill_h);
    p.rounded(
        Rect::new(rect.x - 1.0, rect.y - 1.0, rect.w + 2.0, rect.h + 2.0),
        5.0,
        palette.tooltip_border,
    );
    p.rounded(rect, 4.0, palette.tooltip_bg);
    p.text(font, (bx + 5.0, by + 2.0), text, palette.tooltip_text);
}

#[cfg(test)]
mod tests {
    use chrono::Local;
    use cpui::{App, FontSet, Ui};
    use cpui_test::{Harness, Role, Setup};
    use token_trace_engine::ResolvedTheme;

    use super::*;
    use crate::components::TokenUiExt;
    use crate::theme::{TokenPalette, build_app_fonts, build_cpui_theme};

    struct SparklineTestApp {
        resolved: ResolvedTheme,
        values: Vec<f64>,
        span: (i64, i64),
        last_hovered: Option<usize>,
    }

    impl App for SparklineTestApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let p = TokenPalette::for_resolved(self.resolved);
            let ptr = ui.pointer();
            ui.column()
                .fill()
                .p(16)
                .gap(8)
                .bg(p.window_bg)
                .children(|ui| {
                    let resp = ui
                        .sparkline(&self.values, p.prism_cyan, &p)
                        .h(40.0)
                        .span_bounds(self.span.0, self.span.1)
                        .value_kind(SparklineValueKind::Tokens(UnitMode::Km))
                        .aria_label("测试微型趋势图")
                        .response();
                    self.last_hovered = hovered_sparkline_bucket(&resp, ptr, self.values.len());
                });
        }
    }

    fn test_fonts() -> FontSet {
        let mut fonts = build_app_fonts();
        let bundled = cpui_test::fonts();
        fonts.ui.extend(bundled.ui);
        fonts.mono.extend(bundled.mono);
        fonts
    }

    #[test]
    fn sparkline_bucket_hit_test_maps_boundaries_and_rejects_outside() {
        assert_eq!(sparkline_bucket_at_x(-1.0, 310.0, 32), None);
        assert_eq!(sparkline_bucket_at_x(311.0, 310.0, 32), None);
        assert_eq!(sparkline_bucket_at_x(50.0, 0.0, 32), None);
        assert_eq!(sparkline_bucket_at_x(50.0, 310.0, 0), None);
        assert_eq!(sparkline_bucket_at_x(0.0, 310.0, 32), Some(0));
        assert_eq!(sparkline_bucket_at_x(10.0, 310.0, 32), Some(1));
        assert_eq!(sparkline_bucket_at_x(155.0, 310.0, 32), Some(16));
        assert_eq!(sparkline_bucket_at_x(310.0, 310.0, 32), Some(31));
        assert_eq!(sparkline_bucket_at_x(20.0, 100.0, 1), Some(0));
    }

    #[test]
    fn sparkline_renders_in_both_themes_tracks_hover_and_settles_zero_motion() {
        let now_ms = Local::now().timestamp_millis();
        let values: Vec<f64> = (0..32)
            .map(|i| ((i as f64 * 0.45).sin().abs() * 12_000.0) + 1_500.0)
            .collect();

        for resolved in [ResolvedTheme::Light, ResolvedTheme::Dark] {
            let mut theme = build_cpui_theme(resolved);
            theme.motion = 0.0;
            let setup = Setup::new()
                .size(360, 120)
                .scale(1.0)
                .theme(theme)
                .fonts(test_fonts());
            let mut h = Harness::with(
                setup,
                SparklineTestApp {
                    resolved,
                    values: values.clone(),
                    span: (now_ms - 86_400_000, now_ms),
                    last_hovered: None,
                },
            );

            // Second frame lets canvas settle layout size from frame 0 -> frame 1
            let idle_out = h.frame();
            assert!(
                !idle_out.repaint,
                "zero-motion Sparkline must settle to idle without repaint ({resolved:?})"
            );

            let baseline_pixels = h.snapshot().pixels.clone();
            let sp = h
                .find(Role::Image, "测试微型趋势图")
                .expect("Sparkline must expose Image accessibility label");
            let rect_before = sp.rect();
            assert!((rect_before.h - 40.0).abs() < 0.5);

            // Move pointer over middle bucket of the Sparkline
            let hover_pos = (rect_before.x + rect_before.w * 0.5, rect_before.y + 20.0);
            h.move_to(hover_pos);
            let hover_out = h.frame();
            assert!(
                !hover_out.repaint,
                "hovered Sparkline under motion=0 must not loop repaint ({resolved:?})"
            );
            assert!(
                h.app
                    .last_hovered
                    .is_some_and(|idx| (14..=17).contains(&idx)),
                "expected mid-bucket hover index, got {:?}",
                h.app.last_hovered
            );

            // Height must stay strictly unchanged (0.0px layout shift)
            let rect_after = h.get(Role::Image, "测试微型趋势图").rect();
            assert!(
                (rect_after.h - rect_before.h).abs() < 0.01
                    && (rect_after.y - rect_before.y).abs() < 0.01,
                "hovering Sparkline must never shift layout ({rect_before:?} -> {rect_after:?})"
            );

            // Rendered pixels must visibly change (tracking crosshair + preview capsule drawn)
            let changed_pixels = h
                .snapshot()
                .pixels
                .iter()
                .zip(baseline_pixels.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed_pixels > 40,
                "hovering Sparkline should draw crosshair & preview capsule (changed={changed_pixels})"
            );

            // Leaving restores idle state cleanly
            h.leave();
            let leave_out = h.frame();
            assert!(!leave_out.repaint);
            assert_eq!(h.app.last_hovered, None);
        }
    }
}
