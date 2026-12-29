use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use token_trace_core::{TimeRangePreset, UnitMode};

pub const SETTINGS_FILENAME: &str = "settings.json";

/// Desktop UI color palette preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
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
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            unit_mode: UnitMode::Km,
            custom_scan_paths: Vec::new(),
            default_time_range: TimeRangePreset::Last7d,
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
    fn settings_round_trip_persists_theme_units_and_custom_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file_path(dir.path());
        let s = AppSettings {
            theme: ThemeMode::Light,
            unit_mode: UnitMode::WanYi,
            custom_scan_paths: vec![PathBuf::from(r"D:\custom\antigravity")],
            default_time_range: TimeRangePreset::Last30d,
        };
        save_settings_to(&path, &s).unwrap();
        let loaded = load_settings_from(&path);
        assert_eq!(loaded, s);
    }
}
