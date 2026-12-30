use cpui::{App, AppControl, Key, Shortcut, Ui};
use token_trace_engine::{EngineEvent, EngineHandle, ResolvedTheme};

use crate::detail_sheet::render_request_detail_sheet;
use crate::empty_states::render_empty_or_loading_if_needed;
use crate::overview::render_overview;
use crate::requests::render_requests_table;
use crate::settings_sheet::render_settings_sheet;
use crate::sidebar::{render_harness_catalog_sheet, render_sidebar};
use crate::state::{ActiveTab, TokenTraceApp, WatchStatus};
use crate::theme::{TokenPalette, appearance_for_mode, build_cpui_theme};
use crate::topbar::{render_filter_bar, render_title_bar};
use crate::update_dialog::render_update_dialog;

impl App for TokenTraceApp {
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
        let mut latest_snapshot = None;
        if let Some(engine) = &self.engine {
            while let Ok(ev) = engine.try_recv() {
                match ev {
                    EngineEvent::Progress(p) => {
                        self.indexing_progress = Some(p);
                    }
                    EngineEvent::Snapshot(snap) => {
                        latest_snapshot = Some(snap);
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
        }

        if let Some(snap) = latest_snapshot {
            self.apply_snapshot(snap);
        } else if self.slice_dirty {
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

        // Global shortcuts: Ctrl+R or F5 refreshes incremental scan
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

        // Right-side Slide-Over Sheets (Request Detail Inspector, 25-Harness Catalog, Settings)
        // and user-confirmed Software Update Dialog
        render_request_detail_sheet(ui, self, &palette);
        render_harness_catalog_sheet(ui, self, &palette);
        render_settings_sheet(ui, self, &palette);
        render_update_dialog(ui, self, &palette);
    }
}
