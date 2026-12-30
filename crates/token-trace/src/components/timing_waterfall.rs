use std::time::Duration;

use cpui::{Color, CursorIcon, Element, Font, Painter, Rect, Response, Side, Sizing, Ui, Widget};
use token_trace_core::{RequestSpeedMetrics, TimingMetrics, format_duration_ms};

use crate::theme::TokenPalette;

const WATERFALL_PAD_X: f32 = 4.0;
const WATERFALL_BAR_Y: f32 = 19.0;
const WATERFALL_BAR_H: f32 = 16.0;
const MIN_VISIBLE_SEG_W: f32 = 6.0;

/// Chronological phase inside a request's latency waterfall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingPhaseKind {
    Ttft,
    Streaming,
    Overhead,
}

impl TimingPhaseKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            TimingPhaseKind::Ttft => "首字等待 (TTFT)",
            TimingPhaseKind::Streaming => "流式生成 (Streaming)",
            TimingPhaseKind::Overhead => "其他阶段 / 收尾开销",
        }
    }

    pub fn legend_label_zh(self) -> &'static str {
        match self {
            TimingPhaseKind::Ttft => "TTFT",
            TimingPhaseKind::Streaming => "Streaming",
            TimingPhaseKind::Overhead => "其他",
        }
    }
}

/// One proportional horizontal phase segment inside a [`TimingWaterfallModel`].
#[derive(Debug, Clone, PartialEq)]
pub struct TimingWaterfallSegment {
    pub kind: TimingPhaseKind,
    pub duration_ms: u64,
    pub start_frac: f32,
    pub width_frac: f32,
    pub buffered_tail: bool,
}

/// Pure, layout-ready timing waterfall model derived from [`TimingMetrics`] and [`SpeedMetrics`].
#[derive(Debug, Clone, PartialEq)]
pub struct TimingWaterfallModel {
    pub total_ms: u64,
    pub buffered_tail: bool,
    pub segments: Vec<TimingWaterfallSegment>,
}

/// Computes the proportional timing waterfall layout for a request.
///
/// Returns `None` when all timing durations (`ttft_ms`, `streaming_ms`, `effective_duration_ms`)
/// are `0` or unreported so untimed/all-zero requests omit the waterfall completely.
pub fn compute_timing_waterfall(
    timing: &TimingMetrics,
    speed: &RequestSpeedMetrics,
) -> Option<TimingWaterfallModel> {
    let ttft = timing.ttft_ms.unwrap_or(0);
    let streaming = timing.streaming_ms.unwrap_or(0);
    let reported_total = timing.effective_duration_ms().unwrap_or(0);
    let total_ms = reported_total.max(ttft.saturating_add(streaming));
    if total_ms == 0 {
        return None;
    }

    let mut segments = Vec::with_capacity(3);
    let mut cursor = 0.0_f32;

    if ttft > 0 {
        let frac = (ttft as f64 / total_ms as f64).clamp(0.0, 1.0) as f32;
        segments.push(TimingWaterfallSegment {
            kind: TimingPhaseKind::Ttft,
            duration_ms: ttft,
            start_frac: cursor,
            width_frac: frac,
            buffered_tail: false,
        });
        cursor = (cursor + frac).min(1.0);
    }

    if streaming > 0 {
        let frac = (streaming as f64 / total_ms as f64).clamp(0.0, (1.0 - cursor) as f64) as f32;
        segments.push(TimingWaterfallSegment {
            kind: TimingPhaseKind::Streaming,
            duration_ms: streaming,
            start_frac: cursor,
            width_frac: frac,
            buffered_tail: speed.buffered_tail,
        });
        cursor = (cursor + frac).min(1.0);
    }

    let accounted = ttft.saturating_add(streaming);
    if total_ms > accounted {
        let rem = total_ms - accounted;
        let frac = (1.0 - cursor).max(0.0);
        segments.push(TimingWaterfallSegment {
            kind: TimingPhaseKind::Overhead,
            duration_ms: rem,
            start_frac: cursor,
            width_frac: frac,
            buffered_tail: false,
        });
    }

    Some(TimingWaterfallModel {
        total_ms,
        buffered_tail: speed.buffered_tail,
        segments,
    })
}

