use std::time::Instant;

use cpui::{App, AppControl, Key, Shortcut, Ui, Window};
use token_trace_engine::{EngineHandle, ResolvedTheme};

use crate::components::{COMMAND_PALETTE_DIALOG_ID, render_command_palette};
use crate::detail_sheet::render_request_detail_sheet;
use crate::empty_states::render_empty_or_loading_if_needed;
use crate::overview::render_overview;
use crate::requests::render_requests_table;
use crate::settings_sheet::render_settings_sheet;
use crate::sidebar::{render_harness_catalog_sheet, render_sidebar};
use crate::state::{ActiveTab, TokenTraceApp};
use crate::theme::{TokenPalette, appearance_for_mode, build_cpui_theme};
use crate::topbar::{render_filter_bar, render_title_bar};
use crate::update_dialog::render_update_dialog;

impl App for TokenTraceApp {
    fn close_requested(&mut self, window: Window) -> bool {
        if window == Window::MAIN && self.live_engine_enabled {
            self.flush_pending_window_geometry();
        }
        true
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        // Guarantee clean process termination when the main window closes.
        if app.windows().is_empty() {
            app.quit();
            return;
        }

        // Bind live UI waker for background updater progress and completion callbacks.
        self.updater.set_cpui_waker(app.waker());

        // Lazily spawn background indexing + hybrid live watcher once running in desktop mode.
        if self.live_engine_enabled && self.engine.is_none() {
            let waker = app.waker();
            let cfg = self.scan_config.clone();
            self.engine = Some(EngineHandle::spawn(cfg, move || {
                waker.wake();
            }));
        }

        // Drain all queued background engine events strictly in `App::update` (never unconditionally in `App::ui`).
        self.poll_engine_events();
        if self.slice_dirty {
            self.rebuild_view_slice();
        }

        // Defer automatic startup update checks strictly until AFTER the initial analytics
        // snapshot has arrived so warm-cache startup remains < 300ms with zero network I/O.
        self.maybe_schedule_startup_auto_update();

        // Drain background update worker events and exit cleanly once updated app is launched.
        self.poll_updater_events();
        if self.restart_requested && self.quit_on_restart {
            app.quit();
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        // Keep both light/dark theme slots populated and sync Appearance without clobbering
        // cpui's dual-slot system tracking (preserving `motion` for cpui-test).
        if self.pending_theme_sync {
            self.pending_theme_sync = false;
            let motion = ui.theme().motion;
            let mut light = build_cpui_theme(ResolvedTheme::Light);
            let mut dark = build_cpui_theme(ResolvedTheme::Dark);
            light.motion = motion;
            dark.motion = motion;
            ui.set_themes(light, dark);
            ui.set_appearance(appearance_for_mode(self.settings.theme));
        }

        // Emit one-shot queued toast notifications from exports/settings actions
        if let Some(notice) = self.pending_notice.take() {
            if notice.is_error {
                ui.toast(notice.message).danger();
            } else {
                ui.toast(notice.message).success();
            }
        }

        // Process programmatic modal triggers (used by keyboard shortcuts & tests)
        if let Some(key) = self.pending_open_dialog.take() {
            ui.open_dialog(key);
        }
        if let Some(key) = self.pending_close_dialog.take() {
            ui.close_dialog(key);
        }

        // Live desktop window geometry: first-frame monitor work-area clamp + debounced persistence.
        if self.live_engine_enabled && ui.window() == Window::MAIN {
            if self.pending_window_reset {
                self.pending_window_reset = false;
                let area = ui.window_monitor().map(|m| (m.work_area.w, m.work_area.h));
                let (target_w, target_h) = self.settings.resolved_window_size(area);
                if ui.window_maximized() {
                    ui.set_window_maximized(false);
                }
                ui.set_window_size(target_w, target_h);
                self.last_persisted_window_geom = (target_w, target_h, false);
                self.pending_window_geom = None;
                self.pending_window_geom_since = None;
            }
            let (win_w, win_h) = ui.window_size();
            let maximized = ui.window_maximized();
            if !self.initial_work_area_clamped {
                self.initial_work_area_clamped = true;
                if let Some(monitor) = ui.window_monitor() {
                    let area = (monitor.work_area.w, monitor.work_area.h);
                    if let Some((clamped_w, clamped_h)) =
                        self.compute_initial_work_area_clamp((win_w, win_h), maximized, area)
                    {
                        ui.set_window_size(clamped_w, clamped_h);
                    }
                }
            }
            if let Some(remaining) =
                self.observe_window_geometry(win_w, win_h, maximized, Instant::now())
            {
                ui.request_repaint_after(remaining);
            }
        }

        // Global shortcuts: Ctrl+R or F5 refreshes incremental scan;
        // ⌘K/Ctrl+K toggles Command Palette; ⌘B/Ctrl+B toggles sidebar; ⌘1/⌘2 switches tabs.
        if ui.shortcut_pressed(Shortcut::command('k')) {
            if ui.is_dialog_open(COMMAND_PALETTE_DIALOG_ID) {
                ui.close_dialog(COMMAND_PALETTE_DIALOG_ID);
                self.command_palette.reset();
            } else {
                self.command_palette.reset();
                ui.open_dialog(COMMAND_PALETTE_DIALOG_ID);
            }
        }
        if ui.shortcut_pressed(Shortcut::command('b')) {
            self.toggle_sidebar_collapsed();
        }
        if ui.shortcut_pressed(Shortcut::command('1')) {
            self.set_active_tab(ActiveTab::Overview);
        } else if ui.shortcut_pressed(Shortcut::command('2')) {
            self.set_active_tab(ActiveTab::Requests);
        }
        if ui.shortcut_pressed(Shortcut::command('r')) || ui.key_pressed(Key::F5) {
            self.trigger_refresh();
        }

        let resolved = if ui.theme().is_dark() {
            ResolvedTheme::Dark
        } else {
            ResolvedTheme::Light
        };
        let palette = TokenPalette::for_resolved(resolved);

        // Full-window root container (`.fill()` propagated down to scroll & virtual table)
        ui.column()
            .fill()
            .bg(palette.window_bg)
            .gap(0)
            .children(|ui| {
                // Top Integrated Title Bar + Tabs + Global Actions
                render_title_bar(ui, self, &palette);

                // Main split body: Left Navigation Sidebar + Right Analytics Workspace
                ui.row().fill().gap(0).children(|ui| {
                    render_sidebar(ui, self, &palette);

                    ui.column().fill().gap(0).children(|ui| {
                        // Synchronized Global Filter Bar + Cross-Filter Chips
                        render_filter_bar(ui, self, &palette);

                        // Optional non-intrusive engine error banner
                        if let Some(err) = self.last_engine_error.clone() {
                            let mut dismiss = false;
                            ui.row()
                                .w_fill()
                                .px(16)
                                .py(6)
                                .gap(8)
                                .bg(palette.danger.alpha(0.12))
                                .border(1, palette.danger.alpha(0.32))
                                .items_center()
                                .children(|ui| {
                                    ui.text(format!("引擎告警: {err}"))
                                        .text_size(12.0)
                                        .text_color(palette.danger)
                                        .w_fill()
                                        .truncate();
                                    if ui.button("忽略").ghost().small().clicked() {
                                        dismiss = true;
                                    }
                                });
                            if dismiss {
                                self.last_engine_error = None;
                            }
                        }

                        // Workspace Content Area (4 Empty/Loading States OR Active Tab)
                        if !render_empty_or_loading_if_needed(ui, self, &palette) {
                            match self.active_tab {
                                ActiveTab::Overview => render_overview(ui, self, &palette),
                                ActiveTab::Requests => render_requests_table(ui, self, &palette),
                            }
                        }
                    });
                });
            });

        // Right-side Slide-Over Sheets (Request Detail Inspector, 25-Harness Catalog, Settings),
        // user-confirmed Software Update Dialog, and Global Command Palette (⌘K / Ctrl+K).
        render_request_detail_sheet(ui, self, &palette);
        render_harness_catalog_sheet(ui, self, &palette);
        render_settings_sheet(ui, self, &palette);
        render_update_dialog(ui, self, &palette);
        render_command_palette(ui, self, &palette);

        // Plain `1` / `2` tab shortcuts: strictly disabled whenever any modal is open or any
        // text input / combobox has claimed editing keys in this or the previous frame.
        let any_modal_open = ui.is_dialog_open(COMMAND_PALETTE_DIALOG_ID)
            || ui.is_dialog_open("request-detail")
            || ui.is_dialog_open("settings")
            || ui.is_dialog_open("harness-catalog")
            || ui.is_dialog_open("auto-update");
        if !any_modal_open {
            if ui.shortcut_pressed(Shortcut::new('1')) {
                self.set_active_tab(ActiveTab::Overview);
            } else if ui.shortcut_pressed(Shortcut::new('2')) {
                self.set_active_tab(ActiveTab::Requests);
            }
        }
    }
}
