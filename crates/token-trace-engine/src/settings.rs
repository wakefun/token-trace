use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use token_trace_core::{TimeRangePreset, UnitMode};

pub const SETTINGS_FILENAME: &str = "settings.json";
pub const DEFAULT_WINDOW_WIDTH: u32 = 1540;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 920;
pub const MIN_WINDOW_WIDTH: u32 = 1024;
pub const MIN_WINDOW_HEIGHT: u32 = 680;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
pub const MIN_REQUEST_COL_WIDTH: u16 = 48;
pub const MAX_REQUEST_COL_WIDTH: u16 = 1200;

/// Concrete light or dark UI palette resolved from [`ThemeMode`] and host OS appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResolvedTheme {
    #[default]
    Light,
    Dark,
}

impl ResolvedTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, ResolvedTheme::Dark)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            ResolvedTheme::Light => "浅色",
            ResolvedTheme::Dark => "深色",
        }
    }
}

/// Desktop UI color palette preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// Resolves this theme preference into a concrete [`ResolvedTheme`].
    ///
    /// When set to [`ThemeMode::System`] and host OS appearance is unavailable (`None`),
    /// deterministically falls back to [`ResolvedTheme::Light`].
    pub fn resolve(self, system_dark: Option<bool>) -> ResolvedTheme {
        match self {
            ThemeMode::Light => ResolvedTheme::Light,
            ThemeMode::Dark => ResolvedTheme::Dark,
            ThemeMode::System => match system_dark {
                Some(true) => ResolvedTheme::Dark,
                Some(false) | None => ResolvedTheme::Light,
            },
        }
    }

    /// Advances through the 3-mode cycle: `System -> Light -> Dark -> System`.
    pub fn cycled(self) -> Self {
        match self {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            ThemeMode::System => "跟随系统",
            ThemeMode::Light => "浅色",
            ThemeMode::Dark => "深色",
        }
    }
}

/// Active top-level workspace tab persisted across desktop launches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActiveTab {
    #[default]
    Overview,
    Requests,
}

/// Row vertical spacing density for the Request Trace virtualized list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TableDensity {
    #[default]
    Compact,
    Comfortable,
}

impl TableDensity {
    pub fn label_zh(self) -> &'static str {
        match self {
            TableDensity::Compact => "紧凑",
            TableDensity::Comfortable => "舒适",
        }
    }
}

/// Sanitizes a single Request Trace column width override into `[MIN_REQUEST_COL_WIDTH..=MAX_REQUEST_COL_WIDTH]`.
pub fn sanitize_request_column_width(px: u16) -> u16 {
    px.clamp(MIN_REQUEST_COL_WIDTH, MAX_REQUEST_COL_WIDTH)
}

