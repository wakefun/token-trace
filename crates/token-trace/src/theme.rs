use cpui::{Appearance, Color, FontFeature, FontSet, FontSpec, Theme, Tone};
use token_trace_core::{CacheAnomalyKind, RoutingStatus};
use token_trace_engine::{ResolvedTheme, ThemeMode};

/// Cohesive, high-contrast Orbital Telemetry Workbench color tokens across Dark
/// (`深空星轨遥测`) and Light (`瓷白实验室`) palettes.
#[derive(Debug, Clone, Copy)]
pub struct TokenPalette {
    pub is_dark: bool,
    pub window_bg: Color,
    pub header_bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub surface_sunken: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub border_strong: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,

    // Orbital prism brand accents (derived from Token Trace brand icon)
    pub prism_cyan: Color,
    pub prism_blue: Color,
    pub prism_violet: Color,
    pub prism_pink: Color,

    // Semantic telemetry series colors
    pub accent: Color,
    pub cache_read: Color,
    pub uncached_input: Color,
    pub thinking: Color,
    pub visible_output: Color,

    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,

    // Heatmap 5-step intensity scale (level 0..=4)
    pub heatmap: [Color; 5],
    // Model health cell colors
    pub health_idle: Color,
    pub health_ok: Color,
    pub health_degraded: Color,
    pub health_err: Color,
    // Chart overlays
    pub grid_line: Color,
    pub tooltip_bg: Color,
    pub tooltip_border: Color,
    pub tooltip_text: Color,
    pub tooltip_muted: Color,
}

impl TokenPalette {
    pub fn for_resolved(resolved: ResolvedTheme) -> Self {
        match resolved {
            ResolvedTheme::Dark => Self::dark(),
            ResolvedTheme::Light => Self::light(),
        }
    }

    /// Deep-space orbital telemetry dark palette (`深空星轨遥测`).
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: Color::hex(0x0B0F17),
            header_bg: Color::hex(0x0E131D),
            sidebar_bg: Color::hex(0x101521),
            surface: Color::hex(0x141A27),
            surface_elevated: Color::hex(0x1B2334),
            surface_sunken: Color::hex(0x0C111B),
            surface_hover: Color::hex(0x212B40),
            border: Color::hex(0x263146),
            border_subtle: Color::hex(0x1B2435),
            border_strong: Color::hex(0x3A4A68),
            text_primary: Color::hex(0xF1F5FA),
            text_secondary: Color::hex(0xA3B2C8),
            text_muted: Color::hex(0x6E7F99),

            prism_cyan: Color::hex(0x009FFA),
            prism_blue: Color::hex(0x3E60F8),
            prism_violet: Color::hex(0x8963EF),
            prism_pink: Color::hex(0xF58DCA),

            accent: Color::hex(0x4F8CFF),
            cache_read: Color::hex(0x22C55E),
            uncached_input: Color::hex(0x38BDF8),
            thinking: Color::hex(0xA78BFA),
            visible_output: Color::hex(0xF59E0B),

            success: Color::hex(0x22C55E),
            warning: Color::hex(0xF59E0B),
            danger: Color::hex(0xF43F5E),
            info: Color::hex(0x38BDF8),

