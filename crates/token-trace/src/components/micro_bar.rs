use cpui::{Color, Element, Rect, Response, Sizing, Ui, Widget};

/// A single proportional fill slice inside a [`MicroBar`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MicroBarSegment {
    pub fraction: f32,
    pub color: Color,
}

impl MicroBarSegment {
    pub const fn new(fraction: f32, color: Color) -> Self {
        Self { fraction, color }
    }
}

/// Proportional single- or multi-segment micro meter bar rendered via `ui.canvas`.
#[derive(Debug, Clone)]
pub struct MicroBar {
    segments: Vec<MicroBarSegment>,
    track_color: Color,
    width: Sizing,
    height: f32,
    radius: f32,
    segment_gap: f32,
}

impl MicroBar {
    pub fn new(fraction: f32, fill_color: Color, track_color: Color) -> Self {
        Self {
            segments: vec![MicroBarSegment::new(fraction.clamp(0.0, 1.0), fill_color)],
            track_color,
            width: Sizing::FILL,
            height: 6.0,
            radius: 3.0,
            segment_gap: 1.5,
        }
    }

    pub fn segmented(segments: Vec<MicroBarSegment>, track_color: Color) -> Self {
        Self {
            segments,
            track_color,
            width: Sizing::FILL,
            height: 6.0,
            radius: 3.0,
            segment_gap: 1.5,
        }
    }

    pub fn total_fraction(&self) -> f32 {
        self.segments
            .iter()
            .map(|s| {
                if s.fraction.is_finite() {
                    s.fraction.max(0.0)
                } else {
                    0.0
                }
            })
            .sum::<f32>()
            .clamp(0.0, 1.0)
    }
}

/// Chainable modifiers on `Element<'_, '_, MicroBar>`.
pub trait MicroBarExt {
    fn w(self, width: impl Into<Sizing>) -> Self;
    fn w_fill(self) -> Self;
    fn h(self, height: f32) -> Self;
    fn rounded(self, radius: f32) -> Self;
    fn segment_gap(self, gap: f32) -> Self;
    fn track_color(self, color: Color) -> Self;
    fn push_segment(self, fraction: f32, color: Color) -> Self;
}

impl MicroBarExt for Element<'_, '_, MicroBar> {
    fn w(self, width: impl Into<Sizing>) -> Self {
        self.with(|w| w.width = width.into())
    }

    fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    fn h(self, height: f32) -> Self {
        self.with(|w| {
            w.height = height.max(2.0);
            w.radius = (w.height * 0.5).min(w.radius);
        })
    }

    fn rounded(self, radius: f32) -> Self {
        self.with(|w| w.radius = radius.max(0.0))
    }

    fn segment_gap(self, gap: f32) -> Self {
        self.with(|w| w.segment_gap = gap.max(0.0))
    }

    fn track_color(self, color: Color) -> Self {
        self.with(|w| w.track_color = color)
    }

    fn push_segment(self, fraction: f32, color: Color) -> Self {
        self.with(|w| w.segments.push(MicroBarSegment::new(fraction, color)))
    }
}

impl Widget for MicroBar {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let segments = self.segments;
        let track_color = self.track_color;
        let radius = self.radius;
        let seg_gap = self.segment_gap;

        ui.canvas(self.width, self.height)
            .pointer_events_none()
            .paint(move |p| {
                let (w, h) = p.size();
                if w <= 1.0 || h <= 1.0 {
                    return;
                }
                let r = radius.min(h * 0.5);
                p.rounded(Rect::new(0.0, 0.0, w, h), r, track_color);

                let positive: Vec<MicroBarSegment> = segments
                    .iter()
                    .copied()
                    .filter(|s| s.fraction.is_finite() && s.fraction > 0.0)
                    .collect();
                if positive.is_empty() {
                    return;
                }

                let raw_sum: f32 = positive.iter().map(|s| s.fraction).sum();
                let scale = if raw_sum > 1.0 { 1.0 / raw_sum } else { 1.0 };
                let total_gap = if positive.len() > 1 {
                    seg_gap * (positive.len() - 1) as f32
                } else {
                    0.0
                };
                let usable_w = (w - total_gap).max(0.0);

                let mut x = 0.0;
                for (idx, seg) in positive.iter().enumerate() {
                    let seg_w = (usable_w * (seg.fraction * scale)).max(if seg.fraction > 0.0 {
                        2.0
                    } else {
                        0.0
                    });
                    let clamped_w = seg_w.min((w - x).max(0.0));
                    if clamped_w > 0.5 {
                        p.rounded(Rect::new(x, 0.0, clamped_w, h), r, seg.color);
                    }
                    x += clamped_w;
                    if idx + 1 < positive.len() {
                        x += seg_gap;
                    }
                    if x >= w {
                        break;
                    }
                }
            })
    }
}