fn deserialize_request_column_widths<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<Option<u16>>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(serde_json::Value::Array(items)) = value else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let width = match item {
            serde_json::Value::Null => None,
            serde_json::Value::Number(num) => {
                if let Some(u) = num.as_u64() {
                    let clamped = u.min(u64::from(MAX_REQUEST_COL_WIDTH)) as u16;
                    Some(sanitize_request_column_width(clamped))
                } else if let Some(i) = num.as_i64() {
                    if i < 0 {
                        None
                    } else {
                        let clamped = (i as u64).min(u64::from(MAX_REQUEST_COL_WIDTH)) as u16;
                        Some(sanitize_request_column_width(clamped))
                    }
                } else if let Some(f) = num.as_f64() {
                    if !f.is_finite() || f < 0.0 {
                        None
                    } else {
                        let rounded = f.round().clamp(
                            f64::from(MIN_REQUEST_COL_WIDTH),
                            f64::from(MAX_REQUEST_COL_WIDTH),
                        ) as u16;
                        Some(sanitize_request_column_width(rounded))
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        out.push(width);
    }
    if out.iter().all(Option::is_none) {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

/// Persisted user settings stored in `%LOCALAPPDATA%\token-trace\settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub unit_mode: UnitMode,
    pub custom_scan_paths: Vec<PathBuf>,
    pub default_time_range: TimeRangePreset,
    pub last_active_tab: ActiveTab,
    pub auto_check_updates: bool,
    pub last_update_check_ms: Option<i64>,
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub window_maximized: bool,
    pub sidebar_collapsed: bool,
    pub request_table_density: TableDensity,
    #[serde(default, deserialize_with = "deserialize_request_column_widths")]
    pub request_column_widths: Option<Vec<Option<u16>>>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            unit_mode: UnitMode::Km,
            custom_scan_paths: Vec::new(),
            default_time_range: TimeRangePreset::Last7d,
            last_active_tab: ActiveTab::Overview,
            auto_check_updates: true,
            last_update_check_ms: None,
            window_width: None,
            window_height: None,
            window_maximized: false,
            sidebar_collapsed: false,
            request_table_density: TableDensity::Compact,
            request_column_widths: None,
        }
    }
}

/// Sanitizes a logical window `(width, height)` pair into `[MIN_WINDOW_*..=MAX_WINDOW_*]`.
pub fn sanitize_window_size(width: u32, height: u32) -> (u32, u32) {
    (
        width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
        height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
    )
}

impl AppSettings {
    /// Resolves the effective logical window size from persisted settings, falling back to
    /// `DEFAULT_WINDOW_WIDTH × DEFAULT_WINDOW_HEIGHT` (`1540×920`) when omitted or zero,
    /// clamping within `[MIN_WINDOW_*..=MAX_WINDOW_*]`, and optionally clamping against an
    /// active monitor's logical `work_area` `(width, height)` without going below the minimum
    /// window size (`1024×680`).
    pub fn resolved_window_size(&self, work_area: Option<(f32, f32)>) -> (u32, u32) {
        let raw_w = self
            .window_width
            .filter(|&w| w > 0)
            .unwrap_or(DEFAULT_WINDOW_WIDTH);
        let raw_h = self
            .window_height
            .filter(|&h| h > 0)
            .unwrap_or(DEFAULT_WINDOW_HEIGHT);
        let (mut w, mut h) = sanitize_window_size(raw_w, raw_h);
        if let Some((area_w, area_h)) = work_area {
            if area_w.is_finite() && area_w > 0.0 {
                let max_w = (area_w.floor() as u32).max(MIN_WINDOW_WIDTH);
                w = w.min(max_w);
            }
            if area_h.is_finite() && area_h > 0.0 {
                let max_h = (area_h.floor() as u32).max(MIN_WINDOW_HEIGHT);
                h = h.min(max_h);
            }
        }
        (w, h)
    }

    /// Resolves persisted Request Trace column width overrides into a `col_count`-length `Vec<f32>`
    /// where non-customized columns hold the `-1.0` default sentinel and customized columns are
    /// clamped within `[MIN_REQUEST_COL_WIDTH..=MAX_REQUEST_COL_WIDTH]`.
    pub fn resolved_request_column_widths(&self, col_count: usize) -> Vec<f32> {
        let mut widths = vec![-1.0_f32; col_count];
        if let Some(saved) = &self.request_column_widths {
            for (dst, src) in widths.iter_mut().zip(saved.iter()) {
                if let Some(px) = src {
                    *dst = f32::from(sanitize_request_column_width(*px));
                }
            }
        }
        widths
    }

    /// Encodes live table column widths (`-1.0` sentinel for default columns, `>= 0.0` for custom
    /// widths) into `request_column_widths`, collapsing all-default states back to `None`.
    /// Returns `true` if `request_column_widths` actually changed.
    pub fn update_request_column_widths(&mut self, live_widths: &[f32]) -> bool {
        let encoded: Vec<Option<u16>> = live_widths
            .iter()
            .map(|&w| {
                if w.is_finite() && w >= 0.0 {
                    let rounded = w.round().clamp(
                        f32::from(MIN_REQUEST_COL_WIDTH),
                        f32::from(MAX_REQUEST_COL_WIDTH),
                    ) as u16;
                    Some(sanitize_request_column_width(rounded))
                } else {
                    None
                }
            })
            .collect();
        let next = if encoded.iter().all(Option::is_none) {
            None
        } else {
            Some(encoded)
        };
        if self.request_column_widths != next {
            self.request_column_widths = next;
            true
        } else {
            false
        }
    }
}

/// Returns the OS-appropriate local app data/cache directory for Token Trace (`%LOCALAPPDATA%\token-trace`).
pub fn default_app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("token-trace");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("token-trace");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
            return PathBuf::from(xdg).join("token-trace");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache").join("token-trace");
        }
    }
    std::env::temp_dir().join("token-trace")
}

pub fn settings_file_path(dir: &Path) -> PathBuf {
    dir.join(SETTINGS_FILENAME)
}

/// Loads persisted `AppSettings` from `path`, returning defaults if missing or invalid.
pub fn load_settings_from(path: &Path) -> AppSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return AppSettings::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Saves `AppSettings` atomically via `.tmp` write and rename.
pub fn save_settings_to(path: &Path, settings: &AppSettings) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, json)?;
    atomic_replace_file(&tmp, path)
}

pub fn load_default_settings() -> AppSettings {
    load_settings_from(&settings_file_path(&default_app_data_dir()))
}

