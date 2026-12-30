use cpui::{Color, IconName, Tone, Ui};

use crate::theme::TokenPalette;

/// A `#[must_use]` header builder unifying section titles, optional leading icons, count/status
/// badges, muted subtitles, and right-aligned action slots.
#[must_use = "a SectionHeader is declared by `show()` or `actions(...)`"]
pub struct SectionHeader<'u, 'a> {
    ui: &'u mut Ui<'a>,
    title: String,
    subtitle: Option<String>,
    badge: Option<(String, Tone)>,
    icon: Option<IconName>,
    icon_color: Option<Color>,
    title_size: f32,
    palette: TokenPalette,
}

impl<'u, 'a> SectionHeader<'u, 'a> {
    pub(crate) fn new(ui: &'u mut Ui<'a>, title: impl Into<String>, palette: TokenPalette) -> Self {
        Self {
            ui,
            title: title.into(),
            subtitle: None,
            badge: None,
            icon: None,
            icon_color: None,
            title_size: 13.5,
            palette,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_color(mut self, color: Color) -> Self {
        self.icon_color = Some(color);
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn badge(mut self, text: impl Into<String>, tone: Tone) -> Self {
        self.badge = Some((text.into(), tone));
        self
    }

    pub fn title_size(mut self, size: f32) -> Self {
        self.title_size = size;
        self
    }

    /// Renders the header without trailing action controls.
    pub fn show(self) {
        self.actions(|_| {});
    }

    /// Renders the header with a trailing right-aligned action slot.
    pub fn actions<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let palette = self.palette;
        let icon = self.icon;
        let icon_color = self.icon_color.unwrap_or(palette.accent);
        let title = self.title;
        let subtitle = self.subtitle;
        let badge = self.badge;
        let title_size = self.title_size;

        self.ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.column().gap(2).children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    if let Some(ic) = icon {
                        ui.icon(ic).size(title_size + 1.0).text_color(icon_color);
                    }
                    ui.text(&title)
                        .text_size(title_size)
                        .font_semibold()
                        .text_color(palette.text_primary)
                        .truncate();
                    if let Some((badge_text, tone)) = badge {
                        ui.badge(badge_text).tone(tone);
                    }
                });
                if let Some(sub) = subtitle {
                    ui.text(sub)
                        .text_size(11.5)
                        .text_color(palette.text_muted)
                        .truncate();
                }
            });
            ui.spacer();
            f(ui)
        })
    }
}
