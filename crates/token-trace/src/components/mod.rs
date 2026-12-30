//! Orbital Telemetry Workbench native `cpui 0.4.3` reusable component library.
//!
//! Follows `cpui`'s two native component idioms:
//! 1. Leaf/interactive widgets implement [`cpui::Widget`] and expose chainable modifiers on
//!    [`cpui::Element`] via `self.with(|w| ...)` so `.tooltip(...)`, `.disabled(...)`,
//!    `.aria_label(...)`, `.aria_role(...)`, and `.clicked()` compose naturally.
//! 2. Composite layout surfaces expose `#[must_use]` container builders borrowing `&mut Ui<'a>`
//!    and finishing with `.children(...)` / `.actions(...)`.

pub mod capsule;
pub mod command_palette;
pub mod header;
pub mod micro_bar;
pub mod shortcut_pill;
pub mod sparkline;
pub mod surface;
pub mod timing_waterfall;

pub use capsule::{MetricPill, MetricPillExt, StatusCapsule, StatusCapsuleExt};
pub use command_palette::{
    COMMAND_PALETTE_DIALOG_ID, CommandPalette, CommandPaletteState, PaletteAction, PaletteCommand,
    render_command_palette,
};
pub use header::SectionHeader;
pub use micro_bar::{MicroBar, MicroBarExt, MicroBarSegment};
pub use shortcut_pill::{
    ShortcutPill, ShortcutPillExt, format_platform_shortcut_for, format_shortcut_label,
};
pub use sparkline::{
    Sparkline, SparklineExt, SparklinePreview, SparklineValueKind, format_local_slice_window,
    format_sparkline_value, hovered_sparkline_bucket, paint_interactive_sparkline,
    sparkline_bucket_at_x, sparkline_bucket_preview,
};
pub use surface::TelemetrySurface;
pub use timing_waterfall::{
    TimingPhaseKind, TimingWaterfall, TimingWaterfallExt, TimingWaterfallModel,
    TimingWaterfallSegment, compute_timing_waterfall, format_timing_waterfall_tooltip,
    paint_timing_waterfall, timing_waterfall_segment_at_x,
};

use cpui::accesskit::Role;
use cpui::{Color, Element, Shortcut, Ui};
use token_trace_core::{RequestSpeedMetrics, TimingMetrics};

use crate::theme::TokenPalette;

