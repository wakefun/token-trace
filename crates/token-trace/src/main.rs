#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cpui::{Appearance, Locale, Options};
use token_trace::{TokenTraceApp, build_app_fonts, build_cpui_theme, run_verify_local};
use token_trace_engine::ThemeMode;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--verify-local") {
        let json_mode = args.iter().any(|a| a == "--json");
        let reset_cache = args.iter().any(|a| a == "--reset-cache");
        if let Err(err) = run_verify_local(reset_cache, json_mode) {
            eprintln!("ERROR: {err}");
            std::process::exit(1);
        }
        return;
    }

    let app = TokenTraceApp::new_desktop();
    let initial_appearance = match app.settings.theme {
        ThemeMode::Dark => Appearance::Dark,
        ThemeMode::Light => Appearance::Light,
    };

    let options = Options::new("Token Trace — 本地 AI 算力遥测与 Token 消耗分析器")
        .app_id("dev.tokentrace.app")
        .size(1380, 880)
        .min_size(1024, 680)
        .centered()
        .integrated_title_bar(true)
        .locale(Locale::zh_cn())
        .appearance(initial_appearance)
        .themes(
            build_cpui_theme(ThemeMode::Light),
            build_cpui_theme(ThemeMode::Dark),
        )
        .fonts(build_app_fonts());

    if let Err(err) = cpui::run(options, app) {
        eprintln!("Failed to start Token Trace UI: {err}");
        std::process::exit(1);
    }
}
