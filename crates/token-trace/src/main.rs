#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;

use cpui::{Locale, Options};
use token_trace::{
    CliAction, InstallOptions, TokenTraceApp, appearance_for_mode, attach_parent_console_for_cli,
    build_app_fonts, build_cpui_theme, cleanup_current_exe_old, format_help_text,
    format_version_line, has_cli_invocation_args, install_desktop_app, parse_cli_args,
    run_verify_local, uninstall_desktop_app, window_icon_bitmap,
};
use token_trace_engine::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, ResolvedTheme};

fn main() {
    // Always attempt silent cleanup of any sibling `<current_exe>.old` left by a prior in-use swap.
    cleanup_current_exe_old();

    let args: Vec<String> = std::env::args().skip(1).collect();

    // Attach to the parent console strictly for CLI invocations (never on GUI launch) while
    // preserving any pre-existing redirected stdout/stderr pipes or files.
    if has_cli_invocation_args(&args) {
        attach_parent_console_for_cli();
    }

    match parse_cli_args(&args) {
        Ok(CliAction::LaunchGui) => launch_gui(),
        Ok(CliAction::Version) => {
            write_stdout_line(&format_version_line());
        }
        Ok(CliAction::Help) => {
            write_stdout_line(&format_help_text());
        }
        Ok(CliAction::VerifyLocal { json, reset_cache }) => {
            if let Err(err) = run_verify_local(reset_cache, json) {
                write_stderr_line(&format!("ERROR: {err}"));
                std::process::exit(1);
            }
            let _ = std::io::stdout().flush();
        }
        Ok(CliAction::Install { quiet }) => {
            let current_exe = match std::env::current_exe() {
                Ok(path) => path,
                Err(err) => {
                    write_stderr_line(&format!(
                        "ERROR: failed to determine current executable path: {err}"
                    ));
                    std::process::exit(1);
                }
            };
            match install_desktop_app(&current_exe, &InstallOptions::new(quiet)) {
                Ok(outcome) => {
                    if let Some(summary) = outcome.summary_line(quiet) {
                        write_stdout_line(&summary);
                    }
                }
                Err(err) => {
                    write_stderr_line(&format!("ERROR: {err}"));
                    std::process::exit(1);
                }
            }
        }
        Ok(CliAction::Uninstall { quiet }) => {
            let current_exe = std::env::current_exe().ok();
            match uninstall_desktop_app(current_exe.as_deref()) {
                Ok(outcome) => {
                    if let Some(summary) = outcome.summary_line(quiet) {
                        write_stdout_line(&summary);
                    }
                }
                Err(err) => {
                    write_stderr_line(&format!("ERROR: {err}"));
                    std::process::exit(1);
                }
            }
        }
        Err(err) => {
            write_stderr_line(&err.to_string());
            std::process::exit(2);
        }
    }
}

fn write_stdout_line(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

fn write_stderr_line(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{text}");
    let _ = err.flush();
}

fn launch_gui() {
    let app = TokenTraceApp::new_desktop();
    let initial_appearance = appearance_for_mode(app.settings.theme);
    let (initial_w, initial_h) = app.settings.resolved_window_size(None);
    let initial_maximized = app.settings.window_maximized;

    let options = Options::new("Token Trace — 本地 AI 算力遥测与 Token 消耗分析器")
        .app_id("dev.tokentrace.app")
        .icon(window_icon_bitmap())
        .size(initial_w, initial_h)
        .min_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        .centered()
        .maximized(initial_maximized)
        .integrated_title_bar(true)
        .locale(Locale::zh_cn())
        .appearance(initial_appearance)
        .themes(
            build_cpui_theme(ResolvedTheme::Light),
            build_cpui_theme(ResolvedTheme::Dark),
        )
        .fonts(build_app_fonts());

    if let Err(err) = cpui::run(options, app) {
        eprintln!("Failed to start Token Trace UI: {err}");
        std::process::exit(1);
    }
}