pub fn save_default_settings(settings: &AppSettings) -> io::Result<()> {
    save_settings_to(&settings_file_path(&default_app_data_dir()), settings)
}

/// Replaces `dst` with `tmp` safely across Windows and Unix.
pub(crate) fn atomic_replace_file(tmp: &Path, dst: &Path) -> io::Result<()> {
    match std::fs::rename(tmp, dst) {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            {
                if dst.exists() {
                    let _ = std::fs::remove_file(dst);
                    if std::fs::rename(tmp, dst).is_ok() {
                        return Ok(());
                    }
                }
            }
            let _ = std::fs::remove_file(tmp);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_follow_system_theme() {
        assert_eq!(ThemeMode::default(), ThemeMode::System);
        let defaults = AppSettings::default();
        assert_eq!(defaults.theme, ThemeMode::System);
        assert_eq!(defaults.last_active_tab, ActiveTab::Overview);
        assert!(defaults.auto_check_updates);
        assert_eq!(defaults.last_update_check_ms, None);
        assert_eq!(defaults.window_width, None);
        assert_eq!(defaults.window_height, None);
        assert!(!defaults.window_maximized);
        assert!(!defaults.sidebar_collapsed);
        assert_eq!(defaults.request_table_density, TableDensity::Compact);
        assert_eq!(defaults.request_column_widths, None);
        assert_eq!(defaults.resolved_request_column_widths(10), vec![-1.0; 10]);
        assert_eq!(TableDensity::Compact.label_zh(), "紧凑");
        assert_eq!(TableDensity::Comfortable.label_zh(), "舒适");
        assert_eq!(
            defaults.resolved_window_size(None),
            (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
        );
        assert_eq!(ResolvedTheme::default(), ResolvedTheme::Light);
        assert!(!ResolvedTheme::Light.is_dark());
        assert!(ResolvedTheme::Dark.is_dark());
    }

    #[test]
    fn theme_mode_resolve_handles_known_and_unknown_os_appearance() {
        // System mode deterministically falls back to Light when OS appearance is undetectable
        assert_eq!(ThemeMode::System.resolve(None), ResolvedTheme::Light);
        assert_eq!(ThemeMode::System.resolve(Some(false)), ResolvedTheme::Light);
        assert_eq!(ThemeMode::System.resolve(Some(true)), ResolvedTheme::Dark);

        // Explicit Light and Dark ignore OS appearance
        assert_eq!(ThemeMode::Light.resolve(None), ResolvedTheme::Light);
        assert_eq!(ThemeMode::Light.resolve(Some(false)), ResolvedTheme::Light);
        assert_eq!(ThemeMode::Light.resolve(Some(true)), ResolvedTheme::Light);

        assert_eq!(ThemeMode::Dark.resolve(None), ResolvedTheme::Dark);
        assert_eq!(ThemeMode::Dark.resolve(Some(false)), ResolvedTheme::Dark);
        assert_eq!(ThemeMode::Dark.resolve(Some(true)), ResolvedTheme::Dark);
    }

    #[test]
    fn theme_mode_cycles_across_all_three_modes_with_zh_labels() {
        assert_eq!(ThemeMode::System.cycled(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.cycled(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.cycled(), ThemeMode::System);

        assert_eq!(ThemeMode::System.label_zh(), "跟随系统");
        assert_eq!(ThemeMode::Light.label_zh(), "浅色");
        assert_eq!(ThemeMode::Dark.label_zh(), "深色");
        assert_eq!(ResolvedTheme::Light.label_zh(), "浅色");
        assert_eq!(ResolvedTheme::Dark.label_zh(), "深色");
    }

    #[test]
    fn settings_round_trip_persists_theme_units_and_custom_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file_path(dir.path());
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            for tab in [ActiveTab::Overview, ActiveTab::Requests] {
                let s = AppSettings {
                    theme: mode,
                    unit_mode: UnitMode::WanYi,
                    custom_scan_paths: vec![PathBuf::from(r"D:\custom\antigravity")],
                    default_time_range: TimeRangePreset::Last30d,
                    last_active_tab: tab,
                    auto_check_updates: false,
                    last_update_check_ms: Some(1_765_000_000_000),
                    window_width: Some(1680),
                    window_height: Some(980),
                    window_maximized: true,
                    sidebar_collapsed: true,
                    request_table_density: TableDensity::Comfortable,
                    request_column_widths: Some(vec![
                        None,
                        None,
                        Some(260),
                        None,
                        Some(172),
                        None,
                        None,
                        None,
                        None,
                        None,
                    ]),
                };
                save_settings_to(&path, &s).unwrap();
                let loaded = load_settings_from(&path);
                assert_eq!(loaded, s);
            }
        }
    }

    #[test]
    fn settings_json_backward_compatible_deserialization_and_fallbacks() {
        let dir = tempfile::tempdir().unwrap();

        // Missing file defaults to System + auto_check_updates=true + last_update_check_ms=None
        let missing = dir.path().join("missing.json");
        let loaded_missing = load_settings_from(&missing);
        assert_eq!(loaded_missing.theme, ThemeMode::System);
        assert!(loaded_missing.auto_check_updates);
        assert_eq!(loaded_missing.last_update_check_ms, None);

        // Invalid JSON defaults cleanly
        let invalid = dir.path().join("invalid.json");
        std::fs::write(&invalid, "{not valid json").unwrap();
        let loaded_invalid = load_settings_from(&invalid);
        assert_eq!(loaded_invalid.theme, ThemeMode::System);
        assert!(loaded_invalid.auto_check_updates);
        assert_eq!(loaded_invalid.last_update_check_ms, None);

        // Legacy settings.json omitting update fields defaults to auto_check_updates=true & None
        let legacy = dir.path().join("legacy.json");
        std::fs::write(
            &legacy,
            r#"{
                "theme": "Dark",
                "unit_mode": "WanYi",
                "custom_scan_paths": ["D:\\logs"],
                "default_time_range": "Last30d"
            }"#,
        )
        .unwrap();
        let loaded_legacy = load_settings_from(&legacy);
        assert_eq!(loaded_legacy.theme, ThemeMode::Dark);
        assert_eq!(loaded_legacy.unit_mode, UnitMode::WanYi);
        assert_eq!(
            loaded_legacy.custom_scan_paths,
            vec![PathBuf::from(r"D:\logs")]
        );
        assert_eq!(loaded_legacy.default_time_range, TimeRangePreset::Last30d);
        assert_eq!(loaded_legacy.last_active_tab, ActiveTab::Overview);
        assert!(loaded_legacy.auto_check_updates);
        assert_eq!(loaded_legacy.last_update_check_ms, None);
        assert_eq!(loaded_legacy.window_width, None);
        assert_eq!(loaded_legacy.window_height, None);
        assert!(!loaded_legacy.window_maximized);
        assert!(!loaded_legacy.sidebar_collapsed);
        assert_eq!(loaded_legacy.request_table_density, TableDensity::Compact);
        assert_eq!(loaded_legacy.request_column_widths, None);
        assert_eq!(loaded_legacy.resolved_window_size(None), (1540, 920));

        // Persisted `"last_active_tab": "Requests"` restores cleanly
        let requests_tab = dir.path().join("requests_tab.json");
        std::fs::write(&requests_tab, r#"{"last_active_tab":"Requests"}"#).unwrap();
        let loaded_req_tab = load_settings_from(&requests_tab);
        assert_eq!(loaded_req_tab.last_active_tab, ActiveTab::Requests);
        assert_eq!(loaded_req_tab.theme, ThemeMode::System);

        // JSON omitting `theme` defaults to System via `#[serde(default)]`
        let omitted = dir.path().join("omitted.json");
        std::fs::write(&omitted, r#"{"unit_mode":"WanYi"}"#).unwrap();
        let loaded_omitted = load_settings_from(&omitted);
        assert_eq!(loaded_omitted.theme, ThemeMode::System);
        assert_eq!(loaded_omitted.unit_mode, UnitMode::WanYi);
        assert!(loaded_omitted.auto_check_updates);
        assert_eq!(loaded_omitted.last_update_check_ms, None);

        // Existing persisted values `"System"`, `"Light"`, and `"Dark"` deserialize cleanly
        for (raw, expected) in [
            ("System", ThemeMode::System),
            ("Light", ThemeMode::Light),
            ("Dark", ThemeMode::Dark),
        ] {
            let p = dir.path().join(format!("{raw}.json"));
            std::fs::write(&p, format!(r#"{{"theme":"{raw}"}}"#)).unwrap();
            assert_eq!(load_settings_from(&p).theme, expected);
        }
    }

    #[test]
    fn resolved_window_size_sanitizes_bounds_and_clamps_to_work_area() {
        // Default / missing / zero values fall back to 1540x920
        assert_eq!(
            AppSettings::default().resolved_window_size(None),
            (1540, 920)
        );
        let zeros = AppSettings {
            window_width: Some(0),
            window_height: Some(0),
            ..Default::default()
        };
        assert_eq!(zeros.resolved_window_size(None), (1540, 920));

        // Undersized values clamp up to minimum 1024x680
        let tiny = AppSettings {
            window_width: Some(320),
            window_height: Some(200),
            ..Default::default()
        };
        assert_eq!(tiny.resolved_window_size(None), (1024, 680));

        // Oversized values clamp down to 7680x4320 without monitor info
        let huge = AppSettings {
            window_width: Some(20_000),
            window_height: Some(12_000),
            ..Default::default()
        };
        assert_eq!(huge.resolved_window_size(None), (7680, 4320));

        // Small laptop display work area (1440x860) clamps default 1540x920 safely
        assert_eq!(
            AppSettings::default().resolved_window_size(Some((1440.0, 860.0))),
            (1440, 860)
        );

        // Large external display (2560x1400) preserves saved 1680x960
        let saved = AppSettings {
            window_width: Some(1680),
            window_height: Some(960),
            ..Default::default()
        };
        assert_eq!(
            saved.resolved_window_size(Some((2560.0, 1400.0))),
            (1680, 960)
        );

        // Work area smaller than minimum window size never clamps below 1024x680
        assert_eq!(
            saved.resolved_window_size(Some((800.0, 600.0))),
            (1024, 680)
        );

        // Non-finite or non-positive work area values are ignored safely
        assert_eq!(
            saved.resolved_window_size(Some((f32::NAN, -100.0))),
            (1680, 960)
        );
    }

    #[test]
    fn request_table_density_and_column_widths_sanitize_clamping_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();

        // Corrupt / out-of-range / floating / negative column widths deserialize safely without
        // dropping sibling settings fields.
        let extreme = dir.path().join("extreme_widths.json");
        std::fs::write(
            &extreme,
            r#"{
                "theme": "Dark",
                "request_table_density": "Comfortable",
                "request_column_widths": [0, 12, 264.6, -1, null, 99999, "bad"]
            }"#,
        )
        .unwrap();
        let loaded = load_settings_from(&extreme);
        assert_eq!(loaded.theme, ThemeMode::Dark);
        assert_eq!(loaded.request_table_density, TableDensity::Comfortable);
        assert_eq!(
            loaded.request_column_widths,
            Some(vec![
                Some(MIN_REQUEST_COL_WIDTH),
                Some(MIN_REQUEST_COL_WIDTH),
                Some(265),
                None,
                None,
                Some(MAX_REQUEST_COL_WIDTH),
                None,
            ])
        );
        let resolved = loaded.resolved_request_column_widths(10);
        assert_eq!(
            resolved,
            vec![
                48.0, 48.0, 265.0, -1.0, -1.0, 1200.0, -1.0, -1.0, -1.0, -1.0
            ]
        );

        // All-null or empty arrays collapse cleanly back to None.
        let all_null = dir.path().join("all_null.json");
        std::fs::write(
            &all_null,
            r#"{"theme":"Light","request_column_widths":[null,-1,null]}"#,
        )
        .unwrap();
        let loaded_null = load_settings_from(&all_null);
        assert_eq!(loaded_null.theme, ThemeMode::Light);
        assert_eq!(loaded_null.request_column_widths, None);

        // Non-array corrupted field preserves sibling fields and falls back to None.
        let malformed = dir.path().join("malformed_widths.json");
        std::fs::write(
            &malformed,
            r#"{"theme":"Dark","request_column_widths":"corrupted"}"#,
        )
        .unwrap();
        let loaded_malformed = load_settings_from(&malformed);
        assert_eq!(loaded_malformed.theme, ThemeMode::Dark);
        assert_eq!(loaded_malformed.request_column_widths, None);

        // Direct in-memory clamping + update_request_column_widths round-trip + clear to None.
        let mut s = AppSettings {
            request_column_widths: Some(vec![Some(10), Some(5000)]),
            ..Default::default()
        };
        assert_eq!(
            s.resolved_request_column_widths(4),
            vec![48.0, 1200.0, -1.0, -1.0]
        );

        let live = vec![-1.0, -1.0, 284.4, -1.0, 20.0, 2500.0];
        assert!(s.update_request_column_widths(&live));
        assert_eq!(
            s.request_column_widths,
            Some(vec![None, None, Some(284), None, Some(48), Some(1200)])
        );
        // Repeating the identical widths reports unchanged (no redundant disk write).
        assert!(!s.update_request_column_widths(&live));

        // Resetting all columns to -1.0 clears request_column_widths back to None.
        assert!(s.update_request_column_widths(&[-1.0; 10]));
        assert_eq!(s.request_column_widths, None);
        assert!(!s.update_request_column_widths(&[-1.0; 10]));
    }
}
