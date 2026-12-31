use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, TimeZone, Utc};
use token_trace_core::{
    AnalyticsSnapshot, FilterState, HarnessId, RequestRecord, SortColumn, SortDirection, SortState,
    SubSource, TimeRangePreset, UnitMode, ViewSlice, evaluate_view_slice,
    evaluate_view_slice_with_tz, export_requests_csv, export_requests_json,
};
pub use token_trace_engine::{ActiveTab, TableDensity};
use token_trace_engine::{
    AppSettings, EngineEvent, EngineHandle, EngineProgress, IndexPhase, ScanConfig, ThemeMode,
    default_app_data_dir, load_default_settings, sanitize_window_size, save_settings_to,
    settings_file_path,
};

/// Debounce window before persisting window resize/maximize geometry to `settings.json`.
pub const WINDOW_GEOMETRY_PERSIST_DEBOUNCE: Duration = Duration::from_millis(250);

use crate::components::CommandPaletteState;
use crate::updater::{
    ReleaseInfo, UpdateCheckOutcome, UpdateEvent, UpdateUiState, UpdaterConfig, UpdaterController,
    should_run_auto_update_check,
};

/// Metric selected for the Overview Trend Chart and 371-Cell Activity Heatmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChartMetric {
    #[default]
    Tokens,
    Requests,
    Cost,
}

impl ChartMetric {
    pub fn label_zh(self) -> &'static str {
        match self {
            ChartMetric::Tokens => "Token",
            ChartMetric::Requests => "请求",
            ChartMetric::Cost => "费用",
        }
    }
}

/// Sidebar navigation selection mapped to `FilterState.harness` + `FilterState.sub_source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarNav {
    #[default]
    AllHarnesses,
    Harness(HarnessId),
    HarnessSubSource(HarnessId, SubSource),
}

/// Live watcher status displayed in the top bar status pill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchStatus {
    pub watching: bool,
    pub root_count: usize,
    pub message: String,
}

impl Default for WatchStatus {
    fn default() -> Self {
        Self {
            watching: false,
            root_count: 0,
            message: "初始化扫描中...".to_string(),
        }
    }
}

/// Inline status banner or toast feedback emitted by export/settings actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionNotice {
    pub is_error: bool,
    pub message: String,
}

/// Complete state of the Token Trace native desktop application.
pub struct TokenTraceApp {
    pub settings: AppSettings,
    pub settings_path: PathBuf,
    pub active_tab: ActiveTab,
    pub chart_metric: ChartMetric,
    pub filter: FilterState,
    pub sort: SortState,
    pub table_column_widths: Vec<f32>,
    pub active_column_resize: Option<(usize, f32, f32)>,
    pub scroll_to_selected: bool,

    pub snapshot: Arc<AnalyticsSnapshot>,
    pub view: ViewSlice,
    pub cached_model_options: Vec<(String, String)>,
    pub cached_project_options: Vec<(String, String)>,
    pub has_received_snapshot: bool,
    pub slice_dirty: bool,
    pub pending_theme_sync: bool,

    // Selection state anchored by stable `event_id` across live updates
    pub selected_row: Option<usize>,
    pub selected_event_id: Option<String>,
    pub detail_sheet_requested: bool,

    // Overview interactive UI state
    pub expanded_models: HashSet<String>,
    pub hovered_token_segment: Option<usize>,
    pub hovered_trend_idx: Option<usize>,
    pub hovered_heatmap_idx: Option<usize>,
    pub hovered_health_cell: Option<(usize, usize)>,
    pub hovered_project_bucket: Option<(usize, usize)>,

    // Settings sheet & catalog drawer draft state
    pub new_custom_path_input: String,
    pub harness_catalog_query: String,
    pub pending_notice: Option<ActionNotice>,

    // Engine lifecycle & live watch telemetry
    pub live_engine_enabled: bool,
    pub scan_config: ScanConfig,
    pub engine: Option<EngineHandle>,
    pub indexing_progress: Option<EngineProgress>,
    pub foreground_rebuild_in_flight: bool,
    pub watch_status: WatchStatus,
    pub last_engine_error: Option<String>,

    // Optional fixed clock used in deterministic headless tests
    pub fixed_now_ms: Option<i64>,

    // In-app auto-update worker, UI state machine & restart lifecycle
    pub updater: UpdaterController,
    pub update_state: UpdateUiState,
    pub auto_update_startup_checked: bool,
    pub restart_requested: bool,
    pub quit_on_restart: bool,

    // Track whether shortcuts or buttons requested focus/modal open on next pass
    pub pending_open_dialog: Option<&'static str>,
    pub pending_close_dialog: Option<&'static str>,
    pub command_palette: CommandPaletteState,

    // Window geometry work-area clamp + debounced on-change persistence
    pub initial_work_area_clamped: bool,
    pub pending_window_reset: bool,
    pub pending_window_geom: Option<(u32, u32, bool)>,
    pub pending_window_geom_since: Option<Instant>,
    pub last_persisted_window_geom: (u32, u32, bool),
}

impl TokenTraceApp {
    /// Creates the production desktop app connected to `%LOCALAPPDATA%\token-trace` and live engine.
    pub fn new_desktop() -> Self {
        let app_dir = default_app_data_dir();
        let settings_path = settings_file_path(&app_dir);
        let settings = load_default_settings();
        let initial_range = settings.default_time_range;
        let scan_config = ScanConfig {
            cache_dir: app_dir,
            custom_paths: settings.custom_scan_paths.clone(),
            include_default_roots: true,
        };
        let mut app = Self::base(settings, settings_path, scan_config, true);
        app.filter.time_range = initial_range;
        app.indexing_progress = Some(EngineProgress {
            phase: IndexPhase::Discovering,
            total_sources: 0,
            processed_sources: 0,
            cached_sources: 0,
            parsed_sources: 0,
        });
        app
    }