/// Computes exact horizontal `[x0, x1]` pixel bounds for each waterfall segment inside a track of
/// width `track_w` starting at `track_x`, ensuring ultra-short buffered-tail bursts remain visible
/// and hoverable while summing strictly to `track_w`.
fn segment_pixel_ranges(
    track_x: f32,
    track_w: f32,
    segments: &[TimingWaterfallSegment],
) -> Vec<(f32, f32)> {
    let n = segments.len();
    if n == 0 || !track_w.is_finite() || track_w <= 0.0 {
        return Vec::new();
    }

    let min_w = if track_w >= MIN_VISIBLE_SEG_W * n as f32 {
        MIN_VISIBLE_SEG_W
    } else {
        track_w / n as f32
    };

    let mut widths: Vec<f32> = segments
        .iter()
        .map(|s| (s.width_frac.max(0.0) * track_w).max(min_w))
        .collect();

    let sum: f32 = widths.iter().sum();
    if sum > track_w + 0.01 {
        let mut excess = sum - track_w;
        // Trim excess proportionally from segments wider than `min_w`
        let slack_total: f32 = widths.iter().map(|&w| (w - min_w).max(0.0)).sum();
        if slack_total > 0.01 {
            for w in &mut widths {
                let slack = (*w - min_w).max(0.0);
                if slack > 0.0 {
                    let take = (excess * (slack / slack_total)).min(slack);
                    *w -= take;
                }
            }
            excess = widths.iter().sum::<f32>() - track_w;
        }
        if excess > 0.01
            && let Some(last) = widths.last_mut()
        {
            *last = (*last - excess).max(0.0);
        }
    } else if sum < track_w - 0.01
        && let Some(last) = widths.last_mut()
    {
        *last += track_w - sum;
    }

    let mut ranges = Vec::with_capacity(n);
    let mut x = track_x;
    for (idx, w) in widths.into_iter().enumerate() {
        let x1 = if idx + 1 == n {
            track_x + track_w
        } else {
            (x + w).min(track_x + track_w)
        };
        ranges.push((x, x1));
        x = x1;
    }
    ranges
}

/// Maps a canvas-local pointer `local_x` inside a [`TimingWaterfall`] of width `width` to the
/// index of the hovered segment in `model.segments`.
pub fn timing_waterfall_segment_at_x(
    local_x: f32,
    width: f32,
    model: &TimingWaterfallModel,
) -> Option<usize> {
    if !local_x.is_finite()
        || !width.is_finite()
        || width <= 1.0
        || local_x < 0.0
        || local_x > width
        || model.segments.is_empty()
    {
        return None;
    }

    let track_x = WATERFALL_PAD_X;
    let track_w = (width - WATERFALL_PAD_X * 2.0).max(1.0);
    let clamped_x = local_x.clamp(track_x, track_x + track_w);
    let ranges = segment_pixel_ranges(track_x, track_w, &model.segments);
    for (idx, &(x0, x1)) in ranges.iter().enumerate() {
        if clamped_x >= x0 && (clamped_x <= x1 || idx + 1 == ranges.len()) {
            return Some(idx);
        }
    }
    None
}

