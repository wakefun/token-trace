use cpui::accesskit::Role;
use cpui::{Color, CursorIcon, Element, IconName, Rect, Response, Ui, Widget};

use crate::theme::TokenPalette;

/// Semantic telemetry status pill with optional live dot indicator, icon, tabular numerals,
/// and interactive button affordance.
#[derive(Debug, Clone)]
pub struct StatusCapsule {
    label: String,
    color: Color,
    dot: bool,
    icon: Option<IconName>,
    mono: bool,
    interactive: bool,
    compact: bool,
    text_size: f32,
    bg_alpha: f32,
    border_alpha: f32,
}

impl StatusCapsule {
    pub fn new(label: impl Into<String>, color: Color) -> Self {
        Self {
            label: label.into(),
            color,
            dot: false,
            icon: None,
            mono: false,
            interactive: false,
            compact: false,
            text_size: 11.5,
            bg_alpha: 0.12,
            border_alpha: 0.32,
        }
    }
}

/// Chainable modifiers on `Element<'_, '_, StatusCapsule>`.
pub trait StatusCapsuleExt {
    fn dot(self, show: bool) -> Self;
    fn with_dot(self) -> Self;
    fn icon(self, icon: IconName) -> Self;
    fn mono(self, mono: bool) -> Self;
    fn interactive(self, interactive: bool) -> Self;
    fn compact(self, compact: bool) -> Self;
    fn text_size(self, size: f32) -> Self;
    fn tint(self, bg_alpha: f32, border_alpha: f32) -> Self;
}

impl StatusCapsuleExt for Element<'_, '_, StatusCapsule> {
    fn dot(self, show: bool) -> Self {
        self.with(|w| w.dot = show)
    }

    fn with_dot(self) -> Self {
        self.dot(true)
    }

    fn icon(self, icon: IconName) -> Self {
        self.with(|w| w.icon = Some(icon))
    }

    fn mono(self, mono: bool) -> Self {
        self.with(|w| w.mono = mono)
    }

    fn interactive(self, interactive: bool) -> Self {
        self.with(|w| w.interactive = interactive)
    }

    fn compact(self, compact: bool) -> Self {
        self.with(|w| w.compact = compact)
    }

    fn text_size(self, size: f32) -> Self {
        self.with(|w| w.text_size = size)
    }

    fn tint(self, bg_alpha: f32, border_alpha: f32) -> Self {
        self.with(|w| {
            w.bg_alpha = bg_alpha;
            w.border_alpha = border_alpha;
        })
    }
}

impl Widget for StatusCapsule {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        if self.interactive {
            let aria = self.label.clone();
            return ui
                .add(StatusCapsuleInner(self))
                .aria_role(Role::Button)
                .aria_label(aria)
                .response();
        }
        StatusCapsuleInner(self).show(ui)
    }
}

struct StatusCapsuleInner(StatusCapsule);

impl Widget for StatusCapsuleInner {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let cap = self.0;
        let color = cap.color;
        let pad_x = if cap.compact { 7 } else { 9 };
        let gap = if cap.compact { 5 } else { 6 };

        let mut row = ui
            .row()
            .px(pad_x)
            .py(4)
            .gap(gap)
            .bg(color.alpha(cap.bg_alpha))
            .border(1, color.alpha(cap.border_alpha))
            .rounded_full()
            .items_center();

        if cap.interactive {
            let hover_bg = color.alpha((cap.bg_alpha + 0.08).min(0.42));
            let hover_border = color.alpha((cap.border_alpha + 0.22).min(0.75));
            row = row.hover(|s| s.bg(hover_bg).border(1, hover_border));
        }

        let (_, resp) = row.children_with_response(|ui| {
            if cap.dot {
                ui.canvas(7, 7).pointer_events_none().paint(move |p| {
                    let (w, h) = p.size();
                    if w <= 1.0 || h <= 1.0 {
                        return;
                    }
                    p.rounded(Rect::new(0.0, 0.0, w, h), 3.5, color);
                });
            }
            if let Some(ic) = cap.icon {
                ui.icon(ic).size(cap.text_size + 1.0).text_color(color);
            }
            let mut label = ui
                .text(&cap.label)
                .text_size(cap.text_size)
                .font_medium()
                .text_color(color)
                .tabular_nums(true);
            if cap.mono {
                label = label.mono();
            }
            let _ = label;
        });

        if cap.interactive && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}

/// Compact key-value telemetry metric capsule (e.g., `TTFT` · `680 ms`) for summary strips
/// and section headers.
#[derive(Debug, Clone)]
pub struct MetricPill {
    label: String,
    value: String,
    value_color: Color,
    palette: TokenPalette,
    mono_value: bool,
    interactive: bool,
}

impl MetricPill {
    pub fn new(label: impl Into<String>, value: impl Into<String>, palette: TokenPalette) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            value_color: palette.text_primary,
            palette,
            mono_value: true,
            interactive: false,
        }
    }
}

/// Chainable modifiers on `Element<'_, '_, MetricPill>`.
pub trait MetricPillExt {
    fn value_color(self, color: Color) -> Self;
    fn mono_value(self, mono: bool) -> Self;
    fn interactive(self, interactive: bool) -> Self;
}

impl MetricPillExt for Element<'_, '_, MetricPill> {
    fn value_color(self, color: Color) -> Self {
        self.with(|w| w.value_color = color)
    }

    fn mono_value(self, mono: bool) -> Self {
        self.with(|w| w.mono_value = mono)
    }

    fn interactive(self, interactive: bool) -> Self {
        let role = if interactive {
            Role::Button
        } else {
            Role::Label
        };
        self.with(|w| w.interactive = interactive).aria_role(role)
    }
}

impl Widget for MetricPill {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let hover_bg = self.palette.surface_hover;
        let hover_border = self.palette.border_strong;

        let mut row = ui
            .row()
            .px(8)
            .py(3)
            .gap(6)
            .bg(self.palette.surface_sunken)
            .border(1, self.palette.border_subtle)
            .rounded(6)
            .items_center();

        if self.interactive {
            row = row.hover(|s| s.bg(hover_bg).border(1, hover_border));
        }

        let (_, resp) = row.children_with_response(|ui| {
            ui.text(&self.label)
                .text_size(11.0)
                .text_color(self.palette.text_muted);
            let mut val = ui
                .text(&self.value)
                .text_size(11.5)
                .font_semibold()
                .text_color(self.value_color)
                .tabular_nums(true);
            if self.mono_value {
                val = val.mono();
            }
            let _ = val;
        });

        if self.interactive && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}