    /// Creates a deterministic headless app pre-loaded with a snapshot (zero background threads).
    pub fn with_snapshot(
        snapshot: Arc<AnalyticsSnapshot>,
        settings: AppSettings,
        settings_path: PathBuf,
        fixed_now_ms: Option<i64>,
    ) -> Self {
        let initial_range = settings.default_time_range;
        let scan_config = ScanConfig {
            cache_dir: settings_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir),
            custom_paths: settings.custom_scan_paths.clone(),
            include_default_roots: false,
        };
        let mut app = Self::base(settings, settings_path, scan_config, false);
        app.fixed_now_ms = fixed_now_ms;
        app.filter.time_range = initial_range;
        app.has_received_snapshot = true;
        app.watch_status = WatchStatus {
            watching: snapshot.has_detected_harness(),
            root_count: usize::from(snapshot.has_detected_harness()),
            message: if snapshot.has_detected_harness() {
                "实时监听中".to_string()
            } else {
                "未检测到目录".to_string()
            },
        };
        app.apply_snapshot(snapshot);
        app
    }

    /// Creates a headless app in the initial background indexing state (Empty State 1).
    pub fn new_indexing_headless(progress: EngineProgress, settings_path: PathBuf) -> Self {
        let settings = AppSettings::default();
        let scan_config = ScanConfig {
            cache_dir: settings_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir),
            custom_paths: vec![],
            include_default_roots: false,
        };
        let mut app = Self::base(settings, settings_path, scan_config, false);
        app.has_received_snapshot = false;
        app.indexing_progress = Some(progress);
        app
    }

    fn base(
        settings: AppSettings,
        settings_path: PathBuf,
        scan_config: ScanConfig,
        live_engine_enabled: bool,
    ) -> Self {
        let initial_tab = settings.last_active_tab;
        let initial_col_widths =
            settings.resolved_request_column_widths(crate::requests::REQUEST_COLUMN_COUNT);
        let (init_w, init_h) = settings.resolved_window_size(None);
        let init_max = settings.window_maximized;
        Self {
            settings,
            settings_path,
            active_tab: initial_tab,
            chart_metric: ChartMetric::Tokens,
            filter: FilterState::default(),
            sort: SortState::default(),
            table_column_widths: initial_col_widths,
            active_column_resize: None,
            scroll_to_selected: false,
            snapshot: Arc::new(AnalyticsSnapshot::default()),
            view: ViewSlice::default(),
            cached_model_options: vec![(String::new(), "全部模型".to_string())],
            cached_project_options: vec![(String::new(), "全部项目".to_string())],
            has_received_snapshot: false,
            slice_dirty: true,
            pending_theme_sync: true,
            selected_row: None,
            selected_event_id: None,
            detail_sheet_requested: false,
            expanded_models: HashSet::new(),
            hovered_token_segment: None,
            hovered_trend_idx: None,
            hovered_heatmap_idx: None,
            hovered_health_cell: None,
            hovered_project_bucket: None,
            new_custom_path_input: String::new(),
            harness_catalog_query: String::new(),
            pending_notice: None,
            live_engine_enabled,
            scan_config,
            engine: None,
            indexing_progress: None,
            foreground_rebuild_in_flight: false,
            watch_status: WatchStatus::default(),
            last_engine_error: None,
            fixed_now_ms: None,
            updater: UpdaterController::new(UpdaterConfig::default()),
            update_state: UpdateUiState::Idle,
            auto_update_startup_checked: false,
            restart_requested: false,
            quit_on_restart: live_engine_enabled,
            pending_open_dialog: None,
            pending_close_dialog: None,
            command_palette: CommandPaletteState::default(),
            initial_work_area_clamped: false,
            pending_window_reset: false,
            pending_window_geom: None,
            pending_window_geom_since: None,
            last_persisted_window_geom: (init_w, init_h, init_max),
        }
    }

    /// Returns whether the initial cold/warm scan is still running before any snapshot arrived.
    pub fn is_initial_indexing(&self) -> bool {
        !self.has_received_snapshot
            && self
                .indexing_progress
                .is_some_and(|p| p.phase != IndexPhase::Ready)
    }

    /// Returns whether a foreground indexing scan (initial startup or explicit cache rebuild)
    /// is currently running and should be shown in the titlebar status pill.
    pub fn is_refreshing(&self) -> bool {
        (!self.has_received_snapshot || self.foreground_rebuild_in_flight)
            && self
                .indexing_progress
                .is_some_and(|p| p.phase != IndexPhase::Ready)
    }

    /// Enters foreground indexing progress state (used for explicit full cache rebuilds).
    pub fn begin_foreground_rebuild(&mut self) {
        self.foreground_rebuild_in_flight = true;
        self.indexing_progress = Some(EngineProgress {
            phase: IndexPhase::Discovering,
            total_sources: 0,
            processed_sources: 0,
            cached_sources: 0,
            parsed_sources: 0,
        });
    }

    /// Processes a single `EngineEvent` while restricting foreground indexing progress strictly
    /// to initial startup (`!has_received_snapshot`) or explicit cache rebuilds
    /// (`foreground_rebuild_in_flight`).
    pub fn handle_engine_event(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Progress(p) => {
                if !self.has_received_snapshot || self.foreground_rebuild_in_flight {
                    self.indexing_progress = Some(p);
                    if p.phase == IndexPhase::Ready {
                        self.foreground_rebuild_in_flight = false;
                    }
                }
            }
            EngineEvent::Snapshot(snap) => {
                self.apply_snapshot(snap);
            }
            EngineEvent::WatchStatus {
                watching,
                root_count,
                message,
            } => {
                self.watch_status = WatchStatus {
                    watching,
                    root_count,
                    message,
                };
            }
            EngineEvent::Error(err) => {
                self.last_engine_error = Some(err);
            }
        }
    }

    /// Drains all queued background engine events, coalescing multiple queued snapshots in a
    /// single frame to the latest snapshot. Returns `true` if at least one event was handled.
    pub fn poll_engine_events(&mut self) -> bool {
        let mut latest_snapshot = None;
        let mut queued_events = Vec::new();
        if let Some(engine) = &self.engine {
            while let Ok(ev) = engine.try_recv() {
                match ev {
                    EngineEvent::Snapshot(snap) => {
                        latest_snapshot = Some(snap);
                    }
                    other => queued_events.push(other),
                }
            }
        }

        let handled_any = !queued_events.is_empty() || latest_snapshot.is_some();
        for ev in queued_events {
            self.handle_engine_event(ev);
        }
        if let Some(snap) = latest_snapshot {
            self.apply_snapshot(snap);
        }
        handled_any
    }

    /// Applies a new immutable `AnalyticsSnapshot` and rebuilds the cached `ViewSlice`,
    /// preserving `selected_row` via `selected_event_id`!
    pub fn apply_snapshot(&mut self, snapshot: Arc<AnalyticsSnapshot>) {
        let was_first = !self.has_received_snapshot;
        self.snapshot = snapshot;
        self.rebuild_cached_filter_options();
        self.has_received_snapshot = true;
        self.foreground_rebuild_in_flight = false;
        if self
            .indexing_progress
            .is_some_and(|p| p.phase != IndexPhase::Ready)
        {
            self.indexing_progress = None;
        }
        self.slice_dirty = true;

        // Smart default: on first snapshot, if the default window has no records yet but
        // historical data exists, stay on the chosen preset ONLY when user explicitly set it;
        // default `Last7d` automatically promotes to `Last30d` or `All` only if live desktop
        // startup had no recent 7d hits? Actually keep deterministic preset so `Today` empty
        // state tests work predictably; only live desktop promotes if `Last7d` is empty on first load.
        self.rebuild_view_slice();
        if was_first
            && self.live_engine_enabled
            && self.view.filtered_indices.is_empty()
            && self.view.has_records_outside_time_range
            && self.filter.time_range == TimeRangePreset::Last7d
        {
            self.filter.time_range = TimeRangePreset::Last30d;
            self.rebuild_view_slice();
            if self.view.filtered_indices.is_empty() && self.view.has_records_outside_time_range {
                self.filter.time_range = TimeRangePreset::All;
                self.rebuild_view_slice();
            }
        }
    }

    fn rebuild_cached_filter_options(&mut self) {
        self.cached_model_options.clear();
        self.cached_model_options
            .reserve(self.snapshot.available_models.len() + 1);
        self.cached_model_options
            .push((String::new(), "全部模型".to_string()));
        for m in &self.snapshot.available_models {
            self.cached_model_options.push((m.clone(), m.clone()));
        }

        self.cached_project_options.clear();
        self.cached_project_options
            .reserve(self.snapshot.available_projects.len() + 1);
        self.cached_project_options
            .push((String::new(), "全部项目".to_string()));
        for p in &self.snapshot.available_projects {
            self.cached_project_options.push((p.clone(), p.clone()));
        }
    }

    /// Recomputes `ViewSlice` from `snapshot`, `filter`, and `sort`, anchoring `selected_row`
    /// to `selected_event_id` so live prepends never shift selection to an unrelated row.
    pub fn rebuild_view_slice(&mut self) {
        self.view = if let Some(now_ms) = self.fixed_now_ms {
            let now: DateTime<Local> = Local
                .timestamp_millis_opt(now_ms)
                .single()
                .unwrap_or_else(Local::now);
            evaluate_view_slice_with_tz(&self.snapshot, &self.filter, &self.sort, &now)
        } else {
            evaluate_view_slice(&self.snapshot, &self.filter, &self.sort)
        };
        self.slice_dirty = false;

        // Re-anchor selection to the exact event_id across live updates or re-sorting.
        if let Some(ref event_id) = self.selected_event_id {
            self.selected_row = self.view.find_row_by_event_id(&self.snapshot, event_id);
            if self.selected_row.is_none() {
                self.selected_event_id = None;
            }
        } else {
            self.selected_row = None;
        }
    }

    /// Returns the currently selected `RequestRecord`, if any.
    pub fn selected_request(&self) -> Option<&RequestRecord> {
        let row_idx = self.selected_row?;
        let req_id = *self.view.filtered_indices.get(row_idx)?;
        self.snapshot.request_by_id(req_id)
    }

    /// Selects a row index in `view.filtered_indices` and anchors `selected_event_id`.
    pub fn select_row(&mut self, row_idx: Option<usize>) {
        match row_idx.and_then(|r| {
            self.view
                .filtered_indices
                .get(r)
                .and_then(|&id| self.snapshot.request_by_id(id))
                .map(|rec| (r, rec.raw.event_id.to_string()))
        }) {
            Some((r, ev_id)) => {
                self.selected_row = Some(r);
                self.selected_event_id = Some(ev_id);
            }
            None => {
                self.selected_row = None;
                self.selected_event_id = None;
            }
        }
    }

    /// Steps the selected row by `delta` (`-1` for previous, `+1` for next) while clamping to bounds.
    pub fn step_selection(&mut self, delta: isize) {
        let len = self.view.filtered_indices.len();
        if len == 0 {
            self.select_row(None);
            return;
        }
        let next = match self.selected_row {
            Some(cur) => {
                let target = (cur as isize + delta).clamp(0, (len - 1) as isize);
                target as usize
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.select_row(Some(next));
        self.scroll_to_selected = true;
    }

    /// Filters the workspace to the parent session of a subagent request (or its own conversation ID).
    pub fn filter_parent_session_of(&mut self, req: &RequestRecord) {
        let target_conv = req
            .raw
            .parent_cascade_id
            .as_deref()
            .or(req.raw.root_cascade_id.as_deref())
            .unwrap_or(req.raw.conversation_id.as_ref())
            .to_string();
        self.filter.conversation_id = Some(target_conv);
        // Clear scope if it was restricted to Subagent only so parent primary turns also appear
        if self.filter.scope == token_trace_core::ScopeFilter::Subagent {
            self.filter.scope = token_trace_core::ScopeFilter::All;
        }
        self.set_active_tab(ActiveTab::Requests);
        self.rebuild_view_slice();
    }

    /// Switches the active top-level workspace tab and persists the selection to `settings.json`.
    pub fn set_active_tab(&mut self, tab: ActiveTab) {
        if self.active_tab != tab || self.settings.last_active_tab != tab {
            self.active_tab = tab;
            self.settings.last_active_tab = tab;
            self.persist_settings();
        }
    }

    /// Sets the sidebar collapsed state and persists it to `settings.json` when changed.
    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        if self.settings.sidebar_collapsed != collapsed {
            self.settings.sidebar_collapsed = collapsed;
            self.persist_settings();
        }
    }

    /// Toggles the sidebar between expanded navigation and compact icon rail, persisting state.
    pub fn toggle_sidebar_collapsed(&mut self) {
        self.set_sidebar_collapsed(!self.settings.sidebar_collapsed);
    }

    /// Switches the Request Trace row spacing density and persists it to `settings.json`.
    pub fn set_request_table_density(&mut self, density: TableDensity) {
        if self.settings.request_table_density != density {
            self.settings.request_table_density = density;
            self.persist_settings();
        }
    }

    /// Returns whether any Request Trace column currently has a user-resized width override.
    pub fn has_custom_column_widths(&self) -> bool {
        self.table_column_widths
            .iter()
            .any(|&w| w.is_finite() && w >= 0.0)
    }

    /// Persists live Request Trace column widths into `settings.json` strictly when changed.
    pub fn sync_request_column_widths_to_settings(&mut self) -> bool {
        if self
            .settings
            .update_request_column_widths(&self.table_column_widths)
        {
            self.persist_settings();
            true
        } else {
            false
        }
    }

    /// Restores all Request Trace columns back to default layout widths and clears persisted overrides.
    pub fn reset_request_column_widths(&mut self) {
        self.table_column_widths.clear();
        self.table_column_widths
            .resize(crate::requests::REQUEST_COLUMN_COUNT, -1.0);
        self.active_column_resize = None;
        if self
            .settings
            .update_request_column_widths(&self.table_column_widths)
        {
            self.persist_settings();
        }
    }

    /// Clears saved window size/maximized state and custom Request Trace column widths,
    /// persisting defaults to `settings.json` and scheduling desktop window restoration.
    pub fn reset_window_and_column_layout(&mut self) {
        let mut changed = false;
        if self.settings.window_width.take().is_some() {
            changed = true;
        }
        if self.settings.window_height.take().is_some() {
            changed = true;
        }
        if self.settings.window_maximized {
            self.settings.window_maximized = false;
            changed = true;
        }
        self.table_column_widths.clear();
        self.table_column_widths
            .resize(crate::requests::REQUEST_COLUMN_COUNT, -1.0);
        self.active_column_resize = None;
        if self.settings.request_column_widths.take().is_some() {
            changed = true;
        }
        let (def_w, def_h) = self.settings.resolved_window_size(None);
        self.last_persisted_window_geom = (def_w, def_h, false);
        self.pending_window_geom = None;
        self.pending_window_geom_since = None;
        self.pending_window_reset = self.live_engine_enabled;
        if changed {
            self.persist_settings();
        }
        self.pending_notice = Some(ActionNotice {
            is_error: false,
            message: "已重置窗口与列宽布局".to_string(),
        });
    }

    /// Computes a safe first-frame resize target when the unmaximized window exceeds the active
    /// monitor's logical `work_area` (for example launching `1540×920` on a `1440×900` laptop).
    /// Updates the in-memory baseline when clamping so automatic monitor fitting never overwrites
    /// a saved larger preference unless the user explicitly resizes afterwards.
    pub fn compute_initial_work_area_clamp(
        &mut self,
        current_size: (f32, f32),
        maximized: bool,
        work_area: (f32, f32),
    ) -> Option<(u32, u32)> {
        if maximized {
            return None;
        }
        let (cur_w, cur_h) = current_size;
        if !cur_w.is_finite() || !cur_h.is_finite() || cur_w < 1.0 || cur_h < 1.0 {
            return None;
        }
        let (target_w, target_h) = self.settings.resolved_window_size(Some(work_area));
        let cur_w_u32 = cur_w.round() as u32;
        let cur_h_u32 = cur_h.round() as u32;
        if cur_w_u32 > target_w || cur_h_u32 > target_h {
            self.last_persisted_window_geom = (target_w, target_h, false);
            return Some((target_w, target_h));
        }
        None
    }

    /// Observes the live logical window size and maximized state, debouncing resize drags and
    /// persisting to `settings.json` strictly when geometry actually changed.
    ///
    /// While maximized, the previously recorded unmaximized `(width, height)` is preserved so
    /// restoring the window returns to the user's normal size.
    ///
    /// Returns `Some(remaining)` while waiting for the debounce window to elapse so callers can
    /// schedule a single wake via `ui.request_repaint_after(remaining)`, or `None` once idle or
    /// persisted.
    pub fn observe_window_geometry(
        &mut self,
        width: f32,
        height: f32,
        maximized: bool,
        now: Instant,
    ) -> Option<Duration> {
        if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
            return None;
        }
        let candidate = if maximized {
            (
                self.last_persisted_window_geom.0,
                self.last_persisted_window_geom.1,
                true,
            )
        } else {
            let (w, h) = sanitize_window_size(width.round() as u32, height.round() as u32);
            (w, h, false)
        };

        if candidate == self.last_persisted_window_geom {
            self.pending_window_geom = None;
            self.pending_window_geom_since = None;
            return None;
        }

        if self.pending_window_geom != Some(candidate) {
            self.pending_window_geom = Some(candidate);
            self.pending_window_geom_since = Some(now);
            return Some(WINDOW_GEOMETRY_PERSIST_DEBOUNCE);
        }

        let since = self.pending_window_geom_since.unwrap_or(now);
        let elapsed = now.saturating_duration_since(since);
        if elapsed < WINDOW_GEOMETRY_PERSIST_DEBOUNCE {
            return Some(WINDOW_GEOMETRY_PERSIST_DEBOUNCE - elapsed);
        }

        self.commit_window_geometry(candidate);
        None
    }

    /// Immediately flushes any pending debounced window geometry change (e.g. on window close).
    pub fn flush_pending_window_geometry(&mut self) -> bool {
        let Some(candidate) = self.pending_window_geom.take() else {
            return false;
        };
        self.pending_window_geom_since = None;
        if candidate == self.last_persisted_window_geom {
            return false;
        }
        self.commit_window_geometry(candidate);
        true
    }

    fn commit_window_geometry(&mut self, geom: (u32, u32, bool)) {
        let (w, h, maximized) = geom;
        let changed = self.settings.window_maximized != maximized
            || (!maximized
                && (self.settings.window_width != Some(w)
                    || self.settings.window_height != Some(h)));
        if !maximized {
            self.settings.window_width = Some(w);
            self.settings.window_height = Some(h);
        }
        self.settings.window_maximized = maximized;
        self.last_persisted_window_geom = geom;
        self.pending_window_geom = None;
        self.pending_window_geom_since = None;
        if changed {
            self.persist_settings();
        }
    }

    pub fn sidebar_nav(&self) -> SidebarNav {
        match (self.filter.harness, self.filter.sub_source) {
            (Some(h), Some(sub)) => SidebarNav::HarnessSubSource(h, sub),
            (Some(h), None) => SidebarNav::Harness(h),
            _ => SidebarNav::AllHarnesses,
        }
    }

    pub fn apply_sidebar_nav(&mut self, nav: SidebarNav) {
        match nav {
            SidebarNav::AllHarnesses => {
                self.filter.harness = None;
                self.filter.sub_source = None;
            }
            SidebarNav::Harness(h) => {
                self.filter.harness = Some(h);
                self.filter.sub_source = None;
            }
            SidebarNav::HarnessSubSource(h, sub) => {
                self.filter.harness = Some(h);
                self.filter.sub_source = Some(sub);
            }
        }
        self.rebuild_view_slice();
    }

    pub fn cycle_theme(&mut self) {
        self.settings.theme = self.settings.theme.cycled();
        self.pending_theme_sync = true;
        self.persist_settings();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        if self.settings.theme != mode {
            self.settings.theme = mode;
            self.pending_theme_sync = true;
            self.persist_settings();
        }
    }

    pub fn set_unit_mode(&mut self, mode: UnitMode) {
        if self.settings.unit_mode != mode {
            self.settings.unit_mode = mode;
            self.persist_settings();
        }
    }

    pub fn set_auto_check_updates(&mut self, enabled: bool) {
        if self.settings.auto_check_updates != enabled {
            self.settings.auto_check_updates = enabled;
            self.persist_settings();
        }
    }

    /// Returns the active clock timestamp in epoch milliseconds (honoring `fixed_now_ms` in tests).
    pub fn current_clock_ms(&self) -> i64 {
        self.fixed_now_ms
            .unwrap_or_else(|| Utc::now().timestamp_millis())
    }

    /// Returns the currently discovered newer release, if any.
    pub fn available_update_release(&self) -> Option<&ReleaseInfo> {
        self.update_state.available_release()
    }

    /// Runs the deferred post-snapshot automatic startup update check at most once per process
    /// lifetime, strictly after `live_engine_enabled && has_received_snapshot`, respecting
    /// `auto_check_updates` and the 6-hour (`21,600,000 ms`) persisted cooldown.
    pub fn maybe_schedule_startup_auto_update(&mut self) -> bool {
        if !self.live_engine_enabled
            || !self.has_received_snapshot
            || self.auto_update_startup_checked
        {
            return false;
        }
        self.auto_update_startup_checked = true;

        let now_ms = self.current_clock_ms();
        if !should_run_auto_update_check(&self.settings, now_ms) {
            return false;
        }

        self.settings.last_update_check_ms = Some(now_ms);
        self.persist_settings();
        self.update_state = UpdateUiState::Checking;
        self.updater.start_check();
        true
    }

    /// Triggers an immediate asynchronous update check from Settings, bypassing both
    /// `auto_check_updates` and the 6-hour cooldown while persisting `last_update_check_ms`.
    pub fn trigger_manual_update_check(&mut self) -> bool {
        if self.update_state.is_busy() {
            return false;
        }
        let now_ms = self.current_clock_ms();
        self.settings.last_update_check_ms = Some(now_ms);
        self.persist_settings();
        self.update_state = UpdateUiState::Checking;
        self.updater.start_check();
        true
    }

    /// Starts downloading, verifying, and applying the available update strictly after explicit
    /// user confirmation in the update dialog.
    pub fn trigger_confirmed_update_download(&mut self) -> bool {
        if self.update_state.is_downloading_or_applying() {
            return false;
        }
        let Some(release) = self.update_state.available_release().cloned() else {
            return false;
        };
        self.update_state = UpdateUiState::Downloading {
            release: release.clone(),
            downloaded_bytes: 0,
            total_bytes: None,
        };
        self.updater.start_download_and_apply(release);
        true
    }

    /// Drains all queued background updater events and updates `self.update_state` (setting
    /// `self.restart_requested = true` on [`UpdateEvent::RestartReady`]).
    pub fn poll_updater_events(&mut self) -> bool {
        let active_gen = self.updater.active_generation();
        let mut handled_any = false;
        while let Ok(ev) = self.updater.try_recv() {
            if ev.generation() != active_gen {
                continue;
            }
            handled_any = true;
            match ev {
                UpdateEvent::CheckCompleted { result, .. } => match result {
                    Ok(UpdateCheckOutcome::UpToDate) => {
                        self.update_state = UpdateUiState::UpToDate;
                    }
                    Ok(UpdateCheckOutcome::Available(release)) => {
                        self.update_state = UpdateUiState::Available(release);
                    }
                    Err(message) => {
                        self.update_state = UpdateUiState::Failed {
                            release: None,
                            message,
                        };
                    }
                },
                UpdateEvent::DownloadProgress {
                    release,
                    downloaded_bytes,
                    total_bytes,
                    ..
                } => {
                    self.update_state = UpdateUiState::Downloading {
                        release,
                        downloaded_bytes,
                        total_bytes,
                    };
                }
                UpdateEvent::VerifyingAndApplying { release, .. } => {
                    self.update_state = UpdateUiState::VerifyingAndApplying { release };
                }
                UpdateEvent::RestartReady {
                    release, outcome, ..
                } => {
                    self.update_state = UpdateUiState::Restarting {
                        release,
                        target: outcome.target,
                    };
                    self.restart_requested = true;
                }
                UpdateEvent::ApplyFailed {
                    release, message, ..
                } => {
                    self.update_state = UpdateUiState::Failed {
                        release: Some(release),
                        message,
                    };
                }
            }
        }
        handled_any
    }

    pub fn add_custom_scan_path(&mut self, path: PathBuf) -> bool {
        let trimmed = path.to_string_lossy().trim().to_string();
        if trimmed.is_empty() {
            return false;
        }
        let pb = PathBuf::from(trimmed);
        if self.settings.custom_scan_paths.contains(&pb) {
            return false;
        }
        self.settings.custom_scan_paths.push(pb);
        self.persist_settings();
        if let Some(engine) = &self.engine {
            engine.update_custom_paths(self.settings.custom_scan_paths.clone());
        }
        self.pending_notice = Some(ActionNotice {
            is_error: false,
            message: "已添加自定义扫描目录并触发重新扫描".to_string(),
        });
        true
    }

    pub fn remove_custom_scan_path(&mut self, idx: usize) {
        if idx < self.settings.custom_scan_paths.len() {
            self.settings.custom_scan_paths.remove(idx);
            self.persist_settings();
            if let Some(engine) = &self.engine {
                engine.update_custom_paths(self.settings.custom_scan_paths.clone());
            }
            self.pending_notice = Some(ActionNotice {
                is_error: false,
                message: "已移除自定义扫描目录".to_string(),
            });
        }
    }

    pub fn trigger_refresh(&mut self) {
        if let Some(engine) = &self.engine {
            engine.refresh_now();
            self.pending_notice = Some(ActionNotice {
                is_error: false,
                message: "已触发增量刷新".to_string(),
            });
        } else {
            self.rebuild_view_slice();
        }
    }

    pub fn trigger_reset_cache(&mut self) {
        if self.engine.is_some() {
            self.begin_foreground_rebuild();
            if let Some(engine) = &self.engine {
                engine.reset_cache_and_refresh();
            }
            self.pending_notice = Some(ActionNotice {
                is_error: false,
                message: "本地索引缓存已清空，正在重新全量构建...".to_string(),
            });
        } else {
            let index_path =
                token_trace_engine::DiskIndexCache::index_file_path(&self.scan_config.cache_dir);
            let _ = std::fs::remove_file(&index_path);
            self.pending_notice = Some(ActionNotice {
                is_error: false,
                message: "本地索引缓存文件已重置".to_string(),
            });
        }
    }

    pub fn persist_settings(&mut self) {
        if let Err(err) = save_settings_to(&self.settings_path, &self.settings) {
            self.pending_notice = Some(ActionNotice {
                is_error: true,
                message: format!("保存设置失败: {err}"),
            });
        }
    }

    /// Collects the currently filtered and sorted request slice in exact table display order.
    pub fn filtered_request_refs(&self) -> Vec<&RequestRecord> {
        self.view
            .filtered_indices
            .iter()
            .filter_map(|&idx| self.snapshot.request_by_id(idx))
            .collect()
    }

    /// Exports the currently filtered & sorted request slice to a UTF-8 CSV file.
    pub fn export_filtered_csv_to(&mut self, path: &Path) -> Result<usize, String> {
        let refs = self.filtered_request_refs();
        let count = refs.len();
        let csv = export_requests_csv(&refs);
        std::fs::write(path, csv).map_err(|e| format!("导出 CSV 失败: {e}"))?;
        self.pending_notice = Some(ActionNotice {
            is_error: false,
            message: format!("已导出 {count} 条请求至 {}", path.display()),
        });
        Ok(count)
    }

    /// Exports the currently filtered & sorted request slice to a pretty UTF-8 JSON file.
    pub fn export_filtered_json_to(&mut self, path: &Path) -> Result<usize, String> {
        let refs = self.filtered_request_refs();
        let count = refs.len();
        let json = export_requests_json(&refs).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("导出 JSON 失败: {e}"))?;
        self.pending_notice = Some(ActionNotice {
            is_error: false,
            message: format!("已导出 {count} 条请求至 {}", path.display()),
        });
        Ok(count)
    }

    /// Maps `token_trace_core::SortState` to `cpui::Sort` for the 10-column Requests table.
    pub fn cpui_table_sort(&self) -> Option<cpui::Sort> {
        let col = match self.sort.column {
            SortColumn::Timestamp => 0,
            SortColumn::SessionProject => 1,
            SortColumn::Model => 2,
            SortColumn::Status => 3,
            SortColumn::SpeedTtft => 4,
            SortColumn::UncachedInput => 5,
            SortColumn::CacheRead => 6,
            SortColumn::CacheHitRate => 7,
            SortColumn::OutputTokens => 8,
            SortColumn::EstimatedCost => 9,
        };
        let sort = match self.sort.direction {
            SortDirection::Asc => cpui::Sort::ascending(col),
            SortDirection::Desc => cpui::Sort::descending(col),
        };
        Some(sort)
    }

    /// Updates `self.sort` from a `cpui::Table` sort change and rebuilds `ViewSlice`.
    pub fn apply_cpui_table_sort(&mut self, next: Option<cpui::Sort>) {
        match next {
            Some(s) => {
                self.sort.column = match s.column {
                    0 => SortColumn::Timestamp,
                    1 => SortColumn::SessionProject,
                    2 => SortColumn::Model,
                    3 => SortColumn::Status,
                    4 => SortColumn::SpeedTtft,
                    5 => SortColumn::UncachedInput,
                    6 => SortColumn::CacheRead,
                    7 => SortColumn::CacheHitRate,
                    8 => SortColumn::OutputTokens,
                    9 => SortColumn::EstimatedCost,
                    _ => SortColumn::Timestamp,
                };
                self.sort.direction = match s.direction {
                    cpui::SortDirection::Ascending => SortDirection::Asc,
                    cpui::SortDirection::Descending => SortDirection::Desc,
                };
            }
            None => {
                // Default fallback sort: newest timestamp first
                self.sort = SortState {
                    column: SortColumn::Timestamp,
                    direction: SortDirection::Desc,
                };
            }
        }
        self.rebuild_view_slice();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_trace_engine::{DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, load_settings_from};

    fn make_test_app(settings: AppSettings, path: PathBuf) -> TokenTraceApp {
        TokenTraceApp::with_snapshot(Arc::new(AnalyticsSnapshot::default()), settings, path, None)
    }

    #[test]
    fn window_geometry_persists_only_on_actual_change_and_preserves_normal_size_when_maximized() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut app = make_test_app(AppSettings::default(), path.clone());
        let t0 = Instant::now();

        // 1. Unchanged default 1540x920 unmaximized performs zero disk writes.
        assert!(
            app.observe_window_geometry(
                DEFAULT_WINDOW_WIDTH as f32,
                DEFAULT_WINDOW_HEIGHT as f32,
                false,
                t0
            )
            .is_none()
        );
        assert!(
            !path.exists(),
            "unchanged default geometry must not touch settings.json"
        );

        // 2. Active resize drag debounces without writing until stable >= 250ms.
        let rem1 = app.observe_window_geometry(1620.0, 960.0, false, t0);
        assert!(rem1.is_some());
        assert!(!path.exists());

        let rem2 =
            app.observe_window_geometry(1680.0, 980.0, false, t0 + Duration::from_millis(100));
        assert!(rem2.is_some());
        assert!(!path.exists());

        // Still inside debounce window after last change
        let rem3 =
            app.observe_window_geometry(1680.0, 980.0, false, t0 + Duration::from_millis(260));
        assert!(rem3.is_some());
        assert!(!path.exists());

        // Past debounce window -> writes once to settings.json
        assert!(
            app.observe_window_geometry(1680.0, 980.0, false, t0 + Duration::from_millis(360),)
                .is_none()
        );
        assert!(path.exists());
        let persisted = load_settings_from(&path);
        assert_eq!(persisted.window_width, Some(1680));
        assert_eq!(persisted.window_height, Some(980));
        assert!(!persisted.window_maximized);

        // 3. Subsequent identical frames perform zero disk writes (check via file removal sentinel).
        std::fs::remove_file(&path).unwrap();
        for step in 1..=5 {
            assert!(
                app.observe_window_geometry(
                    1680.0,
                    980.0,
                    false,
                    t0 + Duration::from_millis(400 + step * 50),
                )
                .is_none()
            );
        }
        assert!(
            !path.exists(),
            "steady unchanged frames must perform zero disk writes"
        );

        // 4. Maximizing at 2560x1400 persists window_maximized=true while preserving 1680x980!
        let t_max = t0 + Duration::from_millis(1000);
        assert!(
            app.observe_window_geometry(2560.0, 1400.0, true, t_max)
                .is_some()
        );
        assert!(
            app.observe_window_geometry(
                2560.0,
                1400.0,
                true,
                t_max + WINDOW_GEOMETRY_PERSIST_DEBOUNCE
            )
            .is_none()
        );
        let max_persisted = load_settings_from(&path);
        assert!(max_persisted.window_maximized);
        assert_eq!(max_persisted.window_width, Some(1680));
        assert_eq!(max_persisted.window_height, Some(980));

        // 5. Minimized/zero-size frame (0x0 on Windows) is safely ignored.
        std::fs::remove_file(&path).unwrap();
        assert!(
            app.observe_window_geometry(0.0, 0.0, false, t_max + Duration::from_secs(1))
                .is_none()
        );
        assert!(!path.exists());

        // 6. Unmaximizing back to 1680x980 and flushing immediately on close persists cleanly.
        assert!(
            app.observe_window_geometry(1680.0, 980.0, false, t_max + Duration::from_secs(2))
                .is_some()
        );
        assert!(app.flush_pending_window_geometry());
        let restored = load_settings_from(&path);
        assert!(!restored.window_maximized);
        assert_eq!(restored.window_width, Some(1680));
        assert_eq!(restored.window_height, Some(980));
    }

    #[test]
    fn initial_work_area_clamp_fits_smaller_monitor_without_clobbering_saved_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = AppSettings {
            window_width: Some(1680),
            window_height: Some(980),
            ..Default::default()
        };
        let mut app = make_test_app(settings, path.clone());

        // Clamps oversized 1680x980 to a 1440x860 laptop work area.
        assert_eq!(
            app.compute_initial_work_area_clamp((1680.0, 980.0), false, (1440.0, 860.0)),
            Some((1440, 860))
        );
        // Subsequent observation of the clamped size does NOT overwrite saved 1680x980 on disk.
        assert!(
            app.observe_window_geometry(1440.0, 860.0, false, Instant::now())
                .is_none()
        );
        assert!(!path.exists());
        assert_eq!(app.settings.window_width, Some(1680));
        assert_eq!(app.settings.window_height, Some(980));

        // Maximized window is never clamped down.
        assert_eq!(
            app.compute_initial_work_area_clamp((2560.0, 1440.0), true, (1440.0, 860.0)),
            None
        );
    }

    #[test]
    fn request_density_column_width_persistence_and_layout_reset_work() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let initial_settings = AppSettings {
            window_width: Some(1680),
            window_height: Some(980),
            window_maximized: true,
            request_table_density: TableDensity::Comfortable,
            request_column_widths: Some(vec![None, None, Some(280), None, Some(180)]),
            ..Default::default()
        };
        let mut app = make_test_app(initial_settings, path.clone());

        // Initial column widths restored cleanly with clamping and -1.0 defaults
        assert_eq!(app.table_column_widths.len(), 10);
        assert_eq!(app.table_column_widths[2], 280.0);
        assert_eq!(app.table_column_widths[4], 180.0);
        assert!(app.table_column_widths[0] < 0.0);
        assert!(app.has_custom_column_widths());

        // Density switch persists immediately
        app.set_request_table_density(TableDensity::Compact);
        assert_eq!(app.settings.request_table_density, TableDensity::Compact);
        assert_eq!(
            load_settings_from(&path).request_table_density,
            TableDensity::Compact
        );

        // Column width sync persists clamped overrides
        app.table_column_widths[2] = 312.6;
        assert!(app.sync_request_column_widths_to_settings());
        let saved = load_settings_from(&path);
        assert_eq!(saved.request_column_widths.as_ref().unwrap()[2], Some(313));
        assert!(!app.sync_request_column_widths_to_settings());

        // Resetting column widths clears to None
        app.reset_request_column_widths();
        assert!(!app.has_custom_column_widths());
        assert_eq!(load_settings_from(&path).request_column_widths, None);

        // Re-customize then reset both window and column layout in one shot
        app.table_column_widths[1] = 240.0;
        app.sync_request_column_widths_to_settings();
        app.reset_window_and_column_layout();
        assert!(!app.has_custom_column_widths());
        assert_eq!(app.settings.window_width, None);
        assert_eq!(app.settings.window_height, None);
        assert!(!app.settings.window_maximized);
        let cleared = load_settings_from(&path);
        assert_eq!(cleared.window_width, None);
        assert_eq!(cleared.window_height, None);
        assert!(!cleared.window_maximized);
        assert_eq!(cleared.request_column_widths, None);
    }

    #[test]
    fn cached_filter_options_initialize_and_refresh_on_apply_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut app = make_test_app(AppSettings::default(), path);
        assert_eq!(
            app.cached_model_options,
            vec![(String::new(), "全部模型".to_string())]
        );
        assert_eq!(
            app.cached_project_options,
            vec![(String::new(), "全部项目".to_string())]
        );

        let snap = Arc::new(AnalyticsSnapshot {
            available_models: vec!["Gemini Neon (XHigh)".to_string()],
            available_projects: vec!["work/token-trace".to_string()],
            ..Default::default()
        });
        app.apply_snapshot(snap);
        assert_eq!(
            app.cached_model_options,
            vec![
                (String::new(), "全部模型".to_string()),
                (
                    "Gemini Neon (XHigh)".to_string(),
                    "Gemini Neon (XHigh)".to_string()
                ),
            ]
        );
        assert_eq!(
            app.cached_project_options,
            vec![
                (String::new(), "全部项目".to_string()),
                (
                    "work/token-trace".to_string(),
                    "work/token-trace".to_string()
                ),
            ]
        );
    }
}
