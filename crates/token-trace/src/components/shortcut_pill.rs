use cpui::accesskit::Role;
use cpui::{CursorIcon, Element, Response, Shortcut, Ui, Widget};

use crate::theme::TokenPalette;

/// Formats a `cpui::Shortcut` using platform conventions (`⌘K` on macOS, `Ctrl+K` on Windows/Linux).
pub fn format_shortcut_label(shortcut: Shortcut) -> String {
    shortcut.to_string()
}

/// Deterministic formatter for platform command shortcut badges (`⌘<KEY>` vs `Ctrl+<KEY>`).
pub fn format_platform_shortcut_for(is_apple: bool, key: &str) -> String {
    if is_apple {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// Recessed monochrome keyboard shortcut keycap pill (`⌘K` / `Ctrl+K`, `⌘B` / `Ctrl+B`).
#[derive(Debug, Clone)]
pub struct ShortcutPill {
    text: String,
    palette: TokenPalette,
    compact: bool,
    interactive: bool,
}

impl ShortcutPill {
    pub fn new(text: impl Into<String>, palette: TokenPalette) -> Self {
        Self {
            text: text.into(),
            palette,
            compact: false,
            interactive: false,
        }
    }

    pub fn from_shortcut(shortcut: Shortcut, palette: TokenPalette) -> Self {
        Self::new(format_shortcut_label(shortcut), palette)
    }
}

/// Chainable modifiers on `Element<'_, '_, ShortcutPill>`.
pub trait ShortcutPillExt {
    fn compact(self, compact: bool) -> Self;
    fn interactive(self, interactive: bool) -> Self;
}

impl ShortcutPillExt for Element<'_, '_, ShortcutPill> {
    fn compact(self, compact: bool) -> Self {
        self.with(|w| w.compact = compact)
    }

    fn interactive(self, interactive: bool) -> Self {
        self.with(|w| w.interactive = interactive)
    }
}

impl Widget for ShortcutPill {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        if self.interactive {
            let aria = self.text.clone();
            return ui
                .add(ShortcutPillInner(self))
                .aria_role(Role::Button)
                .aria_label(aria)
                .response();
        }
        ShortcutPillInner(self).show(ui)
    }
}

struct ShortcutPillInner(ShortcutPill);

impl Widget for ShortcutPillInner {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let pill_spec = self.0;
        let px = if pill_spec.compact { 4 } else { 6 };
        let py = if pill_spec.compact { 1 } else { 2 };
        let hover_bg = pill_spec.palette.surface_hover;
        let hover_border = pill_spec.palette.border_strong;

        let mut pill = ui
            .row()
            .px(px)
            .py(py)
            .bg(pill_spec.palette.surface_sunken)
            .border(1, pill_spec.palette.border)
            .rounded(4)
            .items_center();

        if pill_spec.interactive {
            pill = pill.hover(|s| s.bg(hover_bg).border(1, hover_border));
        }

        let (_, resp) = pill.children_with_response(|ui| {
            ui.text(&pill_spec.text)
                .text_size(10.5)
                .mono()
                .font_medium()
                .text_color(pill_spec.palette.text_secondary);
        });

        if pill_spec.interactive && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        resp
    }
}