            heatmap: [
                Color::hex(0x1B2230),
                Color::hex(0x14432A),
                Color::hex(0x176D3C),
                Color::hex(0x1FA054),
                Color::hex(0x34D399),
            ],
            health_idle: Color::hex(0x202736),
            health_ok: Color::hex(0x22C55E),
            health_degraded: Color::hex(0xF59E0B),
            health_err: Color::hex(0xF43F5E),
            grid_line: Color::hex(0x242D3E),
            tooltip_bg: Color::hex(0x0A0E16).alpha(0.96),
            tooltip_border: Color::hex(0x334155),
            tooltip_text: Color::hex(0xF8FAFC),
            tooltip_muted: Color::hex(0x94A3B8),
        }
    }

    /// Porcelain laboratory light palette (`瓷白实验室`).
    pub fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: Color::hex(0xF4F7FB),
            header_bg: Color::hex(0xFAFBFD),
            sidebar_bg: Color::hex(0xFFFFFF),
            surface: Color::hex(0xFFFFFF),
            surface_elevated: Color::hex(0xEDF2F8),
            surface_sunken: Color::hex(0xE8EEF6),
            surface_hover: Color::hex(0xE5ECF6),
            border: Color::hex(0xD9E2EE),
            border_subtle: Color::hex(0xE7EDF5),
            border_strong: Color::hex(0xB4C2D6),
            text_primary: Color::hex(0x0F172A),
            text_secondary: Color::hex(0x475569),
            text_muted: Color::hex(0x758399),

            prism_cyan: Color::hex(0x009FFA),
            prism_blue: Color::hex(0x3E60F8),
            prism_violet: Color::hex(0x8963EF),
            prism_pink: Color::hex(0xF58DCA),

            accent: Color::hex(0x2563EB),
            cache_read: Color::hex(0x16A34A),
            uncached_input: Color::hex(0x0284C7),
            thinking: Color::hex(0x7C3AED),
            visible_output: Color::hex(0xD97706),

            success: Color::hex(0x16A34A),
            warning: Color::hex(0xD97706),
            danger: Color::hex(0xDC2626),
            info: Color::hex(0x0284C7),

            heatmap: [
                Color::hex(0xEAEEF4),
                Color::hex(0xBBF7D0),
                Color::hex(0x6EE7B7),
                Color::hex(0x22C55E),
                Color::hex(0x15803D),
            ],
            health_idle: Color::hex(0xE5E9F0),
            health_ok: Color::hex(0x16A34A),
            health_degraded: Color::hex(0xD97706),
            health_err: Color::hex(0xDC2626),
            grid_line: Color::hex(0xE6ECF4),
            tooltip_bg: Color::hex(0x0F172A).alpha(0.95),
            tooltip_border: Color::hex(0x334155),
            tooltip_text: Color::hex(0xF8FAFC),
            tooltip_muted: Color::hex(0xCBD5E1),
        }
    }

    /// Returns the 4-stop orbital prism palette (`cyan -> blue -> violet -> pink`).
    pub fn prism_stops(&self) -> [Color; 4] {
        [
            self.prism_cyan,
            self.prism_blue,
            self.prism_violet,
            self.prism_pink,
        ]
    }

    /// Distinguishable series palette for model distribution cards.
    pub fn model_color(&self, index: usize) -> Color {
        const DARK_COLORS: [u32; 8] = [
            0x4F8CFF, 0x22C55E, 0xA78BFA, 0xF59E0B, 0x38BDF8, 0xFB7185, 0x2DD4BF, 0xC084FC,
        ];
        const LIGHT_COLORS: [u32; 8] = [
            0x2563EB, 0x16A34A, 0x7C3AED, 0xD97706, 0x0284C7, 0xE11D48, 0x0D9488, 0x9333EA,
        ];
        let hex = if self.is_dark {
            DARK_COLORS[index % DARK_COLORS.len()]
        } else {
            LIGHT_COLORS[index % LIGHT_COLORS.len()]
        };
        Color::hex(hex)
    }

    pub fn cache_rate_color(&self, rate: Option<f64>) -> Color {
        match rate {
            None => self.text_muted,
            Some(r) if r >= 0.70 => self.success,
            Some(r) if r >= 0.35 => self.warning,
            Some(_) => self.danger,
        }
    }
}

pub fn anomaly_tone(kind: CacheAnomalyKind) -> Tone {
    match kind {
        CacheAnomalyKind::Cleared => Tone::Danger,
        CacheAnomalyKind::Dropped => Tone::Warning,
        CacheAnomalyKind::Missed => Tone::Warning,
    }
}

pub fn routing_tone(status: RoutingStatus) -> Tone {
    match status {
        RoutingStatus::Matched => Tone::Success,
        RoutingStatus::Variant => Tone::Accent,
        RoutingStatus::Mismatch => Tone::Danger,
    }
}

