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
    ActiveTab, AppSettings, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MAX_REQUEST_COL_WIDTH,
    MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, MIN_REQUEST_COL_WIDTH, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH, ResolvedTheme, SETTINGS_FILENAME, TableDensity, ThemeMode,
    default_app_data_dir, load_default_settings, load_settings_from, sanitize_request_column_width,
    sanitize_window_size, save_default_settings, save_settings_to, settings_file_path,
};
pub use watcher::{
    EngineCommand, EngineEvent, EngineHandle, is_mutating_watch_event_kind,
    is_relevant_notify_event, is_relevant_watch_path,
};
