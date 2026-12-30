use cpui::{Color, CursorIcon, Gradient, Response, Sizing, Ui};

use crate::theme::TokenPalette;

#[derive(Debug, Clone, Copy)]
enum TopAccent {
    Solid(Color),
    Prism,
}

/// A `#[must_use]` container builder for layered Orbital Telemetry Workbench cards and panels.
///
/// Supports surface elevation (`surface` / `surface_elevated` / `surface_sunken`), crisp 1px
/// architectural borders, optional 2px top solid or orbital-prism accent rails, and subtle hover
/// highlights.
#[must_use = "a TelemetrySurface is declared by `children` or `children_with_response`"]
pub struct TelemetrySurface<'u, 'a> {
    ui: &'u mut Ui<'a>,
    palette: TokenPalette,
    width: Sizing,
    height: Sizing,
    pad_x: f32,
    pad_y: f32,
    gap: f32,
    radius: f32,
    bg: Color,
    border: Color,
    accent: Option<TopAccent>,
    hover_highlight: bool,
    interactive: bool,
}

impl<'u, 'a> TelemetrySurface<'u, 'a> {
    pub(crate) fn new(ui: &'u mut Ui<'a>, palette: TokenPalette) -> Self {
        Self {
            ui,
            palette,
            width: Sizing::FILL,
            height: Sizing::Fit,
            pad_x: 14.0,
            pad_y: 12.0,
            gap: 8.0,
            radius: 10.0,
            bg: palette.surface,
            border: palette.border,
            accent: None,
            hover_highlight: false,
            interactive: false,
        }
    }

    pub fn w(mut self, width: impl Into<Sizing>) -> Self {
        self.width = width.into();
        self
    }

    pub fn w_fill(mut self) -> Self {
        self.width = Sizing::FILL;
        self
    }

    pub fn h(mut self, height: impl Into<Sizing>) -> Self {
        self.height = height.into();
        self
    }

    pub fn h_fill(mut self) -> Self {
        self.height = Sizing::FILL;
        self
    }

    pub fn fill(mut self) -> Self {
        self.width = Sizing::FILL;
        self.height = Sizing::FILL;
        self
    }

    pub fn p(mut self, padding: f32) -> Self {
        self.pad_x = padding;
        self.pad_y = padding;
        self
    }

    pub fn px(mut self, padding: f32) -> Self {
        self.pad_x = padding;
        self
    }

    pub fn py(mut self, padding: f32) -> Self {
        self.pad_y = padding;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn rounded(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// Uses `palette.surface_elevated` as the surface background.
    pub fn elevated(mut self) -> Self {
        self.bg = self.palette.surface_elevated;
        self
    }

    /// Uses `palette.surface_sunken` as the recessed surface background.
    pub fn sunken(mut self) -> Self {
        self.bg = self.palette.surface_sunken;
        self.border = self.palette.border_subtle;
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = color;
        self
    }

    pub fn border_color(mut self, color: Color) -> Self {
        self.border = color;
        self
    }

    pub fn border_strong(mut self) -> Self {
        self.border = self.palette.border_strong;
        self
    }

    /// Adds a 2px top accent rail in `color` clipped cleanly to the rounded surface.
    pub fn accent_bar(mut self, color: Color) -> Self {
        self.accent = Some(TopAccent::Solid(color));
        self
    }

    /// Adds a 2px orbital prism gradient top rail (`prism_cyan -> prism_violet -> prism_pink`).
    pub fn prism_bar(mut self) -> Self {
        self.accent = Some(TopAccent::Prism);
        self
    }

    /// Highlights the card background and border subtly when hovered.
    pub fn hover_highlight(mut self) -> Self {
        self.hover_highlight = true;
        self
    }

    /// Marks the surface as clickable, enabling hover highlight and pointer cursor feedback.
    pub fn interactive(mut self) -> Self {
        self.interactive = true;
        self.hover_highlight = true;
        self
    }

    /// Declares the surface's child widgets.
    pub fn children<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        self.children_with_response(f).0
    }

    /// Declares the surface's child widgets and returns both the closure result and outer `Response`.
    pub fn children_with_response<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> (R, Response) {
        let hover_bg = self.palette.surface_hover;
        let hover_border = self.palette.border_strong;
        let palette = self.palette;
        let accent = self.accent;
        let interactive = self.interactive;
        let pad_x = self.pad_x;
        let pad_y = self.pad_y;
        let gap = self.gap;
        let fill_h = matches!(self.height, Sizing::Grow(_));

        let radius = self.radius;
        let mut outer = self
            .ui
            .column()
            .w(self.width)
            .h(self.height)
            .bg(self.bg)
            .border(1, self.border)
            .rounded(radius);

        if accent.is_some() {
            outer = outer.gap(0);
        } else {
            outer = outer.px(pad_x).py(pad_y).gap(gap);
        }

        if self.hover_highlight {
            outer = outer.hover(|s| s.bg(hover_bg).border(1, hover_border));
        }

        let (result, resp) = outer.children_with_response(|ui| {
            if let Some(bar) = accent {
                let inset_x = (radius * 0.5).min(6.0);
                ui.row().w_fill().px(inset_x).children(|ui| match bar {
                    TopAccent::Solid(color) => {
                        ui.row()
                            .w_fill()
                            .h(2)
                            .bg(color)
                            .rounded_b(2)
                            .children(|_| {});
                    }
                    TopAccent::Prism => {
                        let grad = Gradient::linear(90.0, palette.prism_cyan, palette.prism_pink)
                            .via(palette.prism_violet);
                        ui.row()
                            .w_fill()
                            .h(2)
                            .bg_gradient(grad)
                            .rounded_b(2)
                            .children(|_| {});
                    }
                });
                let mut inner = ui.column().w_fill().px(pad_x).py(pad_y).gap(gap);
                if fill_h {
                    inner = inner.h_fill();
                }
                inner.children(f)
            } else {
                f(ui)
            }
        });

        if interactive && resp.hovered() {
            self.ui.set_cursor(CursorIcon::Pointer);
        }

        (result, resp)
    }
}