/// Maps persisted [`ThemeMode`] user preference to `cpui`'s [`Appearance`] mode.
pub fn appearance_for_mode(mode: ThemeMode) -> Appearance {
    match mode {
        ThemeMode::System => Appearance::System,
        ThemeMode::Light => Appearance::Light,
        ThemeMode::Dark => Appearance::Dark,
    }
}

/// Constructs the customized `cpui::Theme` matching Token Trace's developer product design.
pub fn build_cpui_theme(resolved: ResolvedTheme) -> Theme {
    let p = TokenPalette::for_resolved(resolved);
    match resolved {
        ResolvedTheme::Dark => Theme {
            background: p.window_bg,
            foreground: p.text_primary,
            surface: p.surface,
            muted: p.surface_elevated,
            muted_foreground: p.text_secondary,
            border: p.border,
            border_strong: p.border_strong,
            accent: p.accent,
            accent_hover: Color::hex(0x6BA0FF),
            accent_active: Color::hex(0x3B78F0),
            accent_foreground: Color::hex(0xFFFFFF),
            secondary: p.surface_hover,
            secondary_foreground: p.text_primary,
            danger: p.danger,
            danger_hover: Color::hex(0xFB7185),
            danger_active: Color::hex(0xE11D48),
            danger_foreground: Color::hex(0xFFFFFF),
            success: p.success,
            success_foreground: Color::hex(0x052E16),
            warning: p.warning,
            warning_foreground: Color::hex(0x451A03),
            ring: p.accent.alpha(0.40),
            shadow: Color::hex(0x000000).alpha(0.38),
            scrim: Color::hex(0x000000).alpha(0.56),
            tooltip: p.tooltip_bg,
            tooltip_foreground: p.tooltip_text,
            selection: p.accent.alpha(0.30),
            font_size: 13.0,
            font_size_sm: 11.5,
            font_size_heading: 15.0,
            font_size_title: 18.0,
            radius_sm: 4.0,
            radius: 7.0,
            radius_lg: 10.0,
            control_height_sm: 26.0,
            control_height: 30.0,
            control_height_lg: 36.0,
            row_height: 36.0,
            spacing: 8.0,
            ..Theme::dark()
        },
        ResolvedTheme::Light => Theme {
            background: p.window_bg,
            foreground: p.text_primary,
            surface: p.surface,
            muted: p.surface_elevated,
            muted_foreground: p.text_secondary,
            border: p.border,
            border_strong: p.border_strong,
            accent: p.accent,
            accent_hover: Color::hex(0x1D4ED8),
            accent_active: Color::hex(0x1E40AF),
            accent_foreground: Color::hex(0xFFFFFF),
            secondary: p.surface_hover,
            secondary_foreground: p.text_primary,
            danger: p.danger,
            danger_hover: Color::hex(0xB91C1C),
            danger_active: Color::hex(0x991B1B),
            danger_foreground: Color::hex(0xFFFFFF),
            success: p.success,
            success_foreground: Color::hex(0x052E16),
            warning: p.warning,
            warning_foreground: Color::hex(0x451A03),
            ring: p.accent.alpha(0.26),
            shadow: Color::hex(0x0F172A).alpha(0.08),
            scrim: Color::hex(0x0F172A).alpha(0.34),
            tooltip: p.tooltip_bg,
            tooltip_foreground: p.tooltip_text,
            selection: p.accent.alpha(0.20),
            font_size: 13.0,
            font_size_sm: 11.5,
            font_size_heading: 15.0,
            font_size_title: 18.0,
            radius_sm: 4.0,
            radius: 7.0,
            radius_lg: 10.0,
            control_height_sm: 26.0,
            control_height: 30.0,
            control_height_lg: 36.0,
            row_height: 36.0,
            spacing: 8.0,
            ..Theme::light()
        },
    }
}

