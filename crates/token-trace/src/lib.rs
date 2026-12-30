//! Native `cpui 0.4.3` desktop interface and local telemetry verification for Token Trace.

pub mod app;
pub mod charts;
pub mod cli;
pub mod components;
pub mod desktop_install;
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
pub mod update_dialog;
pub mod updater;
pub mod verify_local;
pub mod win_console;
#[cfg(test)]
#[path = "../win_res.rs"]
pub(crate) mod win_res;

pub use cli::{
    CliAction, CliParseError, format_help_text, format_version_line, has_cli_invocation_args,
    is_macos_launchservices_arg, parse_cli_args,
};
pub use components::{
    COMMAND_PALETTE_DIALOG_ID, CommandPalette, CommandPaletteState, MetricPill, MetricPillExt,
    MicroBar, MicroBarExt, MicroBarSegment, PaletteAction, PaletteCommand, SectionHeader,
    ShortcutPill, ShortcutPillExt, Sparkline, SparklineExt, SparklinePreview, SparklineValueKind,
    StatusCapsule, StatusCapsuleExt, TelemetrySurface, TimingPhaseKind, TimingWaterfall,
    TimingWaterfallExt, TimingWaterfallModel, TimingWaterfallSegment, TokenUiExt,
    compute_timing_waterfall, format_local_slice_window, format_platform_shortcut_for,
    format_shortcut_label, format_sparkline_value, format_timing_waterfall_tooltip,
    hovered_sparkline_bucket, render_command_palette, sparkline_bucket_at_x,
    sparkline_bucket_preview, timing_waterfall_segment_at_x,
};
pub use desktop_install::{
    InstallOptions, InstallOutcome, InstallPaths, UninstallOutcome,
    canonical_installed_desktop_path, cleanup_current_exe_old, cleanup_old_executable_for,
    find_enclosing_app_bundle, install_desktop_app, install_linux_with_paths,
    install_macos_with_paths, install_with_paths, is_directory_writable,
    is_ephemeral_or_readonly_exe_location, is_npx_cache_path, npm_package_for_target,
    old_executable_path, platform_npm_package, probe_directory_writable,
    render_linux_desktop_entry, requires_desktop_install_fallback, uninstall_desktop_app,
    uninstall_linux_with_paths, uninstall_macos_with_paths, uninstall_with_paths,
};
#[cfg(windows)]
pub use desktop_install::{install_windows_with_paths, uninstall_windows_with_paths};
pub use icon::{brand_icon_bitmap, icon_png_bytes, window_icon_bitmap};
pub use state::{ActiveTab, ChartMetric, SidebarNav, TableDensity, TokenTraceApp};
pub use theme::{TokenPalette, appearance_for_mode, build_app_fonts, build_cpui_theme};
pub use updater::{
    AUTO_UPDATE_COOLDOWN_MS, ApplyUpdateOutcome, MAX_EXTRACTED_BYTES, MAX_TARBALL_BYTES,
    MIRROR_REGISTRY_BASE, PRIMARY_REGISTRY_BASE, ProcessLauncher, RegistrySource, RelaunchTarget,
    ReleaseInfo, StagedUpdatePayload, SystemProcessLauncher, UpdateApplyContext,
    UpdateCheckOutcome, UpdateEvent, UpdateUiState, UpdaterConfig, UpdaterController,
    UpdaterEndpoints, UpdaterPlatform, apply_staged_update, build_update_agent,
    check_for_update_default, check_for_update_with, download_and_verify_release,
    download_verify_and_apply_release, extract_verified_tgz_to_staging, parse_sha512_integrity,
    should_run_auto_update_check, verify_tgz_sha512,
};
pub use verify_local::{
    RootColdDbSnapshot, run_verify_local, snapshot_cold_sidecars, verify_zero_sidecars_created,
};
pub use win_console::attach_parent_console_for_cli;
