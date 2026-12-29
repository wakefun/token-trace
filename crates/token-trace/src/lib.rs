//! Native `cpui 0.4.3` desktop interface and local telemetry verification for Token Trace.

pub mod app;
pub mod charts;
pub mod detail_sheet;
pub mod empty_states;
pub mod icon;
pub mod overview;
pub mod requests;
pub mod settings_sheet;
pub mod sidebar;
pub mod state;
pub mod theme;
pub mod topbar;
pub mod verify_local;

pub use icon::{brand_icon_bitmap, window_icon_bitmap};
pub use state::{ActiveTab, ChartMetric, SidebarNav, TokenTraceApp};
pub use theme::{TokenPalette, appearance_for_mode, build_app_fonts, build_cpui_theme};
pub use verify_local::{
    RootColdDbSnapshot, run_verify_local, snapshot_cold_sidecars, verify_zero_sidecars_created,
};