/// Ergonomic `Ui` extension trait registering Token Trace's custom Orbital Telemetry components.
pub trait TokenUiExt<'a> {
    fn telemetry_surface(&mut self, palette: &TokenPalette) -> TelemetrySurface<'_, 'a>;

    fn section_header(
        &mut self,
        title: impl Into<String>,
        palette: &TokenPalette,
    ) -> SectionHeader<'_, 'a>;

    fn status_capsule(
        &mut self,
        label: impl Into<String>,
        color: Color,
    ) -> Element<'_, 'a, StatusCapsule>;

    fn metric_pill(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, MetricPill>;

    fn micro_bar(
        &mut self,
        fraction: f32,
        fill_color: Color,
        track_color: Color,
    ) -> Element<'_, 'a, MicroBar>;

    fn micro_bar_segmented(
        &mut self,
        segments: Vec<MicroBarSegment>,
        track_color: Color,
    ) -> Element<'_, 'a, MicroBar>;

    fn shortcut_pill(
        &mut self,
        shortcut: Shortcut,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, ShortcutPill>;

    fn shortcut_pill_text(
        &mut self,
        label: impl Into<String>,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, ShortcutPill>;

    fn sparkline<'s>(
        &mut self,
        values: &'s [f64],
        color: Color,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, Sparkline<'s>>;

    fn timing_waterfall(
        &mut self,
        timing: &TimingMetrics,
        speed: &RequestSpeedMetrics,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, TimingWaterfall>;
}

impl<'a> TokenUiExt<'a> for Ui<'a> {
    fn telemetry_surface(&mut self, palette: &TokenPalette) -> TelemetrySurface<'_, 'a> {
        TelemetrySurface::new(self, *palette)
    }

    fn section_header(
        &mut self,
        title: impl Into<String>,
        palette: &TokenPalette,
    ) -> SectionHeader<'_, 'a> {
        SectionHeader::new(self, title, *palette)
    }

    fn status_capsule(
        &mut self,
        label: impl Into<String>,
        color: Color,
    ) -> Element<'_, 'a, StatusCapsule> {
        self.add(StatusCapsule::new(label.into(), color))
    }

    fn metric_pill(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, MetricPill> {
        let k = label.into();
        let v = value.into();
        let aria = format!("{k}: {v}");
        self.add(MetricPill::new(k, v, *palette))
            .aria_role(Role::Label)
            .aria_label(aria)
    }

    fn micro_bar(
        &mut self,
        fraction: f32,
        fill_color: Color,
        track_color: Color,
    ) -> Element<'_, 'a, MicroBar> {
        let clamped = fraction.clamp(0.0, 1.0);
        self.add(MicroBar::new(clamped, fill_color, track_color))
            .aria_role(Role::Meter)
            .aria_value(format!("{:.0}%", clamped * 100.0))
            .aria_range(f64::from(clamped), 0.0, 1.0)
    }

    fn micro_bar_segmented(
        &mut self,
        segments: Vec<MicroBarSegment>,
        track_color: Color,
    ) -> Element<'_, 'a, MicroBar> {
        let bar = MicroBar::segmented(segments, track_color);
        let total = bar.total_fraction();
        self.add(bar)
            .aria_role(Role::Meter)
            .aria_value(format!("{:.0}%", total * 100.0))
            .aria_range(f64::from(total), 0.0, 1.0)
    }

    fn shortcut_pill(
        &mut self,
        shortcut: Shortcut,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, ShortcutPill> {
        let text = format_shortcut_label(shortcut);
        self.shortcut_pill_text(text, palette)
    }

    fn shortcut_pill_text(
        &mut self,
        label: impl Into<String>,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, ShortcutPill> {
        self.add(ShortcutPill::new(label.into(), *palette))
    }

    fn sparkline<'s>(
        &mut self,
        values: &'s [f64],
        color: Color,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, Sparkline<'s>> {
        self.add(Sparkline::new(values, color, *palette))
    }

    fn timing_waterfall(
        &mut self,
        timing: &TimingMetrics,
        speed: &RequestSpeedMetrics,
        palette: &TokenPalette,
    ) -> Element<'_, 'a, TimingWaterfall> {
        let widget = TimingWaterfall::new(timing, speed, *palette);
        let has_data = widget.has_data();
        let el = self.add(widget);
        if has_data {
            el.aria_role(Role::Image).aria_label("请求时延瀑布图")
        } else {
            el
        }
    }
}

#[cfg(test)]
mod tests {
    use cpui::{App, FontSet, IconName, Shortcut, Tone, Ui};
    use cpui_test::{Harness, Role, Setup};
    use token_trace_engine::ResolvedTheme;

    use super::*;
    use crate::theme::{TokenPalette, build_app_fonts, build_cpui_theme};

    struct ShowcaseApp {
        resolved: ResolvedTheme,
        capsule_clicks: usize,
        pill_clicks: usize,
    }

    impl App for ShowcaseApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let p = TokenPalette::for_resolved(self.resolved);
            ui.column()
                .fill()
                .p(16)
                .gap(12)
                .bg(p.window_bg)
                .children(|ui| {
                    ui.telemetry_surface(&p).prism_bar().children(|ui| {
                        ui.section_header("星轨遥测概览", &p)
                            .icon(IconName::Sparkle)
                            .subtitle("组件库渲染与无障碍角色验证")
                            .badge("活跃", Tone::Success)
                            .actions(|ui| {
                                ui.shortcut_pill(Shortcut::command('k'), &p);
                            });

                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            if ui
                                .status_capsule("实时监听中", p.success)
                                .with_dot()
                                .interactive(true)
                                .tooltip("点击检查监听状态")
                                .clicked()
                            {
                                self.capsule_clicks += 1;
                            }

                            if ui
                                .metric_pill("缓存命中", "91.4%", &p)
                                .value_color(p.cache_read)
                                .interactive(true)
                                .clicked()
                            {
                                self.pill_clicks += 1;
                            }
                        });

                        ui.micro_bar(0.76, p.cache_read, p.surface_sunken)
                            .h(6.0)
                            .aria_label("缓存命中率计量条");

                        ui.micro_bar_segmented(
                            vec![
                                MicroBarSegment::new(0.45, p.cache_read),
                                MicroBarSegment::new(0.30, p.uncached_input),
                                MicroBarSegment::new(0.15, p.thinking),
                            ],
                            p.surface_sunken,
                        )
                        .h(8.0)
                        .aria_label("Token 构成计量条");
                    });

                    ui.telemetry_surface(&p)
                        .elevated()
                        .accent_bar(p.prism_cyan)
                        .hover_highlight()
                        .children(|ui| {
                            ui.text("次级遥测面板").text_color(p.text_secondary);
                        });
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
    fn custom_components_render_accessibly_in_both_themes_and_settle_zero_motion() {
        for resolved in [ResolvedTheme::Light, ResolvedTheme::Dark] {
            let mut theme = build_cpui_theme(resolved);
            theme.motion = 0.0;
            let setup = Setup::new()
                .size(720, 420)
                .scale(1.0)
                .theme(theme)
                .fonts(test_fonts());
            let mut h = Harness::with(
                setup,
                ShowcaseApp {
                    resolved,
                    capsule_clicks: 0,
                    pill_clicks: 0,
                },
            );
            let out = h.frame();
            assert!(
                !out.repaint,
                "zero-motion components must settle to idle with zero continuous redraws ({resolved:?})"
            );

            // Non-blank pixels
            let first = h.snapshot().pixels[0];
            let distinct = h
                .snapshot()
                .pixels
                .iter()
                .filter(|&&px| px != first)
                .count();
            assert!(
                distinct > 500,
                "component showcase rendered blank ({resolved:?})"
            );

            // Verify AccessKit roles and labels
            assert!(h.find(Role::Label, "星轨遥测概览").is_some());
            assert!(h.find(Role::Label, "活跃").is_some());
            assert!(h.find(Role::Meter, "缓存命中率计量条").is_some());
            assert!(h.find(Role::Meter, "Token 构成计量条").is_some());

            let shortcut_text = format_shortcut_label(Shortcut::command('k'));
            assert!(
                h.find(Role::Label, &shortcut_text).is_some(),
                "expected shortcut pill {shortcut_text}"
            );

            // Verify interactive capsule & metric pill accept pointer clicks and settle cleanly
            h.click(Role::Button, "实时监听中");
            assert_eq!(h.app.capsule_clicks, 1);
            h.click(Role::Button, "缓存命中: 91.4%");
            assert_eq!(h.app.pill_clicks, 1);
            assert!(!h.frame().repaint);
        }
    }

    #[test]
    fn platform_shortcut_formatter_matches_macos_and_windows_linux_conventions() {
        assert_eq!(format_platform_shortcut_for(true, "K"), "⌘K");
        assert_eq!(format_platform_shortcut_for(true, "B"), "⌘B");
        assert_eq!(format_platform_shortcut_for(false, "K"), "Ctrl+K");
        assert_eq!(format_platform_shortcut_for(false, "B"), "Ctrl+B");
    }
}