/// Builds the cross-platform Chinese-first desktop `FontSet` covering macOS, Windows, and Linux
/// UI + slashed-zero tabular monospace font stacks.
pub fn build_app_fonts() -> FontSet {
    let mut fonts = FontSet::default();
    fonts.cjk_language = Some("zh-CN".into());
    fonts.ui = vec![
        // macOS native Latin + Simplified Chinese
        FontSpec::Name("SF Pro Text".into()),
        FontSpec::Name("PingFang SC".into()),
        // Windows native Latin + Simplified Chinese
        FontSpec::Name("Segoe UI Variable Text".into()),
        FontSpec::Name("Segoe UI".into()),
        FontSpec::Name("Microsoft YaHei UI".into()),
        FontSpec::Name("Microsoft YaHei".into()),
        // Linux native Latin + Simplified Chinese
        FontSpec::Name("Inter".into()),
        FontSpec::Name("Noto Sans CJK SC".into()),
        FontSpec::Name("Source Han Sans SC".into()),
    ];
    fonts.mono = vec![
        // Cross-platform tabular coding fonts + OS-native fallbacks + CJK fallback
        FontSpec::Name("JetBrains Mono".into()),
        FontSpec::Name("SF Mono".into()),
        FontSpec::Name("Menlo".into()),
        FontSpec::Name("Cascadia Mono".into()),
        FontSpec::Name("Consolas".into()),
        FontSpec::Name("DejaVu Sans Mono".into()),
        FontSpec::Name("PingFang SC".into()),
        FontSpec::Name("Microsoft YaHei UI".into()),
        FontSpec::Name("Noto Sans CJK SC".into()),
    ];
    fonts.features.mono = vec![FontFeature::on(*b"zero")];
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpui_theme_background_matches_palette_window_bg_and_surface_layers_are_distinct() {
        for resolved in [ResolvedTheme::Light, ResolvedTheme::Dark] {
            let p = TokenPalette::for_resolved(resolved);
            let t = build_cpui_theme(resolved);
            assert_eq!(t.background, p.window_bg);
            assert_eq!(t.surface, p.surface);
            assert_eq!(t.muted, p.surface_elevated);
            assert_eq!(t.border_strong, p.border_strong);
            assert_ne!(p.window_bg, p.surface);
            assert_ne!(p.surface, p.surface_elevated);
            assert_ne!(p.surface, p.surface_sunken);
            assert_ne!(p.surface, p.surface_hover);
            assert_ne!(p.border_strong, p.border_subtle);
            assert_eq!(p.prism_cyan, Color::hex(0x009FFA));
            assert_eq!(p.prism_blue, Color::hex(0x3E60F8));
            assert_eq!(p.prism_violet, Color::hex(0x8963EF));
            assert_eq!(p.prism_pink, Color::hex(0xF58DCA));
            assert_eq!(p.prism_stops().len(), 4);
        }
    }

    #[test]
    fn build_app_fonts_registers_macos_windows_and_linux_ui_and_mono_stacks() {
        let fonts = build_app_fonts();
        assert_eq!(fonts.cjk_language.as_deref(), Some("zh-CN"));

        fn font_names(specs: &[FontSpec]) -> Vec<&str> {
            specs
                .iter()
                .filter_map(|s| match s {
                    FontSpec::Name(name) => Some(name.as_str()),
                    _ => None,
                })
                .collect()
        }

        let ui_names = font_names(&fonts.ui);
        for required_ui in [
            "SF Pro Text",
            "PingFang SC",
            "Segoe UI Variable Text",
            "Microsoft YaHei UI",
            "Inter",
            "Noto Sans CJK SC",
        ] {
            assert!(
                ui_names.contains(&required_ui),
                "missing required UI font {required_ui} in {ui_names:?}"
            );
        }

        let mono_names = font_names(&fonts.mono);
        for required_mono in [
            "JetBrains Mono",
            "SF Mono",
            "Menlo",
            "Cascadia Mono",
            "Consolas",
            "DejaVu Sans Mono",
        ] {
            assert!(
                mono_names.contains(&required_mono),
                "missing required mono font {required_mono} in {mono_names:?}"
            );
        }

        assert!(fonts.features.mono.contains(&FontFeature::on(*b"zero")));
    }
}
