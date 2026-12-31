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

#[cfg(unix)]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::thread;

    #[cfg(unix)]
    #[test]
    fn unix_global_allocator_handles_aligned_layouts() {
        use std::alloc::{GlobalAlloc, Layout};

        const CASES: [(usize, usize, u8); 4] = [
            (32, 8, 0xA5),
            (256, 64, 0x5A),
            (16 * 1024, 4096, 0x3C),
            (512 * 1024, 64, 0xC3),
        ];

        for (size, align, seed) in CASES {
            let layout = Layout::from_size_align(size, align).expect("valid test layout");

            // SAFETY: `layout` has non-zero size and power-of-two alignment; every allocation is
            // checked for non-null, written strictly within `[0, size)`, and freed with the same
            // `layout` via `super::GLOBAL`.
            unsafe {
                let ptr = super::GLOBAL.alloc(layout);
                assert!(
                    !ptr.is_null(),
                    "alloc failed for size={size}, align={align}"
                );
                assert_eq!(
                    ptr.align_offset(align),
                    0,
                    "returned pointer {ptr:p} is not aligned to {align}"
                );

                let buf = std::slice::from_raw_parts_mut(ptr, size);
                for (idx, byte) in buf.iter_mut().enumerate() {
                    *byte = seed ^ (idx as u8);
                }
                for (idx, byte) in buf.iter().enumerate() {
                    assert_eq!(
                        *byte,
                        seed ^ (idx as u8),
                        "byte mismatch at offset {idx} for size={size}"
                    );
                }

                super::GLOBAL.dealloc(ptr, layout);

                let zeroed_ptr = super::GLOBAL.alloc_zeroed(layout);
                assert!(
                    !zeroed_ptr.is_null(),
                    "alloc_zeroed failed for size={size}, align={align}"
                );
                assert_eq!(
                    zeroed_ptr.align_offset(align),
                    0,
                    "returned zeroed pointer {zeroed_ptr:p} is not aligned to {align}"
                );
                let zeroed = std::slice::from_raw_parts(zeroed_ptr, size);
                assert!(
                    zeroed.iter().all(|&b| b == 0),
                    "alloc_zeroed returned non-zero bytes for size={size}"
                );

                super::GLOBAL.dealloc(zeroed_ptr, layout);
            }
        }
    }

    #[test]
    fn cross_thread_producer_consumer_allocation_waves() {
        struct CrossThreadBatch {
            wave: usize,
            producer_id: usize,
            item_idx: usize,
            labels: Vec<Arc<str>>,
            payload: Vec<u8>,
            metrics: Box<[u64; 128]>,
        }

        const WAVES: usize = 4;
        const PRODUCERS: usize = 4;
        const ITEMS_PER_PRODUCER: usize = 16;
        const PAYLOAD_SIZES: [usize; 4] = [64, 4 * 1024, 64 * 1024, 256 * 1024];

        for wave in 0..WAVES {
            let (tx, rx) = mpsc::channel::<CrossThreadBatch>();

            let consumer = thread::spawn(move || {
                let mut received = 0usize;
                let mut retained: Vec<CrossThreadBatch> = Vec::with_capacity(16);

                for batch in rx {
                    let expected_size = PAYLOAD_SIZES[batch.item_idx % PAYLOAD_SIZES.len()];
                    let expected_byte =
                        ((batch.wave * 31 + batch.producer_id * 7 + batch.item_idx) & 0xFF) as u8;
                    assert_eq!(batch.wave, wave);
                    assert_eq!(batch.labels.len(), 3);
                    assert_eq!(
                        batch.labels[0].as_ref(),
                        format!("provider-p{}", batch.producer_id)
                    );
                    assert_eq!(
                        batch.labels[1].as_ref(),
                        format!("model-w{}-i{}", batch.wave, batch.item_idx)
                    );
                    assert_eq!(batch.payload.len(), expected_size);
                    assert_eq!(batch.payload[0], expected_byte);
                    assert_eq!(batch.payload[expected_size / 2], expected_byte ^ 0x55);
                    assert_eq!(batch.payload[expected_size - 1], expected_byte ^ 0xAA);
                    assert_eq!(
                        batch.metrics[0],
                        (batch.wave as u64) * 1_000 + (batch.producer_id as u64) * 100
                    );
                    assert_eq!(batch.metrics[127], (batch.item_idx as u64) + 127);

                    retained.push(batch);
                    if retained.len() >= 16 {
                        // Drop a wave window of cross-thread allocations on the consumer thread.
                        retained.clear();
                    }
                    received += 1;
                }

                drop(retained);
                received
            });

            let mut producers = Vec::with_capacity(PRODUCERS);
            for producer_id in 0..PRODUCERS {
                let tx = tx.clone();
                producers.push(thread::spawn(move || {
                    for item_idx in 0..ITEMS_PER_PRODUCER {
                        let size = PAYLOAD_SIZES[item_idx % PAYLOAD_SIZES.len()];
                        let fill = ((wave * 31 + producer_id * 7 + item_idx) & 0xFF) as u8;
                        let mut payload = vec![fill; size];
                        payload[size / 2] = fill ^ 0x55;
                        payload[size - 1] = fill ^ 0xAA;

                        let labels = vec![
                            Arc::<str>::from(format!("provider-p{producer_id}")),
                            Arc::<str>::from(format!("model-w{wave}-i{item_idx}")),
                            Arc::<str>::from("session-shared"),
                        ];

                        let mut metrics = Box::new([0u64; 128]);
                        metrics[0] = (wave as u64) * 1_000 + (producer_id as u64) * 100;
                        metrics[127] = (item_idx as u64) + 127;

                        tx.send(CrossThreadBatch {
                            wave,
                            producer_id,
                            item_idx,
                            labels,
                            payload,
                            metrics,
                        })
                        .expect("consumer channel must remain open");
                    }
                }));
            }
            drop(tx);

            for handle in producers {
                handle.join().expect("producer thread panicked");
            }
            let total_received = consumer.join().expect("consumer thread panicked");
            assert_eq!(total_received, PRODUCERS * ITEMS_PER_PRODUCER);
        }
    }
}