/// Formats the hover tooltip readout for the hovered waterfall phase (or overall summary).
pub fn format_timing_waterfall_tooltip(
    model: &TimingWaterfallModel,
    hovered_seg: Option<usize>,
) -> String {
    let total_str = format_duration_ms(Some(model.total_ms));
    if let Some(seg) = hovered_seg.and_then(|idx| model.segments.get(idx)) {
        let pct = (seg.duration_ms as f64 / model.total_ms.max(1) as f64) * 100.0;
        let dur_str = format_duration_ms(Some(seg.duration_ms));
        if seg.buffered_tail {
            format!(
                "{} · {dur_str} ({pct:.1}%) · 尾部刷出 (Buffered Tail Flush) 触发整段速度回退",
                seg.kind.label_zh()
            )
        } else {
            format!(
                "{} · {dur_str} ({pct:.1}%) · 总耗时 {total_str}",
                seg.kind.label_zh()
            )
        }
    } else if model.buffered_tail {
        format!("总耗时 {total_str} · 检测到尾部刷出 (Buffered Tail Flush)")
    } else {
        format!("请求总耗时 {total_str}")
    }
}

/// Proportional request latency waterfall (`TTFT` vs `Streaming` + amber `Buffered Tail Flush`
/// terminal pulse marker) rendered via `ui.canvas` with interactive segment hover tooltips.
#[derive(Debug, Clone)]
pub struct TimingWaterfall {
    model: Option<TimingWaterfallModel>,
    palette: TokenPalette,
    width: Sizing,
    height: f32,
    interactive: bool,
}

impl TimingWaterfall {
    pub fn new(timing: &TimingMetrics, speed: &RequestSpeedMetrics, palette: TokenPalette) -> Self {
        Self {
            model: compute_timing_waterfall(timing, speed),
            palette,
            width: Sizing::FILL,
            height: 58.0,
            interactive: true,
        }
    }

    pub fn has_data(&self) -> bool {
        self.model.is_some()
    }

    pub fn model(&self) -> Option<&TimingWaterfallModel> {
        self.model.as_ref()
    }
}

/// Chainable modifiers on `Element<'_, '_, TimingWaterfall>`.
pub trait TimingWaterfallExt {
    fn w(self, width: impl Into<Sizing>) -> Self;
    fn h(self, height: f32) -> Self;
    fn interactive(self, interactive: bool) -> Self;
}

impl TimingWaterfallExt for Element<'_, '_, TimingWaterfall> {
    fn w(self, width: impl Into<Sizing>) -> Self {
        self.with(|w| w.width = width.into())
    }

    fn h(self, height: f32) -> Self {
        self.with(|w| w.height = height.max(44.0))
    }

    fn interactive(self, interactive: bool) -> Self {
        self.with(|w| w.interactive = interactive)
    }
}

impl Widget for TimingWaterfall {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Some(model) = self.model else {
            return ui.row().w(0).h(0).children_with_response(|_| {}).1;
        };

        let palette = self.palette;
        let interactive = self.interactive;
        let pointer = ui.pointer();
        let model_for_paint = model.clone();

        let canvas = ui.canvas(self.width, self.height);
        let resp = if interactive {
            canvas.track_pointer().paint(move |p| {
                let (w, _h) = p.size();
                let hovered_seg = if p.response().hovered() {
                    let rect = p.response().rect();
                    pointer.and_then(|(px, _)| {
                        timing_waterfall_segment_at_x(px - rect.x, w, &model_for_paint)
                    })
                } else {
                    None
                };
                paint_timing_waterfall(p, &model_for_paint, &palette, hovered_seg);
            })
        } else {
            canvas.pointer_events_none().paint(move |p| {
                paint_timing_waterfall(p, &model_for_paint, &palette, None);
            })
        };

        if interactive && resp.hovered() {
            ui.set_cursor(CursorIcon::Crosshair);
            let rect = resp.rect();
            let hovered_seg = pointer
                .and_then(|(px, _)| timing_waterfall_segment_at_x(px - rect.x, rect.w, &model));
            let tip = format_timing_waterfall_tooltip(&model, hovered_seg);
            ui.tooltip_with(&resp, tip)
                .side(Side::Top)
                .delay(Duration::ZERO);
        }

        resp
    }
}

