use cpui::{Appearance, Color, FontFeature, FontSet, FontSpec, Theme, Tone};
use token_trace_core::{CacheAnomalyKind, RoutingStatus};
use token_trace_engine::{ResolvedTheme, ThemeMode};

/// Cohesive, high-contrast color tokens for Token Trace across Dark and Light palettes.
#[derive(Debug, Clone, Copy)]
pub struct TokenPalette {
    pub is_dark: bool,
    pub window_bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,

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

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: Color::hex(0x0D1017),
            sidebar_bg: Color::hex(0x11151E),
            surface: Color::hex(0x151A24),
            surface_elevated: Color::hex(0x1C2331),
            border: Color::hex(0x262F40),
            border_subtle: Color::hex(0x1D2534),
            text_primary: Color::hex(0xEDF2F7),
            text_secondary: Color::hex(0xA6B3C6),
            text_muted: Color::hex(0x707E94),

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
            tooltip_bg: Color::hex(0x0B0F17).alpha(0.96),
            tooltip_border: Color::hex(0x334155),
            tooltip_text: Color::hex(0xF8FAFC),
            tooltip_muted: Color::hex(0x94A3B8),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: Color::hex(0xF5F7FA),
            sidebar_bg: Color::hex(0xFFFFFF),
            surface: Color::hex(0xFFFFFF),
            surface_elevated: Color::hex(0xEEF2F7),
            border: Color::hex(0xDFE5EE),
            border_subtle: Color::hex(0xE9EEF5),
            text_primary: Color::hex(0x111827),
            text_secondary: Color::hex(0x475569),
            text_muted: Color::hex(0x788496),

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
            border_strong: Color::hex(0x3B4760),
            accent: p.accent,
            accent_hover: Color::hex(0x6BA0FF),
            accent_active: Color::hex(0x3B78F0),
            accent_foreground: Color::hex(0xFFFFFF),
            secondary: Color::hex(0x21293A),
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
            border_strong: Color::hex(0xBCC6D6),
            accent: p.accent,
            accent_hover: Color::hex(0x1D4ED8),
            accent_active: Color::hex(0x1E40AF),
            accent_foreground: Color::hex(0xFFFFFF),
            secondary: Color::hex(0xE8EDF5),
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

/// Builds the Chinese-first Windows desktop `FontSet` with slashed-zero monospace figures.
pub fn build_app_fonts() -> FontSet {
    let mut fonts = FontSet::default();
    fonts.cjk_language = Some("zh-CN".into());
    fonts.ui = vec![
        FontSpec::Name("Segoe UI Variable Text".into()),
        FontSpec::Name("Segoe UI".into()),
        FontSpec::Name("Microsoft YaHei UI".into()),
        FontSpec::Name("Microsoft YaHei".into()),
    ];
    fonts.mono = vec![
        FontSpec::Name("JetBrains Mono".into()),
        FontSpec::Name("Cascadia Mono".into()),
        FontSpec::Name("Consolas".into()),
        FontSpec::Name("Microsoft YaHei UI".into()),
    ];
    fonts.features.mono = vec![FontFeature::on(*b"zero")];
    fonts
}
