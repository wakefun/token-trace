//! Persistent incremental disk index cache, parallel scan coordinator, and hybrid live watcher.

pub mod cache;
pub mod coordinator;
pub mod settings;
pub mod watcher;

pub use cache::{
    CACHE_MAGIC, CACHE_SCHEMA_VERSION, CachedSourceEntry, DiskIndexCache, INDEX_CACHE_FILENAME,
};
pub use coordinator::{EngineProgress, IndexPhase, ScanConfig, ScanCoordinator};
pub use settings::{
    ActiveTab, AppSettings, ResolvedTheme, SETTINGS_FILENAME, ThemeMode, default_app_data_dir,
    load_default_settings, load_settings_from, save_default_settings, save_settings_to,
    settings_file_path,
};
pub use watcher::{
    EngineCommand, EngineEvent, EngineHandle, is_mutating_watch_event_kind,
    is_relevant_notify_event, is_relevant_watch_path,
};