fn segment_color(seg: &TimingWaterfallSegment, palette: &TokenPalette) -> Color {
    match seg.kind {
        TimingPhaseKind::Ttft => palette.prism_cyan,
        TimingPhaseKind::Streaming => {
            if seg.buffered_tail {
                palette.warning
            } else {
                palette.accent
            }
        }
        TimingPhaseKind::Overhead => palette.border_strong,
    }
}

/// Core painter for [`TimingWaterfall`]: draws top time ruler, recessed orbital track,
/// proportional phase bars, amber `Buffered Tail Flush` terminal pulse cap, and bottom legend.
pub fn paint_timing_waterfall(
    p: &mut Painter<'_>,
    model: &TimingWaterfallModel,
    palette: &TokenPalette,
    hovered_seg: Option<usize>,
) {
    let (w, h) = p.size();
    if w <= 2.0 || h <= 2.0 || model.segments.is_empty() {
        return;
    }

    let track_x = WATERFALL_PAD_X;
    let track_w = (w - WATERFALL_PAD_X * 2.0).max(1.0);
    let bar_y = WATERFALL_BAR_Y.min((h - 24.0).max(12.0));
    let bar_h = WATERFALL_BAR_H.min((h - bar_y - 16.0).max(10.0));

    let mut ruler_font = Font::mono(9.5);
    ruler_font.tabular_nums = true;

    // 1. Top timeline ruler (`0 ms`, optional midpoint, total duration)
    let start_lbl = "0 ms";
    let end_lbl = format_duration_ms(Some(model.total_ms));
    let end_w = p.measure(ruler_font, &end_lbl);
    p.text(ruler_font, (track_x, 2.0), start_lbl, palette.text_muted);
    p.text(
        ruler_font,
        ((track_x + track_w - end_w).max(track_x + 42.0), 2.0),
        &end_lbl,
        palette.text_secondary,
    );
    if track_w >= 240.0 {
        let mid_lbl = format_duration_ms(Some(model.total_ms / 2));
        let mid_w = p.measure(ruler_font, &mid_lbl);
        let mid_x = track_x + track_w * 0.5;
        p.text(
            ruler_font,
            (mid_x - mid_w * 0.5, 2.0),
            &mid_lbl,
            palette.text_muted.alpha(0.85),
        );
    }

    // Subtle baseline ticks connecting ruler to waterfall track
    for frac in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        let tx = track_x + track_w * frac;
        p.line(
            (tx, bar_y - 3.5),
            (tx, bar_y),
            1.0,
            palette.grid_line.alpha(0.85),
        );
    }

    // 2. Sunken waterfall track + subtle 1px border (outer border + 1px inset fill)
    let track_rect = Rect::new(track_x, bar_y, track_w, bar_h);
    p.rounded(track_rect, 4.5, palette.border_subtle);
    p.rounded(
        Rect::new(
            track_rect.x + 1.0,
            track_rect.y + 1.0,
            (track_rect.w - 2.0).max(1.0),
            (track_rect.h - 2.0).max(1.0),
        ),
        3.5,
        palette.surface_sunken,
    );

    // 3. Proportional phase segments
    let ranges = segment_pixel_ranges(track_x, track_w, &model.segments);
    let mut tail_anchor: Option<(f32, f32)> = None;

    for (idx, (seg, &(x0, x1))) in model.segments.iter().zip(ranges.iter()).enumerate() {
        let seg_w = (x1 - x0).max(0.0);
        if seg_w <= 0.5 {
            continue;
        }
        let base_color = segment_color(seg, palette);
        let is_hovered = hovered_seg == Some(idx);
        let fill = if hovered_seg.is_some() && !is_hovered {
            base_color.alpha(0.56)
        } else {
            base_color
        };

        let inset = if model.segments.len() > 1 && idx > 0 {
            1.0
        } else {
            0.0
        };
        let draw_x = x0 + inset;
        let draw_w = (seg_w - inset).max(1.5);
        let seg_rect = Rect::new(draw_x, bar_y + 1.5, draw_w, (bar_h - 3.0).max(4.0));
        if is_hovered {
            p.rounded(
                Rect::new(
                    seg_rect.x - 1.0,
                    seg_rect.y - 1.0,
                    seg_rect.w + 2.0,
                    seg_rect.h + 2.0,
                ),
                3.5,
                palette.text_primary,
            );
        }
        p.rounded(seg_rect, 3.0, fill);

        // Subtle luminous top sheen across filled phase bar
        p.rounded(
            Rect::new(draw_x + 1.0, bar_y + 2.0, (draw_w - 2.0).max(1.0), 2.0),
            1.0,
            Color::hex(0xFFFFFF).alpha(if palette.is_dark { 0.18 } else { 0.28 }),
        );

        if seg.buffered_tail {
            tail_anchor = Some((x1, bar_y + bar_h * 0.5));
        }
    }

    // 4. Amber terminal `Buffered Tail Flush` pulse beacon & cap
    if model.buffered_tail {
        let (ax, ay) = tail_anchor.unwrap_or((track_x + track_w, bar_y + bar_h * 0.5));
        let cap_x = ax.min(track_x + track_w - 1.5);
        // Soft amber halo
        p.rounded(
            Rect::new(cap_x - 6.0, ay - 6.0, 12.0, 12.0),
            6.0,
            palette.warning.alpha(0.28),
        );
        // Crisp amber vertical flush pulse bar
        p.rounded(
            Rect::new(cap_x - 1.5, bar_y - 1.0, 3.0, bar_h + 2.0),
            1.5,
            palette.warning,
        );
        // Double-ring beacon anchor at center
        p.rounded(
            Rect::new(cap_x - 3.2, ay - 3.2, 6.4, 6.4),
            3.2,
            palette.surface,
        );
        p.rounded(
            Rect::new(cap_x - 2.0, ay - 2.0, 4.0, 4.0),
            2.0,
            palette.warning,
        );
    }

    // 5. Compact bottom in-canvas legend (drawn on canvas so zero extra AccessKit Role::Label nodes
    //    are emitted, preserving strict zero-value tile omission queries)
    let legend_y = bar_y + bar_h + 6.0;
    if legend_y + 11.0 <= h + 1.0 {
        let mut legend_font = Font::mono(9.5);
        legend_font.tabular_nums = true;
        let mut lx = track_x;
        let max_x = track_x + track_w;

        for (idx, seg) in model.segments.iter().enumerate() {
            let dot_color = segment_color(seg, palette);
            let item_text = format!(
                "{} {}",
                seg.kind.legend_label_zh(),
                format_duration_ms(Some(seg.duration_ms))
            );
            let item_w = 10.0 + p.measure(legend_font, &item_text);
            if lx + item_w > max_x + 1.0 {
                break;
            }
            p.rounded(Rect::new(lx, legend_y + 2.5, 6.0, 6.0), 3.0, dot_color);
            let txt_color = if hovered_seg == Some(idx) {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            p.text(legend_font, (lx + 9.0, legend_y), &item_text, txt_color);
            lx += item_w + 12.0;
        }

        if model.buffered_tail {
            let tail_lbl = "尾部刷出";
            let tail_w = 10.0 + p.measure(legend_font, tail_lbl);
            if lx + tail_w <= max_x + 1.0 {
                p.rounded(
                    Rect::new(lx, legend_y + 2.5, 6.0, 6.0),
                    3.0,
                    palette.warning,
                );
                p.text(legend_font, (lx + 9.0, legend_y), tail_lbl, palette.warning);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cpui::{App, FontSet, Ui};
    use cpui_test::{Harness, Role, Setup};
    use token_trace_core::SpeedMode;
    use token_trace_engine::ResolvedTheme;

    use super::*;
    use crate::components::TokenUiExt;
    use crate::theme::{TokenPalette, build_app_fonts, build_cpui_theme};

    struct WaterfallTestApp {
        resolved: ResolvedTheme,
        timing: TimingMetrics,
        speed: RequestSpeedMetrics,
    }

    impl App for WaterfallTestApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let p = TokenPalette::for_resolved(self.resolved);
            ui.column()
                .fill()
                .p(16)
                .gap(8)
                .bg(p.window_bg)
                .children(|ui| {
                    ui.timing_waterfall(&self.timing, &self.speed, &p);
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
    fn compute_timing_waterfall_handles_zero_proportional_and_buffered_tail() {
        let zero_timing = TimingMetrics {
            ttft_ms: Some(0),
            streaming_ms: None,
            total_duration_ms: Some(0),
        };
        let empty_speed = RequestSpeedMetrics {
            stream_tps: None,
            whole_tps: None,
            display_tps: None,
            mode: SpeedMode::None,
            denom_ms: 0,
            buffered_tail: false,
            is_sustained: false,
        };
        assert!(compute_timing_waterfall(&zero_timing, &empty_speed).is_none());

        // Normal TTFT + Streaming + small overhead
        let normal_timing = TimingMetrics {
            ttft_ms: Some(1_000),
            streaming_ms: Some(8_000),
            total_duration_ms: Some(10_000),
        };
        let normal_speed = RequestSpeedMetrics {
            stream_tps: Some(80.0),
            whole_tps: Some(64.0),
            display_tps: Some(80.0),
            mode: SpeedMode::Stream,
            denom_ms: 8_000,
            buffered_tail: false,
            is_sustained: true,
        };
        let model = compute_timing_waterfall(&normal_timing, &normal_speed).unwrap();
        assert_eq!(model.total_ms, 10_000);
        assert!(!model.buffered_tail);
        assert_eq!(model.segments.len(), 3);
        assert_eq!(model.segments[0].kind, TimingPhaseKind::Ttft);
        assert!((model.segments[0].width_frac - 0.1).abs() < 1e-4);
        assert_eq!(model.segments[1].kind, TimingPhaseKind::Streaming);
        assert!((model.segments[1].width_frac - 0.8).abs() < 1e-4);
        assert_eq!(model.segments[2].kind, TimingPhaseKind::Overhead);
        assert_eq!(model.segments[2].duration_ms, 1_000);

        // Hit-testing across boundaries
        assert_eq!(timing_waterfall_segment_at_x(-1.0, 408.0, &model), None);
        assert_eq!(timing_waterfall_segment_at_x(409.0, 408.0, &model), None);
        assert_eq!(timing_waterfall_segment_at_x(16.0, 408.0, &model), Some(0));
        assert_eq!(timing_waterfall_segment_at_x(200.0, 408.0, &model), Some(1));
        assert_eq!(timing_waterfall_segment_at_x(395.0, 408.0, &model), Some(2));

        // Buffered-tail burst: TTFT=11800ms, Streaming=250ms, Total=12050ms
        let tail_timing = TimingMetrics {
            ttft_ms: Some(11_800),
            streaming_ms: Some(250),
            total_duration_ms: Some(12_050),
        };
        let tail_speed = RequestSpeedMetrics {
            stream_tps: Some(5600.0),
            whole_tps: Some(116.2),
            display_tps: Some(116.2),
            mode: SpeedMode::Whole,
            denom_ms: 12_050,
            buffered_tail: true,
            is_sustained: true,
        };
        let tail_model = compute_timing_waterfall(&tail_timing, &tail_speed).unwrap();
        assert!(tail_model.buffered_tail);
        assert_eq!(tail_model.segments.len(), 2);
        assert!(tail_model.segments[1].buffered_tail);
        // Trailing edge hits the Streaming (buffered tail) segment cleanly!
        assert_eq!(
            timing_waterfall_segment_at_x(402.0, 408.0, &tail_model),
            Some(1)
        );
        let tip = format_timing_waterfall_tooltip(&tail_model, Some(1));
        assert!(tip.contains("尾部刷出"));
        assert!(tip.contains("Buffered Tail Flush"));
    }

    #[test]
    fn timing_waterfall_renders_both_themes_omits_zero_shows_hover_tooltip_and_settles_zero_motion()
    {
        let tail_timing = TimingMetrics {
            ttft_ms: Some(4_200),
            streaming_ms: Some(250),
            total_duration_ms: Some(4_450),
        };
        let tail_speed = RequestSpeedMetrics {
            stream_tps: Some(3200.0),
            whole_tps: Some(180.0),
            display_tps: Some(180.0),
            mode: SpeedMode::Whole,
            denom_ms: 4_450,
            buffered_tail: true,
            is_sustained: true,
        };

        for resolved in [ResolvedTheme::Light, ResolvedTheme::Dark] {
            let mut theme = build_cpui_theme(resolved);
            theme.motion = 0.0;

            // 1. Timed request renders Role::Image, shows tooltip on hover, and settles zero-motion
            let setup = Setup::new()
                .size(460, 110)
                .scale(1.0)
                .theme(theme)
                .fonts(test_fonts());
            let mut h = Harness::with(
                setup,
                WaterfallTestApp {
                    resolved,
                    timing: tail_timing,
                    speed: tail_speed,
                },
            );
            let idle = h.frame();
            assert!(
                !idle.repaint,
                "zero-motion TimingWaterfall must settle with zero idle redraws ({resolved:?})"
            );

            let wf = h
                .find(Role::Image, "请求时延瀑布图")
                .expect("TimingWaterfall must expose Role::Image");
            let rect = wf.rect();
            assert!(rect.w > 300.0 && rect.h >= 50.0);

            // Must NOT emit a Role::Label named "首字延迟 (TTFT)"
            assert!(h.find(Role::Label, "首字延迟 (TTFT)").is_none());

            // Hover left (TTFT) -> tooltip appears and highlights segment
            let before_px = h.snapshot().pixels.clone();
            h.move_to((rect.x + rect.w * 0.25, rect.y + 26.0));
            let hover_out = h.frame();
            assert!(!hover_out.repaint);
            assert!(
                !h.all(Role::Tooltip).is_empty(),
                "hovering TimingWaterfall must display a segment detail tooltip ({resolved:?})"
            );
            let changed = h
                .snapshot()
                .pixels
                .iter()
                .zip(before_px.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > 30,
                "hovering segment should visibly update pixels"
            );

            // Hover trailing edge (Buffered Tail Flush) -> tooltip mentions 尾部刷出
            h.move_to((rect.x + rect.w - 6.0, rect.y + 26.0));
            let tail_out = h.frame();
            assert!(!tail_out.repaint);
            assert!(!h.all(Role::Tooltip).is_empty());
            assert!(
                h.all(Role::Label)
                    .iter()
                    .any(|el| el.name().is_some_and(|n| n.contains("尾部刷出"))),
                "hovering buffered-tail segment must mention 尾部刷出 in tooltip"
            );

            h.leave();
            assert!(!h.frame().repaint);

            // 2. All-zero timing omits TimingWaterfall cleanly (no Role::Image)
            let zero_setup = Setup::new()
                .size(460, 110)
                .scale(1.0)
                .theme(theme)
                .fonts(test_fonts());
            let mut h_zero = Harness::with(
                zero_setup,
                WaterfallTestApp {
                    resolved,
                    timing: TimingMetrics {
                        ttft_ms: Some(0),
                        streaming_ms: None,
                        total_duration_ms: Some(0),
                    },
                    speed: RequestSpeedMetrics {
                        stream_tps: None,
                        whole_tps: None,
                        display_tps: None,
                        mode: SpeedMode::None,
                        denom_ms: 0,
                        buffered_tail: false,
                        is_sustained: false,
                    },
                },
            );
            assert!(!h_zero.frame().repaint);
            assert!(
                h_zero.find(Role::Image, "请求时延瀑布图").is_none(),
                "all-zero timing must omit TimingWaterfall Role::Image"
            );
        }
    }
}
