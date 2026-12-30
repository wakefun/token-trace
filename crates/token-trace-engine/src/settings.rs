use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use token_trace_core::{TimeRangePreset, UnitMode};

pub const SETTINGS_FILENAME: &str = "settings.json";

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
}
