use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{Duration, Local, TimeZone};
use cpui::{Appearance, FontSet, Snapshot};
use cpui_test::{Harness, Role, Setup};
use token_trace::{
    ActiveTab, TokenPalette, TokenTraceApp, appearance_for_mode, build_app_fonts, build_cpui_theme,
    snapshot_cold_sidecars, verify_zero_sidecars_created,
};
use token_trace_core::{
    AnalyticsSnapshot, ContextCategoryUsage, ContextWindowUsage, HarnessId, NormalizedTokenUsage,
    RawRequestRecord, RequestScope, RequestStatus, ScanStats, ScopeFilter, SessionMetadata,
    SortColumn, SortDirection, SubSource, TimeRangePreset, TimingMetrics, UnitMode,
    build_snapshot_with_tz,
};
use token_trace_engine::{
    AppSettings, EngineProgress, IndexPhase, ResolvedTheme, ScanConfig, ScanCoordinator, ThemeMode,
    load_settings_from,
};
use token_trace_providers::{GoogleAntigravityProvider, HarnessProvider};

fn test_fonts_with_cjk() -> FontSet {
    let mut fonts = build_app_fonts();
    // Append cpui-test bundled Latin/Mono fonts as deterministic fallback behind Windows CJK fonts
    let bundled = cpui_test::fonts();
    fonts.ui.extend(bundled.ui);
    fonts.mono.extend(bundled.mono);
    fonts
}

fn make_harness_with_size(app: TokenTraceApp, width: u32, height: u32) -> Harness<TokenTraceApp> {
    let setup = Setup::new()
        .size(width, height)
        .scale(1.0)
        .theme(build_cpui_theme(ResolvedTheme::Light))
        .fonts(test_fonts_with_cjk());
    let mut h = Harness::with(setup, app);
    // Explicitly configure dual light/dark theme slots (preserving motion=0) and matching Appearance
    let mut light = build_cpui_theme(ResolvedTheme::Light);
    let mut dark = build_cpui_theme(ResolvedTheme::Dark);
    light.motion = 0.0;
    dark.motion = 0.0;
    h.ctx.set_themes(light, dark);
    h.ctx
        .set_appearance(appearance_for_mode(h.app.settings.theme));
    // Run a second frame so canvas sizes (frame-0 -> frame-1) settle completely
    h.frame();
    h
}

fn make_harness(app: TokenTraceApp) -> Harness<TokenTraceApp> {
    make_harness_with_size(app, 1540, 920)
}

/// Pure-Rust RFC 2083 PNG encoder using uncompressed zlib stored blocks so snapshots require
/// zero external image crates and can be visually inspected directly.
fn save_snapshot_png(base_dir: &Path, snapshot: &Snapshot, filename: &str) -> PathBuf {
    let dir = std::env::var_os("TOKEN_TRACE_UI_SNAPSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| base_dir.join("ui_snapshots"));
    std::fs::create_dir_all(&dir).expect("create ui_snapshots dir");
    let path = dir.join(filename);
    let bytes = encode_rgbx_as_png(snapshot.width, snapshot.height, &snapshot.pixels);
    std::fs::write(&path, bytes).expect("write snapshot png");
    path
}

fn encode_rgbx_as_png(width: u32, height: u32, pixels: &[u32]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw.push(0u8); // Filter type 0 (None)
        for x in 0..w {
            let p = pixels[y * w + x];
            raw.push(((p >> 16) & 0xff) as u8);
            raw.push(((p >> 8) & 0xff) as u8);
            raw.push((p & 0xff) as u8);
            raw.push(0xff);
        }
    }

    // Wrap raw scanlines in valid zlib stored blocks (no compression, instant & lossless)
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: FCHECK valid for 0x7801
    let mut offset = 0usize;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65535);
        let is_final = offset + chunk_len == raw.len();
        zlib.push(if is_final { 1 } else { 0 });
        let len_u16 = chunk_len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    let adler = adler32(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(kind);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xedb8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in bytes {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn assert_frame_non_blank(snap: &Snapshot) {
    assert!(snap.width > 0 && snap.height > 0);
    assert_eq!(snap.pixels.len(), (snap.width * snap.height) as usize);
    let first = snap.pixels[0];
    let distinct = snap.pixels.iter().filter(|&&p| p != first).count();
    assert!(
        distinct > 1000,
        "rendered frame appears blank/monochrome (distinct pixels = {distinct})"
    );
}

fn fixed_now() -> chrono::DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 6, 15, 16, 30, 0)
        .single()
        .unwrap()
}

/// Builds a rich multi-model, multi-project, subagent, compaction, cache-anomaly,
/// routing-variant, and buffered-tail fixture snapshot.
fn build_rich_fixture_snapshot() -> Arc<AnalyticsSnapshot> {
    let now = fixed_now();
    let now_ms = now.timestamp_millis();

    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-main-1"),
        SessionMetadata {
            conversation_id: Arc::from("conv-main-1"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("实现 Token Trace 桌面端图表与虚拟滚动表格")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("feat/desktop-ui")),
            source_path: Arc::from(
                r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db",
            ),
            ..Default::default()
        },
    );
    sessions.insert(
        Arc::from("conv-sub-1"),
        SessionMetadata {
            conversation_id: Arc::from("conv-sub-1"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("代码库研究: cpui 0.4.3 Canvas 与 Table 源码分析")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("feat/desktop-ui")),
            parent_conversation_id: Some(Arc::from("conv-main-1")),
            root_conversation_id: Some(Arc::from("conv-main-1")),
            subagent_type: Some(Arc::from("research")),
            source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-sub-1.db"),
            ..Default::default()
        },
    );
    sessions.insert(
        Arc::from("conv-cli-2"),
        SessionMetadata {
            conversation_id: Arc::from("conv-cli-2"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Cli),
            title: Some(Arc::from("重构增量 SQLite WAL 暂存与零侵入单元测试")),
            workspace_path: Some(Arc::from(r"D:\personal\token-trace")),
            git_branch: Some(Arc::from("main")),
            source_path: Arc::from(
                r"C:\Users\dev\.gemini\antigravity-cli\conversations\conv-cli-2.db",
            ),
            ..Default::default()
        },
    );
    sessions.insert(
        Arc::from("conv-api-3"),
        SessionMetadata {
            conversation_id: Arc::from("conv-api-3"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("排查流式输出尾部脉冲与缓存命中骤降")),
            workspace_path: Some(Arc::from(r"E:\services\inference-gateway")),
            git_branch: Some(Arc::from("fix/cache-drop")),
            source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-api-3.db"),
            ..Default::default()
        },
    );

    let mut raw = Vec::with_capacity(160);

    // 1. Healthy warm-cache turns in conv-main-1 (spread over recent hours + 2 variants)
    raw.push(Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-main-01"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-main-1"),
        execution_id: Some(Arc::from("exec-1")),
        provider_request_id: Some(Arc::from("req-001")),
        provider_response_id: Some(Box::from("resp-001")),
        gen_index: 0,
        timestamp_ms: now_ms - 5 * 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-main-1")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Neon (XHigh)"),
        model_enum: Some(1535),
        response_model: Some(Arc::from("gemini-4-neon-control")),
        response_model_full: Some(Arc::from("models/gemini-4-neon-control-202605")),
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: Some(Arc::from("priority")),
        tokens: NormalizedTokenUsage::from_raw(4_200, 48_600, 0, 2_450, 1_450, 1_000, true),
        timing: TimingMetrics {
            ttft_ms: Some(680),
            streaming_ms: Some(14_200),
            total_duration_ms: Some(14_880),
        },
        context_window: Some(ContextWindowUsage {
            used_tokens: 55_250,
            max_tokens: 1_000_000,
            categories: vec![
                ContextCategoryUsage {
                    label: Arc::from("系统指令与工具定义"),
                    tokens: 14_200,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: Arc::from("历史对话上下文"),
                    tokens: 34_400,
                    children: vec![
                        ContextCategoryUsage {
                            label: Arc::from("代码读取结果"),
                            tokens: 26_100,
                            children: vec![],
                        },
                        ContextCategoryUsage {
                            label: Arc::from("用户消息"),
                            tokens: 8_300,
                            children: vec![],
                        },
                    ],
                },
                ContextCategoryUsage {
                    label: Arc::from("本轮输出与思考"),
                    tokens: 6_650,
                    children: vec![],
                },
            ],
        }),
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![1, 2],
        source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db"),
        from_fallback: false,
    }));

    // 2. Cache Cleared anomaly (consecutive turn <= 180s later, same model, cache dropped to 0!)
    raw.push(Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-main-02"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-main-1"),
        execution_id: Some(Arc::from("exec-2")),
        provider_request_id: Some(Arc::from("req-002")),
        provider_response_id: Some(Box::from("resp-002")),
        gen_index: 1,
        timestamp_ms: now_ms - 4 * 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-main-1")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Neon (XHigh)"),
        model_enum: Some(1535),
        response_model: Some(Arc::from("gemini-4-neon-exp-04")),
        response_model_full: Some(Arc::from("models/gemini-4-neon-exp-04")),
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: Some(Arc::from("priority")),
        tokens: NormalizedTokenUsage::from_raw(54_800, 0, 0, 1_820, 920, 900, true),
        timing: TimingMetrics {
            ttft_ms: Some(1_950),
            streaming_ms: Some(11_400),
            total_duration_ms: Some(13_350),
        },
        context_window: None,
        status: RequestStatus::Success,
        retries: 1,
        error: None,
        retry_errors: vec![Box::from(
            "HTTP 429: transient backend rate limit, retried after 800ms",
        )],
        step_indices: vec![3],
        source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db"),
        from_fallback: false,
    }));

    // 3. Subagent request with Buffered Tail Flush + full ContextWindowUsage
    raw.push(Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-sub-buffered"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-sub-1"),
        execution_id: Some(Arc::from("exec-sub-1")),
        provider_request_id: Some(Arc::from("req-sub-01")),
        provider_response_id: Some(Box::from("resp-sub-01")),
        gen_index: 0,
        timestamp_ms: now_ms - 2 * 60_000,
        scope: RequestScope::Subagent,
        subagent_type: Some(Arc::from("research")),
        cascade_id: Some(Arc::from("conv-sub-1")),
        parent_cascade_id: Some(Arc::from("conv-main-1")),
        root_cascade_id: Some(Arc::from("conv-main-1")),
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Helium (High)"),
        model_enum: Some(1556),
        response_model: Some(Arc::from("gemini-4-helium-high")),
        response_model_full: Some(Arc::from("models/gemini-4-helium-high")),
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: Some(Arc::from("standard")),
        tokens: NormalizedTokenUsage::from_raw(3_150, 29_850, 1_200, 1_400, 820, 580, true),
        timing: TimingMetrics {
            ttft_ms: Some(11_800),
            streaming_ms: Some(250), // < 1500ms and < 6% of 12050ms with output >= 500 -> Buffered Tail!
            total_duration_ms: Some(12_050),
        },
        context_window: Some(ContextWindowUsage {
            used_tokens: 35_600,
            max_tokens: 200_000,
            categories: vec![
                ContextCategoryUsage {
                    label: Arc::from("系统提示"),
                    tokens: 6_200,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: Arc::from("文件检索内容"),
                    tokens: 29_400,
                    children: vec![],
                },
            ],
        }),
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![1],
        source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-sub-1.db"),
        from_fallback: false,
    }));

    // 4. Context Compaction request
    raw.push(Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-compaction-01"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-main-1"),
        execution_id: Some(Arc::from("exec-comp")),
        provider_request_id: Some(Arc::from("req-comp-01")),
        provider_response_id: Some(Box::from("resp-comp-01")),
        gen_index: 2,
        timestamp_ms: now_ms - 60_000,
        scope: RequestScope::Compaction,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-main-1")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Carbon (High)"),
        model_enum: Some(1427),
        response_model: Some(Arc::from("gemini-4-carbon-high")),
        response_model_full: None,
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: None,
        tokens: NormalizedTokenUsage::from_raw(12_400, 38_000, 0, 1_120, 0, 1_120, true),
        timing: TimingMetrics {
            ttft_ms: Some(420),
            streaming_ms: Some(4_800),
            total_duration_ms: Some(5_220),
        },
        context_window: None,
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![10],
        source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db"),
        from_fallback: false,
    }));

    // 5. Cross-family Mismatch + Error request in CLI session
    raw.push(Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-cli-mismatch"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Cli,
        conversation_id: Arc::from("conv-cli-2"),
        execution_id: Some(Arc::from("exec-cli-1")),
        provider_request_id: Some(Arc::from("req-cli-01")),
        provider_response_id: Some(Box::from("resp-cli-01")),
        gen_index: 0,
        timestamp_ms: now_ms - 3 * 3_600_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: None,
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Claude Opus 4.6"),
        model_enum: None,
        response_model: Some(Arc::from("gemini-2.5-flash")),
        response_model_full: Some(Arc::from("models/gemini-2.5-flash-fallback")),
        api_provider: Some(Arc::from("anthropic-bridge")),
        service_tier: None,
        tokens: NormalizedTokenUsage::from_raw(8_400, 18_200, 0, 960, 260, 700, true),
        timing: TimingMetrics {
            ttft_ms: Some(1_120),
            streaming_ms: Some(6_100),
            total_duration_ms: Some(7_220),
        },
        context_window: None,
        status: RequestStatus::Error,
        retries: 2,
        error: Some(Box::from(
            "Upstream stream terminated unexpectedly (DEADLINE_EXCEEDED)",
        )),
        retry_errors: vec![
            Box::from("attempt 1: 503 Service Unavailable"),
            Box::from("attempt 2: DEADLINE_EXCEEDED"),
        ],
        step_indices: vec![1],
        source_path: Arc::from(r"C:\Users\dev\.gemini\antigravity-cli\conversations\conv-cli-2.db"),
        from_fallback: false,
    }));

    // 6. Spread rich historical telemetry across the last 40 days for charts, heatmap & health matrix
    let models = [
        ("Gemini Neon (XHigh)", "gemini-4-neon-control", 1535u32),
        ("Gemini Neon (XHigh)", "gemini-4-neon-exp-04", 1535u32),
        ("Gemini Helium (High)", "gemini-4-helium-high", 1556u32),
        ("Claude Opus 4.6", "claude-opus-4-6-202604", 0u32),
        ("Gemini Carbon (High)", "gemini-4-carbon-high", 1427u32),
    ];
    let convs = [
        ("conv-main-1", SubSource::Desktop),
        ("conv-cli-2", SubSource::Cli),
        ("conv-api-3", SubSource::Desktop),
    ];

    for day in 0..38i64 {
        let turns = 2 + (day % 4);
        for t in 0..turns {
            let idx = (day as usize * 7 + t as usize) % models.len();
            let (req_m, resp_m, menum) = models[idx];
            let (cid, sub) = convs[(day as usize + t as usize) % convs.len()];
            let ts = (now - Duration::days(day) - Duration::hours(1 + t * 2)).timestamp_millis();
            let uncached = 1_800 + ((day as u64 * 317 + t as u64 * 541) % 7_000);
            let cached = 16_000 + ((day as u64 * 1_913 + t as u64 * 2_411) % 62_000);
            let thinking = 400 + ((day as u64 * 197 + t as u64 * 313) % 1_900);
            let visible = 350 + ((day as u64 * 131 + t as u64 * 271) % 1_400);
            let out = thinking + visible;
            let ttft = 380 + ((day as u64 * 73 + t as u64 * 119) % 1_650);
            let stream = 4_200 + ((day as u64 * 419 + t as u64 * 733) % 18_500);
            let is_err = day % 11 == 3 && t == 0;

            raw.push(Arc::new(RawRequestRecord {
                event_id: Arc::from(format!("ev-hist-d{day}-t{t}")),
                harness: HarnessId::GoogleAntigravity,
                sub_source: sub,
                conversation_id: Arc::from(cid),
                execution_id: Some(Arc::from(format!("exec-h-{day}-{t}"))),
                provider_request_id: Some(Arc::from(format!("pr-{day}-{t}"))),
                provider_response_id: Some(Box::from(format!("ps-{day}-{t}"))),
                gen_index: (day * 10 + t) as u32,
                timestamp_ms: ts,
                scope: RequestScope::Primary,
                subagent_type: None,
                cascade_id: Some(Arc::from(cid)),
                parent_cascade_id: None,
                root_cascade_id: None,
                fork_source_cascade_id: None,
                requested_model: Arc::from(req_m),
                model_enum: (menum > 0).then_some(menum),
                response_model: Some(Arc::from(resp_m)),
                response_model_full: None,
                api_provider: Some(Arc::from("google-antigravity")),
                service_tier: Some(Arc::from("standard")),
                tokens: NormalizedTokenUsage::from_raw(
                    uncached, cached, 0, out, thinking, visible, true,
                ),
                timing: TimingMetrics {
                    ttft_ms: Some(ttft),
                    streaming_ms: Some(stream),
                    total_duration_ms: Some(ttft + stream),
                },
                context_window: None,
                status: if is_err {
                    RequestStatus::Error
                } else {
                    RequestStatus::Success
                },
                retries: u32::from(is_err),
                error: is_err.then(|| Box::from("Transient 502 Bad Gateway")),
                retry_errors: vec![],
                step_indices: vec![],
                source_path: Arc::from(format!(
                    r"C:\Users\dev\.gemini\antigravity\conversations\{cid}.db"
                )),
                from_fallback: false,
            }));
        }
    }

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let stats = ScanStats {
        duration_ms: 42,
        total_sources: 48,
        cached_sources: 46,
        parsed_sources: 2,
        failed_sources: 0,
        staged_wal_sources: 1,
        warm_cache_hit: false,
    };

    Arc::new(build_snapshot_with_tz(
        raw,
        sessions,
        &detected,
        stats,
        vec![],
        &Local,
    ))
}

#[test]
fn overview_dark_light_units_variants_cross_filters_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let settings = AppSettings {
        theme: ThemeMode::Dark,
        unit_mode: UnitMode::Km,
        custom_scan_paths: vec![],
        default_time_range: TimeRangePreset::Last30d,
        ..Default::default()
    };

    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        settings,
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);
    assert!(h.ctx.theme().is_dark());

    // Verify Dark Overview rendered cleanly & capture snapshot for visual inspection
    assert_frame_non_blank(h.snapshot());
    let dark_png = save_snapshot_png(dir.path(), h.snapshot(), "overview_dark.png");
    assert!(dark_png.is_file());

    // Verify KPIs, Token Composition, Trend Chart, Heatmap, Health Timeline, and Model Breakdown exist
    assert!(h.find(Role::Label, "请求次数").is_some());
    assert!(h.find(Role::Label, "累计 Token").is_some());
    assert!(h.find(Role::Label, "生成速度 & TTFT").is_some());
    assert!(h.find(Role::Label, "预估等效费用").is_some());
    assert!(h.find(Role::Label, "Token 构成与缓存效率").is_some());

    // Expand multi-variant model `Gemini Neon (XHigh)` and verify ↳ responseModel rows appear
    h.app
        .expanded_models
        .insert("Gemini Neon (XHigh)".to_string());
    h.frame();
    assert!(
        h.find(Role::Label, "↳ gemini-4-neon-control").is_some(),
        "expanded model row must reveal ↳ gemini-4-neon-control variant"
    );
    assert!(
        h.find(Role::Label, "↳ gemini-4-neon-exp-04").is_some(),
        "expanded model row must reveal ↳ gemini-4-neon-exp-04 variant"
    );

    // Scroll Overview down to capture bottom half (Health Timeline, Model/Project Cards, Breakdown Table)
    h.scroll_at((760.0, 500.0), 0.0, 760.0);
    h.frame();
    save_snapshot_png(dir.path(), h.snapshot(), "overview_bottom_dark.png");
    h.scroll_at((760.0, 500.0), 0.0, -760.0);
    h.frame();

    // Switch compact unit K/M -> 万/亿 & cycle Dark -> System -> Light theme live!
    h.click(Role::RadioButton, "万/亿");
    assert_eq!(h.app.settings.unit_mode, UnitMode::WanYi);
    h.click(Role::Button, "深色");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(!h.ctx.theme().is_dark());

    h.click(Role::Button, "跟随系统");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Light);
    assert_eq!(h.ctx.appearance(), Appearance::Light);
    assert!(!h.ctx.theme().is_dark());

    // Confirm settings.json persisted live changes
    let persisted = load_settings_from(&settings_path);
    assert_eq!(persisted.theme, ThemeMode::Light);
    assert_eq!(persisted.unit_mode, UnitMode::WanYi);

    // Capture Light Overview snapshot with 万/亿 units
    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(dir.path(), h.snapshot(), "overview_light.png");

    // Cross-filter synchronization: apply model + project filters, remove model chip, verify project stays!
    h.app.filter.model = Some("Gemini Neon (XHigh)".to_string());
    h.app.filter.project = Some("work/token-trace".to_string());
    h.app.rebuild_view_slice();
    h.frame();
    assert!(!h.app.view.filtered_indices.is_empty());
    assert!(h.find(Role::Label, "模型: Gemini Neon (XHigh)").is_some());
    assert!(h.find(Role::Label, "项目: work/token-trace").is_some());

    // Remove only the model constraint and ensure project + 30天 remain synced across tabs
    h.app.filter.model = None;
    h.app.rebuild_view_slice();
    h.frame();
    assert!(h.find(Role::Label, "模型: Gemini Neon (XHigh)").is_none());
    assert!(h.find(Role::Label, "项目: work/token-trace").is_some());
    assert_eq!(h.app.filter.time_range, TimeRangePreset::Last30d);

    // Settings sheet: add custom scan path & verify persistence + cache reset
    h.click(Role::Button, "设置");
    h.frame();
    assert!(h.find(Role::Label, "自定义扫描目录").is_some());
    h.app
        .add_custom_scan_path(PathBuf::from(r"D:\extra\antigravity"));
    h.frame();
    let persisted2 = load_settings_from(&settings_path);
    assert_eq!(
        persisted2.custom_scan_paths,
        vec![PathBuf::from(r"D:\extra\antigravity")]
    );
    h.app.trigger_reset_cache();
    h.app.remove_custom_scan_path(0);
    h.frame();
    let persisted3 = load_settings_from(&settings_path);
    assert!(persisted3.custom_scan_paths.is_empty());
}

#[test]
fn sidebar_and_25_harness_catalog_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // Sidebar displays All Harnesses + Google Antigravity + Desktop/CLI sub-sources, NOT 24 planned items
    assert!(h.find(Role::Link, "全部 Harness").is_some());
    assert!(h.find(Role::Link, "Google Antigravity").is_some());
    assert!(h.find(Role::Link, "Desktop (App)").is_some());
    assert!(h.find(Role::Link, "CLI 终端").is_some());
    assert!(h.find(Role::Link, "Claude Code").is_none());

    // Open `支持列表 (1 / 25)` modal sheet and verify all 3 categories + sample harnesses
    h.click(Role::Button, "支持列表 (1 / 25)");
    h.frame();
    assert!(h.find(Role::Label, "CLI 与终端 AI Harness (14)").is_some());
    assert!(h.find(Role::Label, "AI IDE 与桌面客户端 (6)").is_some());
    assert!(h.find(Role::Label, "IDE 扩展与插件 Harness (5)").is_some());
    assert!(h.find(Role::Label, "Claude Code").is_some());
    assert!(h.find(Role::Label, "Cursor").is_some());
    assert!(h.find(Role::Label, "Cline").is_some());

    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(dir.path(), h.snapshot(), "harness_catalog_sheet.png");
}

#[test]
fn all_four_contextual_empty_and_loading_states() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");

    // 1. State 1: Initial background indexing progress
    {
        let app = TokenTraceApp::new_indexing_headless(
            EngineProgress {
                phase: IndexPhase::Parsing,
                total_sources: 220,
                processed_sources: 88,
                cached_sources: 64,
                parsed_sources: 24,
            },
            settings_path.clone(),
        );
        let h = make_harness(app);
        assert!(h.find(Role::Label, "正在索引本地遥测数据").is_some());
        assert_frame_non_blank(h.snapshot());
    }

    // 2. State 2: Active Harness not detected
    {
        let empty_snap = Arc::new(AnalyticsSnapshot::default());
        let app = TokenTraceApp::with_snapshot(
            empty_snap,
            AppSettings::default(),
            settings_path.clone(),
            Some(fixed_now().timestamp_millis()),
        );
        let h = make_harness(app);
        assert!(
            h.find(Role::Label, "未检测到 Google Antigravity 本地数据")
                .is_some()
        );
        assert!(h.find(Role::Button, "配置自定义扫描目录").is_some());
        assert_frame_non_blank(h.snapshot());
    }

    // 3. State 3: Zero requests in `今日`, while historical records exist -> 1-click 30天 switch!
    {
        let snap = build_rich_fixture_snapshot();
        // Advance clock by 2 days so `今日` is empty while 30d/All have rich history
        let future_ms = (fixed_now() + Duration::days(2)).timestamp_millis();
        let app = TokenTraceApp::with_snapshot(
            snap,
            AppSettings {
                default_time_range: TimeRangePreset::Today,
                ..Default::default()
            },
            settings_path.clone(),
            Some(future_ms),
        );
        let mut h = make_harness(app);
        assert!(h.app.view.filtered_indices.is_empty());
        assert!(h.app.view.has_records_outside_time_range);
        assert!(h.find(Role::Button, "切换至近 30 天").is_some());
        assert!(h.find(Role::Button, "切换至全部时间").is_some());

        h.click(Role::Button, "切换至近 30 天");
        h.frame();
        assert_eq!(h.app.filter.time_range, TimeRangePreset::Last30d);
        assert!(!h.app.view.filtered_indices.is_empty());
    }

    // 4. State 4: Zero matches for active search filter -> 1-click 重置全部筛选!
    {
        let snap = build_rich_fixture_snapshot();
        let mut app = TokenTraceApp::with_snapshot(
            snap,
            AppSettings {
                default_time_range: TimeRangePreset::All,
                ..Default::default()
            },
            settings_path,
            Some(fixed_now().timestamp_millis()),
        );
        app.filter.search_query = "nonexistent-keyword-xyz-999".to_string();
        app.rebuild_view_slice();
        let mut h = make_harness(app);
        assert!(h.find(Role::Label, "当前筛选条件无匹配请求").is_some());
        assert!(h.find(Role::Button, "重置全部筛选").is_some());

        h.click(Role::Button, "重置全部筛选");
        h.frame();
        assert!(h.app.filter.search_query.is_empty());
        assert!(!h.app.view.filtered_indices.is_empty());
    }
}

#[test]
fn requests_table_50k_virtualization_detail_sheet_live_selection_and_export() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");

    // Part A: Rich fixture Requests Table + Slide-Over Detail Sheet + Live Selection Anchor + Export
    let snap = build_rich_fixture_snapshot();
    let mut app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    app.active_tab = ActiveTab::Requests;
    let mut h = make_harness(app);
    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(dir.path(), h.snapshot(), "requests_table.png");

    // Verify clicking a data row opens the sheet, dismissing leaves it selected,
    // clicking the EXACT SAME already-selected row re-opens the sheet,
    // and clicking a sortable column header sorts without opening the sheet!
    let first_row_center = h.all(Role::Row)[0].center();
    h.click_at(first_row_center);
    h.frame();
    assert!(
        h.find(Role::Label, "Token 精确明细").is_some(),
        "clicking a table row must open request-detail sheet"
    );
    let clicked_event = h.app.selected_event_id.clone();
    assert!(clicked_event.is_some());

    // Dismiss sheet via close button; selection stays anchored on row 0
    h.click(Role::Button, "关闭 (Esc)");
    h.frame();
    assert!(h.find(Role::Label, "Token 精确明细").is_none());
    assert_eq!(h.app.selected_event_id, clicked_event);

    // Re-click the EXACT SAME already-selected row -> sheet MUST re-open!
    let same_row_center = h.all(Role::Row)[0].center();
    h.click_at(same_row_center);
    h.frame();
    assert!(
        h.find(Role::Label, "Token 精确明细").is_some(),
        "clicking an already-selected row must re-open request-detail sheet"
    );

    // Dismiss sheet, then click sortable column header `预估费用` -> sorts without opening sheet
    h.click(Role::Button, "关闭 (Esc)");
    h.frame();
    h.click(Role::ColumnHeader, "预估费用");
    h.frame();
    assert_eq!(h.app.sort.column, SortColumn::EstimatedCost);
    assert!(
        h.find(Role::Label, "Token 精确明细").is_none(),
        "clicking a sortable column header must not open request-detail sheet"
    );
    // Restore default timestamp sort for subsequent subagent assertions
    h.app.sort.column = SortColumn::Timestamp;
    h.app.sort.direction = SortDirection::Desc;
    h.app.rebuild_view_slice();
    h.frame();

    // Select the buffered-tail subagent request (`ev-sub-buffered`) and open right-side detail sheet
    let sub_row = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-sub-buffered")
        .expect("subagent row present");
    h.app.select_row(Some(sub_row));
    h.app.pending_open_dialog = Some("request-detail");
    h.frame();
    h.frame();

    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(dir.path(), h.snapshot(), "request_detail_sheet.png");

    // Verify exact comma-formatted token counts, context window, and buffered-tail notice
    assert!(h.find(Role::Label, "Token 精确明细").is_some());
    assert!(h.find(Role::Label, "3,150").is_some());
    assert!(h.find(Role::Label, "29,850").is_some());
    assert!(
        h.find(Role::Label, "上下文窗口占用 (Context Window)")
            .is_some()
    );
    assert!(h.find(Role::Button, "过滤父会话").is_some());

    // Step Next / Prev in detail sheet
    let orig_ev = h.app.selected_event_id.clone().unwrap();
    h.click(Role::Button, "下一条");
    h.frame();
    assert_ne!(h.app.selected_event_id.as_deref(), Some(orig_ev.as_str()));
    h.click(Role::Button, "上一条");
    h.frame();
    assert_eq!(h.app.selected_event_id.as_deref(), Some(orig_ev.as_str()));

    // Verify live background prepend preserves selection anchored on `ev-sub-buffered`!
    let old_row_idx = h.app.selected_row.unwrap();
    let mut updated_raw: Vec<Arc<RawRequestRecord>> =
        snap.requests.iter().map(|r| Arc::clone(&r.raw)).collect();
    for k in 0..5 {
        let mut newer = (*updated_raw[0]).clone();
        newer.event_id = Arc::from(format!("ev-live-prepend-{k}"));
        newer.timestamp_ms = fixed_now().timestamp_millis() + (k as i64 + 1) * 10_000;
        updated_raw.push(Arc::new(newer));
    }
    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let updated_snap = Arc::new(build_snapshot_with_tz(
        updated_raw,
        snap.sessions.clone(),
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));
    h.app.apply_snapshot(updated_snap);
    h.frame();
    assert_eq!(
        h.app.selected_event_id.as_deref(),
        Some("ev-sub-buffered"),
        "live prepend must remain anchored to exact event_id"
    );
    assert_eq!(
        h.app.selected_row,
        Some(old_row_idx + 5),
        "numeric index must advance by the 5 prepended newer rows"
    );

    // Scroll right-side detail sheet down to reveal Session & Provenance card, then click `过滤父会话`
    h.scroll_at((1100.0, 500.0), 0.0, 420.0);
    h.frame();
    h.click(Role::Button, "过滤父会话");
    h.frame();
    assert_eq!(h.app.filter.conversation_id.as_deref(), Some("conv-main-1"));
    assert!(!h.app.view.filtered_indices.is_empty());

    // Verify CSV & JSON export honor active filters and sort order!
    h.app.filter.reset_non_time_filters();
    h.app.filter.scope = ScopeFilter::ErrorOrRetry;
    h.app.sort.column = SortColumn::UncachedInput;
    h.app.sort.direction = SortDirection::Desc;
    h.app.rebuild_view_slice();

    let expected_count = h.app.view.filtered_indices.len();
    assert!(expected_count >= 2);
    let csv_path = dir.path().join("filtered.csv");
    let json_path = dir.path().join("filtered.json");
    assert_eq!(
        h.app.export_filtered_csv_to(&csv_path).unwrap(),
        expected_count
    );
    assert_eq!(
        h.app.export_filtered_json_to(&json_path).unwrap(),
        expected_count
    );

    let csv_text = std::fs::read_to_string(&csv_path).unwrap();
    // Header + expected_count lines
    assert_eq!(csv_text.lines().count(), expected_count + 1);
    let json_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
    let arr = json_val.as_array().unwrap();
    assert_eq!(arr.len(), expected_count);
    // Verify descending uncached_input sort order in exported JSON
    for pair in arr.windows(2) {
        let a = pair[0]["uncached_input_tokens"].as_u64().unwrap();
        let b = pair[1]["uncached_input_tokens"].as_u64().unwrap();
        assert!(
            a >= b,
            "exported JSON must preserve active sort order ({a} >= {b})"
        );
    }

    // Part B: 50,000-row Virtualized Table Stress Test (must render smoothly in milliseconds!)
    let mut bulk_raw = Vec::with_capacity(50_000);
    let base_ts = fixed_now().timestamp_millis();
    let bulk_model: Arc<str> = Arc::from("Gemini Neon (XHigh)");
    let bulk_resp: Arc<str> = Arc::from("gemini-4-neon-control");
    let bulk_path: Arc<str> = Arc::from("bulk.db");
    for i in 0..50_000u32 {
        bulk_raw.push(Arc::new(RawRequestRecord {
            event_id: Arc::from(format!("ev-50k-{i}")),
            harness: HarnessId::GoogleAntigravity,
            sub_source: if i % 5 == 0 {
                SubSource::Cli
            } else {
                SubSource::Desktop
            },
            conversation_id: Arc::from(format!("conv-{}", i / 20)),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: i % 20,
            timestamp_ms: base_ts - (i as i64) * 5_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: None,
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::clone(&bulk_model),
            model_enum: Some(1535),
            response_model: Some(Arc::clone(&bulk_resp)),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1200, 9800, 0, 450, 200, 250, true),
            timing: TimingMetrics {
                ttft_ms: Some(450),
                streaming_ms: Some(3600),
                total_duration_ms: Some(4050),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::clone(&bulk_path),
            from_fallback: false,
        }));
    }
    let bulk_snap = Arc::new(build_snapshot_with_tz(
        bulk_raw,
        HashMap::new(),
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));
    let mut bulk_app = TokenTraceApp::with_snapshot(
        bulk_snap,
        AppSettings {
            default_time_range: TimeRangePreset::All,
            ..Default::default()
        },
        settings_path,
        Some(base_ts),
    );
    bulk_app.active_tab = ActiveTab::Requests;
    assert_eq!(bulk_app.view.filtered_indices.len(), 50_000);

    let t0 = std::time::Instant::now();
    let bulk_h = make_harness(bulk_app);
    let render_elapsed = t0.elapsed();
    assert_frame_non_blank(bulk_h.snapshot());
    let materialized_rows = bulk_h.all(Role::Row).len();
    assert!(
        materialized_rows > 0 && materialized_rows < 120,
        "50,000-row virtual list must remain strictly virtualized inside horizontal scroll (materialized {materialized_rows} rows)"
    );
    assert!(
        render_elapsed.as_secs() < 5,
        "50k-row virtual table took too long: {render_elapsed:?}"
    );
}

#[test]
fn real_local_antigravity_end_to_end_zero_sidecars_warm_cache_and_ui_snapshot() {
    let provider = GoogleAntigravityProvider::new();
    let roots = provider.discover_roots(&[]);
    if roots.is_empty() {
        // CI host without local Antigravity installation: skip gracefully
        return;
    }

    let root_paths: Vec<PathBuf> = roots.iter().map(|r| r.root_path.clone()).collect();
    let pre_sidecars = snapshot_cold_sidecars(&root_paths);

    // Use isolated temp cache dir so test validates true cold -> warm transition cleanly
    let cache_dir = tempfile::tempdir().unwrap();
    let cfg = ScanConfig {
        cache_dir: cache_dir.path().to_path_buf(),
        custom_paths: vec![],
        include_default_roots: true,
    };

    // 1. Cold scan over real local `~/.gemini/antigravity`
    let mut cold_coord = ScanCoordinator::new(cfg.clone());
    let cold_snap = cold_coord.run_incremental_scan(|_| {});
    let verified_cold = verify_zero_sidecars_created(&pre_sidecars)
        .expect("zero -wal/-shm/-journal sidecars may be created in ~/.gemini/antigravity");
    assert!(
        !cold_snap.requests.is_empty(),
        "expected non-zero requests from host Antigravity corpus"
    );

    // 2. Warm reload using fresh ScanCoordinator reading persisted `index-v1.bin`
    let mut warm_coord = ScanCoordinator::new(cfg);
    let warm_snap = warm_coord.run_incremental_scan(|_| {});
    verify_zero_sidecars_created(&pre_sidecars).expect("zero sidecars after warm reload");

    println!(
        "Real local Antigravity E2E: requests={}, sessions={}, verified_cold_dbs={}, cold={}ms, warm={}ms (cached={}, parsed={})",
        warm_snap.requests.len(),
        warm_snap.sessions.len(),
        verified_cold,
        cold_snap.scan_stats.duration_ms,
        warm_snap.scan_stats.duration_ms,
        warm_snap.scan_stats.cached_sources,
        warm_snap.scan_stats.parsed_sources,
    );

    // Note: if Antigravity itself is actively writing a conversation DB right now during this agent
    // run, 1 active WAL file may legitimately be dirty; verify the overwhelming majority hit cache!
    assert!(
        warm_snap.scan_stats.cached_sources > 0,
        "warm scan must reuse persisted disk cache entries"
    );
    if warm_snap.scan_stats.parsed_sources == 0 {
        assert!(
            warm_snap.scan_stats.duration_ms < 300,
            "pure warm-cache startup exceeded 300ms target: {}ms",
            warm_snap.scan_stats.duration_ms
        );
    }

    // 3. Render real local dataset headless in `cpui-test` and save PNG for visual review!
    let settings_path = cache_dir.path().join("settings.json");
    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&warm_snap),
        AppSettings {
            theme: ThemeMode::Dark,
            unit_mode: UnitMode::Km,
            custom_scan_paths: vec![],
            default_time_range: TimeRangePreset::Last30d,
            ..Default::default()
        },
        settings_path,
        None,
    );
    let mut h = make_harness(app);
    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(cache_dir.path(), h.snapshot(), "real_local_overview.png");

    // Also render Tab 2 (Requests) over real local dataset
    h.app.active_tab = ActiveTab::Requests;
    h.frame();
    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(cache_dir.path(), h.snapshot(), "real_local_requests.png");
}

#[test]
fn default_system_theme_falls_back_to_light_and_tracks_live_os_appearance() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings::default(),
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    assert_eq!(app.settings.theme, ThemeMode::System);

    // Start without manually calling ctx.set_themes/set_appearance so frame 0 proves
    // App::ui()'s pending_theme_sync installs both slots + Appearance::System cleanly.
    let setup = Setup::new()
        .size(1540, 920)
        .scale(1.0)
        .fonts(test_fonts_with_cjk());
    let mut h = Harness::with(setup, app);
    h.frame();

    // Undetected / default OS appearance deterministically resolves to Light
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(!h.ctx.theme().is_dark());
    assert_eq!(h.ctx.theme().background, TokenPalette::light().window_bg);
    assert!(h.find(Role::Button, "跟随系统").is_some());
    let light_pixels = h.snapshot().pixels.clone();

    // Live OS switch to Dark updates both cpui theme and rendered TokenPalette while keeping System
    h.ctx.set_system_dark(true);
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(h.ctx.theme().is_dark());
    assert_eq!(h.ctx.theme().background, TokenPalette::dark().window_bg);
    assert!(h.find(Role::Button, "跟随系统").is_some());
    let dark_pixels = h.snapshot().pixels.clone();
    assert_ne!(
        light_pixels, dark_pixels,
        "live OS dark transition must re-render frame with dark palette"
    );

    // Live OS switch back to Light restores Light palette while keeping System preference
    h.ctx.set_system_dark(false);
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(!h.ctx.theme().is_dark());
    assert_eq!(h.ctx.theme().background, TokenPalette::light().window_bg);

    // Explicit Dark mode ignores subsequent OS Light updates
    h.app.set_theme_mode(ThemeMode::Dark);
    h.frame();
    h.ctx.set_system_dark(false);
    h.frame();
    assert!(h.ctx.theme().is_dark());

    // Explicit Light mode ignores subsequent OS Dark updates
    h.app.set_theme_mode(ThemeMode::Light);
    h.frame();
    h.ctx.set_system_dark(true);
    h.frame();
    assert!(!h.ctx.theme().is_dark());
}

#[test]
fn three_way_topbar_and_settings_theme_switching_persists() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings::default(),
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);
    // Simulate OS in Dark mode so System -> Light -> Dark -> System shows clear palette changes
    h.ctx.set_system_dark(true);
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert!(h.ctx.theme().is_dark());

    // Topbar 3-way cycle: 跟随系统 -> 浅色 -> 深色 -> 跟随系统
    h.click(Role::Button, "跟随系统");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Light);
    assert_eq!(h.ctx.appearance(), Appearance::Light);
    assert!(!h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::Light);

    h.click(Role::Button, "浅色");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Dark);
    assert_eq!(h.ctx.appearance(), Appearance::Dark);
    assert!(h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::Dark);

    h.click(Role::Button, "深色");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::System);

    // Settings sheet 3-way segmented control: 跟随系统 / 浅色 / 深色
    h.click(Role::Button, "设置");
    h.frame();
    assert!(
        h.find(
            Role::Label,
            "默认跟随系统深浅色；无法识别系统主题时自动使用浅色"
        )
        .is_some()
    );
    assert_frame_non_blank(h.snapshot());
    save_snapshot_png(dir.path(), h.snapshot(), "settings_sheet_theme.png");

    h.click(Role::RadioButton, "浅色");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Light);
    assert!(!h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::Light);

    h.click(Role::RadioButton, "深色");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Dark);
    assert!(h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::Dark);

    h.click(Role::RadioButton, "跟随系统");
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::System);
    assert_eq!(h.ctx.appearance(), Appearance::System);
    assert!(h.ctx.theme().is_dark());
    assert_eq!(load_settings_from(&settings_path).theme, ThemeMode::System);
}

#[test]
fn topbar_renders_brand_logo_image_and_fits_minimum_window_width() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    for (width, height) in [(1360u32, 860u32), (1024u32, 680u32)] {
        let app = TokenTraceApp::with_snapshot(
            Arc::clone(&snap),
            AppSettings::default(),
            settings_path.clone(),
            Some(fixed_now().timestamp_millis()),
        );
        let mut h = make_harness_with_size(app, width, height);
        assert_frame_non_blank(h.snapshot());

        let logo = h
            .find(Role::Image, "Token Trace")
            .expect("topbar must render Role::Image with alt 'Token Trace'");
        let logo_rect = logo.rect();
        assert!(
            (logo_rect.w - 24.0).abs() < 1.0 && (logo_rect.h - 24.0).abs() < 1.0,
            "brand logo image should render at 24x24, got {}x{}",
            logo_rect.w,
            logo_rect.h
        );
        let expected_version_badge = concat!("v", env!("CARGO_PKG_VERSION"));
        assert!(
            h.find(Role::Label, expected_version_badge).is_some(),
            "topbar version badge must display {expected_version_badge}"
        );

        let theme_btn = h
            .find(Role::Button, "跟随系统")
            .expect("topbar 跟随系统 button must be present");
        let settings_btn = h
            .find(Role::Button, "设置")
            .expect("topbar 设置 button must be present");
        assert!(
            theme_btn.rect().x + theme_btn.rect().w <= width as f32,
            "跟随系统 button overflowed {width}px window width: {:?}",
            theme_btn.rect()
        );
        assert!(
            settings_btn.rect().x + settings_btn.rect().w <= width as f32,
            "设置 button overflowed {width}px window width: {:?}",
            settings_btn.rect()
        );

        // Verify the button is genuinely clickable at this viewport width
        h.click(Role::Button, "跟随系统");
        h.frame();
        assert_eq!(h.app.settings.theme, ThemeMode::Light);
    }
}

struct LoopbackUpdateTestServer {
    base_url: String,
    tgz_hits: Arc<std::sync::atomic::AtomicUsize>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackUpdateTestServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&str) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static,
    {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        listener.set_nonblocking(true).expect("set_nonblocking");
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");
        let tgz_hits = Arc::new(AtomicUsize::new(0));
        let tgz_hits_clone = Arc::clone(&tgz_hits);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_clone = Arc::clone(&shutdown);
        let handler = Arc::new(handler);

        let handle = std::thread::spawn(move || {
            while !shutdown_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 1024];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&chunk[..n]);
                                    if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 8192
                                    {
                                        break;
                                    }
                                }
                            }
                        }
                        let req_str = String::from_utf8_lossy(&buf);
                        let path = req_str
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.ends_with(".tgz") {
                            tgz_hits_clone.fetch_add(1, Ordering::SeqCst);
                        }
                        let (code, ctype, body) = handler(path);
                        let reason = match code {
                            200 => "OK",
                            404 => "Not Found",
                            _ => "Error",
                        };
                        let header = format!(
                            "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url,
            tgz_hits,
            shutdown,
            handle: Some(handle),
        }
    }

    fn tgz_download_hits(&self) -> usize {
        self.tgz_hits.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for LoopbackUpdateTestServer {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn wait_until_updater_idle_or_settled(
    h: &mut Harness<TokenTraceApp>,
    predicate: impl Fn(&TokenTraceApp) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if h.app.poll_updater_events() {
            h.frame();
        }
        if predicate(&h.app) {
            h.frame();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.app.poll_updater_events();
    h.frame();
    assert!(
        predicate(&h.app),
        "timed out waiting for updater state transition; current state = {:?}",
        h.app.update_state
    );
}

#[test]
fn settings_sheet_auto_update_switch_persists_and_manual_check_updates_status() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use std::sync::Mutex;
    use token_trace::{UpdateUiState, UpdaterEndpoints};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let remote_version = Arc::new(Mutex::new("0.1.1".to_string()));
    let remote_version_srv = Arc::clone(&remote_version);
    let sample_integrity = format!("sha512-{}", BASE64_STANDARD.encode([0x5Au8; 64]));
    let int_srv = sample_integrity.clone();

    let primary = LoopbackUpdateTestServer::start(move |path| {
        if path == "/@token-trace/win32-x64/latest" {
            let ver = remote_version_srv.lock().unwrap().clone();
            (
                200,
                "application/json",
                format!(
                    r#"{{"version":"{ver}","dist":{{"tarball":"http://127.0.0.1:9/pkg.tgz","integrity":"{int_srv}"}}}}"#
                )
                .into_bytes(),
            )
        } else {
            (404, "application/json", b"{}".to_vec())
        }
    });
    let mirror = LoopbackUpdateTestServer::start(|_| (500, "application/json", b"{}".to_vec()));

    let mut app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings::default(),
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    app.updater.config_mut().endpoints =
        UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
    app.updater.config_mut().package_name = Some("@token-trace/win32-x64".to_string());
    app.updater.config_mut().running_version = "0.1.1".to_string();

    let mut h = make_harness(app);

    // Open Settings sheet and inspect `软件更新` section.
    h.click(Role::Button, "设置");
    h.frame();
    assert!(h.find(Role::Label, "软件更新").is_some());
    assert!(h.find(Role::Label, "未检查").is_some());
    assert!(h.app.settings.auto_check_updates);

    // Toggle `自动检查更新` switch off -> persists immediately to settings.json.
    h.click(Role::Switch, "自动检查更新");
    h.frame();
    assert!(!h.app.settings.auto_check_updates);
    assert!(!load_settings_from(&settings_path).auto_check_updates);

    // Toggle back on -> persists immediately.
    h.click(Role::Switch, "自动检查更新");
    h.frame();
    assert!(h.app.settings.auto_check_updates);
    assert!(load_settings_from(&settings_path).auto_check_updates);

    // 1. Click `立即检查更新` when server reports current version -> status shows `已是最新版本`.
    h.click(Role::Button, "立即检查更新");
    h.frame();
    wait_until_updater_idle_or_settled(&mut h, |app| {
        matches!(app.update_state, UpdateUiState::UpToDate)
    });
    assert!(h.find(Role::Label, "已是最新版本").is_some());
    assert_eq!(primary.tgz_download_hits(), 0);

    // 2. Bump remote version to 0.2.0 and click `立即检查更新` again -> shows `发现新版本 v0.2.0` + `更新至 v0.2.0` button!
    *remote_version.lock().unwrap() = "0.2.0".to_string();
    h.click(Role::Button, "立即检查更新");
    h.frame();
    wait_until_updater_idle_or_settled(&mut h, |app| {
        matches!(app.update_state, UpdateUiState::Available(_))
    });
    assert!(h.find(Role::Label, "发现新版本 v0.2.0").is_some());
    assert!(h.find(Role::Button, "更新至 v0.2.0").is_some());
    assert_eq!(
        primary.tgz_download_hits(),
        0,
        "checking for update must never download .tgz automatically"
    );
}

#[test]
fn topbar_update_capsule_is_non_intrusive_and_fits_1024x680_minimum_width() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use token_trace::{RegistrySource, ReleaseInfo, UpdateUiState};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let release = ReleaseInfo {
        version: "0.2.0".to_string(),
        package_name: "@token-trace/win32-x64".to_string(),
        tarball_url: "http://127.0.0.1:9/pkg.tgz".to_string(),
        integrity: format!("sha512-{}", BASE64_STANDARD.encode([0x11u8; 64])),
        expected_sha512: [0x11u8; 64],
        source: RegistrySource::Primary,
    };

    for (width, height) in [(1360u32, 860u32), (1024u32, 680u32)] {
        let mut app = TokenTraceApp::with_snapshot(
            Arc::clone(&snap),
            AppSettings::default(),
            settings_path.clone(),
            Some(fixed_now().timestamp_millis()),
        );
        app.update_state = UpdateUiState::Available(release.clone());

        let mut h = make_harness_with_size(app, width, height);
        assert_frame_non_blank(h.snapshot());

        // No unsolicited modal opens automatically when an update is detected.
        assert!(
            h.find(Role::Button, "下载并重启更新").is_none(),
            "detecting an update must NOT open an unsolicited modal dialog"
        );

        let update_btn = h
            .find(Role::Button, "有新版本 v0.2.0")
            .expect("titlebar update capsule must be visible");
        let theme_btn = h
            .find(Role::Button, "跟随系统")
            .expect("titlebar 跟随系统 button must be visible");
        let settings_btn = h
            .find(Role::Button, "设置")
            .expect("titlebar 设置 button must be visible");

        assert!(
            update_btn.rect().x >= 0.0 && update_btn.rect().x + update_btn.rect().w <= width as f32,
            "update capsule overflowed {width}px width: {:?}",
            update_btn.rect()
        );
        assert!(
            theme_btn.rect().x + theme_btn.rect().w <= width as f32,
            "theme button overflowed {width}px width: {:?}",
            theme_btn.rect()
        );
        assert!(
            settings_btn.rect().x + settings_btn.rect().w <= width as f32,
            "settings button overflowed {width}px width: {:?}",
            settings_btn.rect()
        );

        // Verify all three controls are genuinely clickable at this viewport size.
        h.click(Role::Button, "跟随系统");
        h.frame();
        assert_eq!(h.app.settings.theme, ThemeMode::Light);

        h.click(Role::Button, "设置");
        h.frame();
        assert!(h.find(Role::Label, "软件更新").is_some());
        h.click(Role::Button, "完成");
        h.frame();

        h.click(Role::Button, "有新版本 v0.2.0");
        h.frame();
        // Clicking the update capsule opens the confirmation dialog without downloading yet.
        assert!(h.find(Role::Button, "下载并重启更新").is_some());
    }
}

struct MockProcessLauncher {
    launched: std::sync::Mutex<Vec<token_trace::RelaunchTarget>>,
}

impl MockProcessLauncher {
    fn new() -> Self {
        Self {
            launched: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn targets(&self) -> Vec<token_trace::RelaunchTarget> {
        self.launched.lock().unwrap().clone()
    }
}

impl token_trace::ProcessLauncher for MockProcessLauncher {
    fn launch(&self, target: &token_trace::RelaunchTarget) -> Result<(), String> {
        self.launched.lock().unwrap().push(target.clone());
        Ok(())
    }
}

fn build_synthetic_host_tgz(new_exe_bytes: &[u8]) -> (Vec<u8>, String, [u8; 64]) {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use sha2::{Digest, Sha512};
    use std::io::Write;
    use token_trace::UpdaterPlatform;

    let mut tar_builder = tar::Builder::new(Vec::new());
    let mut append_file = |path: &str, mode: u32, data: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        tar_builder.append_data(&mut header, path, data).unwrap();
    };

    match UpdaterPlatform::current() {
        UpdaterPlatform::Windows => {
            append_file("package/bin/token-trace.exe", 0o755, new_exe_bytes);
        }
        UpdaterPlatform::MacOs => {
            append_file(
                "package/Token Trace.app/Contents/Info.plist",
                0o644,
                b"<plist>0.2.0</plist>",
            );
            append_file(
                "package/Token Trace.app/Contents/MacOS/token-trace",
                0o755,
                new_exe_bytes,
            );
        }
        UpdaterPlatform::Linux => {
            append_file("package/bin/token-trace", 0o755, new_exe_bytes);
        }
    }

    let tar_bytes = tar_builder.into_inner().unwrap();
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&tar_bytes).unwrap();
    let tgz = gz.finish().unwrap();
    let sha: [u8; 64] = Sha512::digest(&tgz).into();
    let integrity = format!("sha512-{}", BASE64_STANDARD.encode(sha));
    (tgz, integrity, sha)
}

#[test]
fn update_dialog_end_to_end_click_to_download_verify_hot_swap_relaunch_and_integrity_retry() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use token_trace::{
        InstallOptions, InstallPaths, RegistrySource, RelaunchTarget, ReleaseInfo,
        UpdateApplyContext, UpdateUiState, UpdaterEndpoints, UpdaterPlatform,
    };

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    // Prepare isolated fake installed binary/bundle for the current OS inside TempDir.
    let (current_exe, expected_relaunch) = match UpdaterPlatform::current() {
        UpdaterPlatform::Windows => {
            let app_dir = dir.path().join("installed-win");
            std::fs::create_dir_all(&app_dir).unwrap();
            let exe = app_dir.join("token-trace.exe");
            std::fs::write(&exe, b"old-binary-v0.1.1").unwrap();
            (exe.clone(), RelaunchTarget::Executable(exe))
        }
        UpdaterPlatform::MacOs => {
            let bundle = dir.path().join("Applications").join("Token Trace.app");
            let macos = bundle.join("Contents").join("MacOS");
            std::fs::create_dir_all(&macos).unwrap();
            std::fs::write(
                bundle.join("Contents").join("Info.plist"),
                b"<plist>0.1.1</plist>",
            )
            .unwrap();
            let exe = macos.join("token-trace");
            std::fs::write(&exe, b"old-binary-v0.1.1").unwrap();
            (exe, RelaunchTarget::MacOsBundle(bundle))
        }
        UpdaterPlatform::Linux => {
            let app_dir = dir.path().join("installed-linux");
            std::fs::create_dir_all(&app_dir).unwrap();
            let exe = app_dir.join("token-trace");
            std::fs::write(&exe, b"old-binary-v0.1.1").unwrap();
            (exe.clone(), RelaunchTarget::Executable(exe))
        }
    };

    let (valid_tgz, integrity, expected_sha) = build_synthetic_host_tgz(b"new-binary-v0.2.0");
    let mut tampered_tgz = valid_tgz.clone();
    tampered_tgz[0] ^= 0xFF;

    // First download returns tampered bytes (triggering SHA-512 failure + retry UI);
    // second download returns the valid archive (passing SHA-512 -> hot-swap -> mock relaunch).
    let attempt = Arc::new(AtomicUsize::new(0));
    let attempt_srv = Arc::clone(&attempt);
    let tampered_srv = tampered_tgz.clone();
    let valid_srv = valid_tgz.clone();
    let primary = LoopbackUpdateTestServer::start(move |path| {
        if path == "/token-trace-0.2.0.tgz" {
            let n = attempt_srv.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                (200, "application/octet-stream", tampered_srv.clone())
            } else {
                (200, "application/octet-stream", valid_srv.clone())
            }
        } else {
            (404, "application/json", b"{}".to_vec())
        }
    });
    let mirror = LoopbackUpdateTestServer::start(|_| (500, "application/json", b"{}".to_vec()));

    let release = ReleaseInfo {
        version: "0.2.0".to_string(),
        package_name: "@token-trace/win32-x64".to_string(),
        tarball_url: format!("{}/token-trace-0.2.0.tgz", primary.base_url),
        integrity,
        expected_sha512: expected_sha,
        source: RegistrySource::Primary,
    };

    let launcher = Arc::new(MockProcessLauncher::new());
    let mut app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings::default(),
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    app.updater.config_mut().endpoints =
        UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
    app.updater.config_mut().running_version = "0.1.1".to_string();
    app.updater.config_mut().apply_context = Some(UpdateApplyContext {
        current_exe: current_exe.clone(),
        platform: UpdaterPlatform::current(),
        staging_root: dir.path().join("stage"),
        install_paths: InstallPaths::for_test_root(dir.path()),
        install_options: InstallOptions {
            quiet: true,
            run_macos_codesign: false,
        },
        launcher: launcher.clone(),
    });
    app.update_state = UpdateUiState::Available(release.clone());

    let mut h = make_harness(app);

    // 1. Before clicking titlebar capsule, zero bytes downloaded and dialog is closed.
    assert_eq!(primary.tgz_download_hits(), 0);
    assert!(h.find(Role::Button, "下载并重启更新").is_none());

    // 2. Render intermediate Downloading & Verifying visual states to verify progress bar & status text.
    h.click(Role::Button, "有新版本 v0.2.0");
    h.frame();
    assert!(h.find(Role::Label, "v0.1.1 → v0.2.0").is_some());
    assert!(h.find(Role::Button, "下载并重启更新").is_some());
    assert_eq!(primary.tgz_download_hits(), 0);

    h.app.update_state = UpdateUiState::Downloading {
        release: release.clone(),
        downloaded_bytes: 2 * 1024 * 1024,
        total_bytes: Some(4 * 1024 * 1024),
    };
    h.frame();
    assert!(
        h.find(Role::Label, "已下载 2.00 MB / 4.00 MB (50%)")
            .is_some()
    );

    h.app.update_state = UpdateUiState::VerifyingAndApplying {
        release: release.clone(),
    };
    h.frame();
    assert!(
        h.find(Role::Label, "正在校验 SHA-512 完整性并替换应用文件…")
            .is_some()
    );

    // 3. Restore Available state and click `下载并重启更新` -> first attempt hits tampered bytes!
    h.app.update_state = UpdateUiState::Available(release);
    h.frame();
    h.click(Role::Button, "下载并重启更新");
    h.frame();

    wait_until_updater_idle_or_settled(&mut h, |app| {
        matches!(app.update_state, UpdateUiState::Failed { .. })
    });
    assert_eq!(primary.tgz_download_hits(), 1);
    assert!(!h.app.restart_requested);
    assert!(h.find(Role::Label, "更新失败").is_some());
    assert!(h.find(Role::Button, "重试").is_some());
    assert!(h.find(Role::Button, "关闭").is_some());
    assert_eq!(
        std::fs::read(&current_exe).unwrap(),
        b"old-binary-v0.1.1",
        "failed SHA-512 check must leave installed binary untouched"
    );
    assert!(launcher.targets().is_empty());

    // 4. Click `重试` -> second download returns valid `.tgz` -> SHA-512 passes -> hot-swap -> mock relaunch!
    h.click(Role::Button, "重试");
    h.frame();

    wait_until_updater_idle_or_settled(&mut h, |app| app.restart_requested);
    assert_eq!(primary.tgz_download_hits(), 2);
    assert!(matches!(
        h.app.update_state,
        UpdateUiState::Restarting { .. }
    ));
    assert_eq!(std::fs::read(&current_exe).unwrap(), b"new-binary-v0.2.0");
    assert_eq!(launcher.targets(), vec![expected_relaunch]);
}

#[test]
fn active_tab_persists_across_launches_and_drill_downs() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    // 1. Legacy settings.json without `last_active_tab` defaults cleanly to Overview
    std::fs::write(
        &settings_path,
        r#"{"theme":"Light","unit_mode":"Km","default_time_range":"Last30d"}"#,
    )
    .unwrap();
    let legacy_settings = load_settings_from(&settings_path);
    assert_eq!(legacy_settings.last_active_tab, ActiveTab::Overview);

    let app1 = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        legacy_settings,
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h1 = make_harness(app1);
    assert_eq!(h1.app.active_tab, ActiveTab::Overview);
    assert!(h1.find(Role::Label, "请求次数").is_some());

    // 2. Click `请求追踪` in titlebar -> updates in-memory state and persists to settings.json
    h1.click(Role::Tab, "请求追踪");
    h1.frame();
    assert_eq!(h1.app.active_tab, ActiveTab::Requests);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );

    // 3. Relaunch with persisted settings.json -> opens directly on `请求追踪`
    let relaunched_settings = load_settings_from(&settings_path);
    let app2 = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        relaunched_settings,
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h2 = make_harness(app2);
    assert_eq!(h2.app.active_tab, ActiveTab::Requests);
    assert!(h2.find(Role::Label, "请求次数").is_none());

    // 4. Switch back to `数据概览` -> persists Overview
    h2.click(Role::Tab, "数据概览");
    h2.frame();
    assert_eq!(h2.app.active_tab, ActiveTab::Overview);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Overview
    );

    // 5. Drill down from Overview into `请求追踪` via an expanded variant row click -> persists Requests
    h2.app
        .expanded_models
        .insert("Gemini Neon (XHigh)".to_string());
    h2.frame();
    h2.scroll_at((760.0, 500.0), 0.0, 1200.0);
    h2.frame();
    let variant_label = h2
        .find(Role::Label, "↳ gemini-4-neon-control")
        .expect("expanded variant row must be visible after scrolling");
    h2.click_at(variant_label.center());
    h2.frame();
    assert_eq!(h2.app.active_tab, ActiveTab::Requests);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );
}

fn rect_has_purple_thinking_pixels(snap: &Snapshot, rect: cpui::Rect) -> bool {
    let x0 = (rect.x.floor().max(0.0) as u32).min(snap.width);
    let y0 = (rect.y.floor().max(0.0) as u32).min(snap.height);
    let x1 = ((rect.x + rect.w).ceil().max(0.0) as u32).min(snap.width);
    let y1 = ((rect.y + rect.h).ceil().max(0.0) as u32).min(snap.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = snap.pixels[(y * snap.width + x) as usize];
            let r = ((p >> 16) & 0xff) as i32;
            let g = ((p >> 8) & 0xff) as i32;
            let b = (p & 0xff) as i32;
            // Light theme `#7C3AED` (124, 58, 237) / Dark theme `#A78BFA` (167, 139, 250):
            // Purple blends have distinctly higher blue AND higher red than green.
            if b - g >= 24 && r - g >= 8 {
                return true;
            }
        }
    }
    false
}

#[test]
fn requests_variable_height_purple_thinking_column_resize_and_no_project_text() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let now_ms = fixed_now().timestamp_millis();

    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-compact"),
        SessionMetadata {
            conversation_id: Arc::from("conv-compact"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("紧凑追踪列表回归会话")),
            workspace_path: Some(Arc::from(r"E:\hidden-parent\hidden-project")),
            git_branch: Some(Arc::from("feat/never-in-list")),
            source_path: Arc::from("compact.db"),
            ..Default::default()
        },
    );

    // Build 4 chronological turns (displayed newest-first in Timestamp Desc order):
    // Row 3 (oldest): High-cache primer so Row 2 triggers Cache Cleared anomaly on a Matched model!
    // Row 2: Matched (`Gemini Helium (XHigh)` -> `gemini-4-helium`) WITH thinking_tokens = 80, output_tokens = 100,
    //        ttft_ms = 640, AND `缓存清空` anomaly badge -> MUST still be compact 1 line!
    // Row 1: Matched (`Gemini Carbon (High)` -> `gemini-4-carbon`) WITH output_tokens = 120, thinking_tokens = 0 ->
    //        renders `120` alone with NO `/` and NO `思` prefix!
    // Row 0 (newest): Variant (`Gemini Neon (XHigh)` -> `gemini-4-neon-control`) -> MUST expand to 2 lines!
    let raws = vec![
        // Primer turn (row 3)
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-primer"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-compact"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 0,
            timestamp_ms: now_ms - 4 * 60_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-compact")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Helium (XHigh)"),
            model_enum: Some(1559),
            response_model: Some(Arc::from("gemini-4-helium")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1_000, 40_000, 0, 200, 50, 150, true),
            timing: TimingMetrics {
                ttft_ms: Some(500),
                streaming_ms: Some(2_000),
                total_duration_ms: Some(2_500),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("compact.db"),
            from_fallback: false,
        }),
        // Matched row WITH thinking=80, output=100, ttft=640, AND Cache Cleared anomaly (row 2)
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-matched-rich"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-compact"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 1,
            timestamp_ms: now_ms - 3 * 60_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-compact")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Helium (XHigh)"),
            model_enum: Some(1559),
            response_model: Some(Arc::from("gemini-4-helium")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(41_000, 0, 0, 100, 80, 20, true),
            timing: TimingMetrics {
                ttft_ms: Some(640),
                streaming_ms: Some(1_600),
                total_duration_ms: Some(2_240),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("compact.db"),
            from_fallback: false,
        }),
        // Matched row WITH output=120, thinking=0 (row 1)
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-matched-no-think"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-compact"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 2,
            timestamp_ms: now_ms - 2 * 60_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-compact")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Carbon (High)"),
            model_enum: Some(1427),
            response_model: Some(Arc::from("gemini-4-carbon")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(2_000, 18_000, 0, 120, 0, 120, true),
            timing: TimingMetrics {
                ttft_ms: Some(320),
                streaming_ms: Some(1_200),
                total_duration_ms: Some(1_520),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("compact.db"),
            from_fallback: false,
        }),
        // Variant row (`gemini-4-neon-control`) (row 1)
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-variant"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-compact"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 3,
            timestamp_ms: now_ms - 60_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-compact")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: Some(1535),
            response_model: Some(Arc::from("gemini-4-neon-control")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(2_000, 18_000, 0, 300, 150, 150, true),
            timing: TimingMetrics {
                ttft_ms: Some(450),
                streaming_ms: Some(2_400),
                total_duration_ms: Some(2_850),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("compact.db"),
            from_fallback: false,
        }),
        // Mismatch row (`Gemini Neon (XHigh)` -> `gemini-4-hydrogen`) (row 0)
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-mismatch"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-compact"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 4,
            timestamp_ms: now_ms - 30_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-compact")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: Some(1535),
            response_model: Some(Arc::from("gemini-4-hydrogen")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(2_000, 18_000, 0, 260, 0, 260, true),
            timing: TimingMetrics {
                ttft_ms: Some(410),
                streaming_ms: Some(2_000),
                total_duration_ms: Some(2_410),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("compact.db"),
            from_fallback: false,
        }),
    ];

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let snap = Arc::new(build_snapshot_with_tz(
        raws,
        sessions,
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));

    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            theme: ThemeMode::Light,
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Requests,
            ..Default::default()
        },
        settings_path,
        Some(now_ms),
    );
    let mut h = make_harness(app);

    // 1. Verify renamed headers: `会话` (not `会话 / 项目`) and `输出(含思考)` (with purple `含思考`)
    let time_header = h
        .find(Role::ColumnHeader, "时间")
        .expect("time column header must exist");
    assert!(h.find(Role::ColumnHeader, "会话").is_some());
    assert!(h.find(Role::ColumnHeader, "会话 / 项目").is_none());
    let output_header = h
        .find(Role::ColumnHeader, "输出(含思考)")
        .expect("`输出(含思考)` column header must exist");
    assert!(
        rect_has_purple_thinking_pixels(h.snapshot(), output_header.rect()),
        "header `输出(含思考)` must render `含思考` in purple thinking color"
    );
    assert!(
        !rect_has_purple_thinking_pixels(h.snapshot(), time_header.rect()),
        "ordinary header `时间` should not contain purple thinking pixels"
    );

    // 2. Confirm row order & verify `ev-matched-rich` has Cache Cleared + Matched routing
    assert_eq!(h.app.view.filtered_indices.len(), 5);
    let idx_mismatch = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-mismatch")
        .unwrap();
    let idx_variant = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-variant")
        .unwrap();
    let idx_no_think = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-matched-no-think")
        .unwrap();
    let idx_matched_rich = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-matched-rich")
        .unwrap();
    let matched_rich_rec = h
        .app
        .snapshot
        .request_by_id(h.app.view.filtered_indices[idx_matched_rich])
        .unwrap();
    assert_eq!(
        matched_rich_rec.routing_status,
        token_trace_core::RoutingStatus::Matched
    );
    assert!(
        matched_rich_rec.cache_anomaly.is_some(),
        "ev-matched-rich must carry an active cache anomaly badge"
    );

    // 3. Verify variable row heights: Matched row (even with thinking + TTFT + cache anomaly) < Variant & Mismatch rows!
    let rows = h.all(Role::Row);
    assert_eq!(rows.len(), 5);
    let mismatch_rect = rows[idx_mismatch].rect();
    let variant_rect = rows[idx_variant].rect();
    let no_think_rect = rows[idx_no_think].rect();
    let matched_rich_rect = rows[idx_matched_rich].rect();
    assert!(
        matched_rich_rect.h < variant_rect.h,
        "Matched row with thinking+TTFT+anomaly (h={}) must stay shorter than Variant row (h={})",
        matched_rich_rect.h,
        variant_rect.h
    );
    assert!(
        matched_rich_rect.h < mismatch_rect.h,
        "Matched row with thinking+TTFT+anomaly (h={}) must stay shorter than Mismatch row (h={})",
        matched_rich_rect.h,
        mismatch_rect.h
    );
    assert!(
        (matched_rich_rect.h - no_think_rect.h).abs() < 1.5,
        "Matched row with thinking+TTFT+anomaly (h={}) must remain single-line height matching plain Matched row (h={})",
        matched_rich_rect.h,
        no_think_rect.h
    );
    // Variant & Mismatch line 2 appear; Matched responseModel is suppressed
    assert!(h.find(Role::Label, "↳ gemini-4-neon-control").is_some());
    assert!(h.find(Role::Label, "↳ gemini-4-hydrogen").is_some());
    assert!(h.find(Role::Label, "gemini-4-helium").is_none());
    assert!(h.find(Role::Label, "↳ gemini-4-helium").is_none());

    // 4. Verify `输出(含思考)` cell rendering: `100/80` with purple `80` and NO `思` prefix,
    //    and `120` alone with NO `/` when thinking_tokens == 0
    let labels = h.all(Role::Label);
    assert!(
        !labels
            .iter()
            .any(|el| el.name().is_some_and(|n| n.starts_with('思'))),
        "output column must no longer render legacy `思` prefix"
    );
    let within_rect = |el: &cpui_test::Element, row: cpui::Rect| {
        let r = el.rect();
        r.y >= row.y - 1.0 && (r.y + r.h) <= (row.y + row.h + 1.0)
    };
    let think_80 = labels
        .iter()
        .find(|el| el.name() == Some("80") && within_rect(el, matched_rich_rect))
        .expect("matched_rich row must show purple thinking count `80`");
    assert!(
        labels
            .iter()
            .any(|el| el.name() == Some("100") && within_rect(el, matched_rich_rect)),
        "matched_rich row must show output count `100`"
    );
    assert!(
        labels
            .iter()
            .any(|el| el.name() == Some("/") && within_rect(el, matched_rich_rect)),
        "matched_rich row must separate output and thinking with `/`"
    );
    assert!(
        rect_has_purple_thinking_pixels(h.snapshot(), think_80.rect()),
        "thinking share `80` must render in purple thinking color"
    );

    assert!(
        labels
            .iter()
            .any(|el| el.name() == Some("120") && within_rect(el, no_think_rect)),
        "no-thinking row must show `120`"
    );
    assert!(
        !labels
            .iter()
            .any(|el| el.name() == Some("/") && within_rect(el, no_think_rect)),
        "no-thinking row must omit `/` when thinking_tokens == 0"
    );

    // 5. Verify `会话` column omits project/branch text from list rows
    assert!(
        !labels.iter().any(|el| el.name().is_some_and(|n| {
            n.contains("hidden-parent/hidden-project") || n.contains("feat/never-in-list")
        })),
        "requests list must not render project label or git branch inside `会话` rows"
    );

    // 6. Verify header sorting works without opening the detail sheet
    h.click(Role::ColumnHeader, "输出(含思考)");
    h.frame();
    assert_eq!(h.app.sort.column, SortColumn::OutputTokens);
    assert!(
        h.find(Role::Label, "Token 精确明细").is_none(),
        "sorting `输出(含思考)` must not open request detail sheet"
    );

    // 7. Verify column width dragging & double-click reset on `模型` column splitter
    let model_header_before = h.find(Role::ColumnHeader, "模型").unwrap().rect().w;
    let splitter = h
        .find(Role::Splitter, "模型")
        .expect("model column resize handle must exist");
    let start = splitter.center();
    h.drag_at(start, (start.0 + 60.0, start.1));
    h.frame();
    let model_header_after = h.find(Role::ColumnHeader, "模型").unwrap().rect().w;
    assert!(
        model_header_after > model_header_before + 30.0,
        "dragging column splitter must widen column ({model_header_before} -> {model_header_after})"
    );
    assert!(h.app.table_column_widths[2] > model_header_before + 30.0);

    // Double-click resets custom width to default sentinel (-1.0)
    h.double_click(Role::Splitter, "模型");
    h.frame();
    assert!(h.app.table_column_widths[2] < 0.0);

    // 8. Verify keyboard navigation (`Key::Down` + `Key::Enter`) opens Request Detail sheet
    h.key(cpui::Key::Down);
    h.frame();
    assert_eq!(h.app.selected_row, Some(0));
    h.key(cpui::Key::Enter);
    h.frame();
    assert!(
        h.find(Role::Label, "Token 精确明细").is_some(),
        "pressing Enter on a selected row must open request-detail sheet"
    );
}

#[test]
fn detail_sheet_omits_zero_value_fields_and_always_shows_project_with_workspace_path() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let now_ms = fixed_now().timestamp_millis();

    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-detail-zero"),
        SessionMetadata {
            conversation_id: Arc::from("conv-detail-zero"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("请求详情零值过滤测试会话")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("main")),
            source_path: Arc::from(r"C:\data\conv-detail-zero.db"),
            ..Default::default()
        },
    );

    // Request 1 (newest, row 0): Partial-zero request with unknown cost, cache_read=0, cache_write=0,
    // thinking=0, zero + positive context categories, and ttft_ms=Some(0).
    let partial_zero = Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-partial-zero"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-detail-zero"),
        execution_id: None,
        provider_request_id: None,
        provider_response_id: None,
        gen_index: 1,
        timestamp_ms: now_ms - 10_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-detail-zero")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("my-unmapped-custom-model"),
        model_enum: None,
        response_model: None,
        response_model_full: None,
        api_provider: Some(Arc::from("custom-provider")),
        service_tier: None,
        tokens: NormalizedTokenUsage::from_raw(1_500, 0, 0, 250, 0, 250, true),
        timing: TimingMetrics {
            ttft_ms: Some(0),
            streaming_ms: Some(2_000),
            total_duration_ms: Some(2_000),
        },
        context_window: Some(ContextWindowUsage {
            used_tokens: 1_750,
            max_tokens: 200_000,
            categories: vec![
                ContextCategoryUsage {
                    label: Arc::from("系统提示"),
                    tokens: 1_250,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: Arc::from("零值空分类"),
                    tokens: 0,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: Arc::from("全零父分类"),
                    tokens: 0,
                    children: vec![ContextCategoryUsage {
                        label: Arc::from("全零子分类"),
                        tokens: 0,
                        children: vec![],
                    }],
                },
                ContextCategoryUsage {
                    label: Arc::from("含正子项分类"),
                    tokens: 0,
                    children: vec![
                        ContextCategoryUsage {
                            label: Arc::from("零值兄弟子项"),
                            tokens: 0,
                            children: vec![],
                        },
                        ContextCategoryUsage {
                            label: Arc::from("正值子项"),
                            tokens: 500,
                            children: vec![],
                        },
                    ],
                },
            ],
        }),
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![],
        source_path: Arc::from(r"C:\data\conv-detail-zero.db"),
        from_fallback: false,
    });

    // Request 2 (row 1): All-zero aborted request (0 tokens, $0.00 cost, 0ms timing, 0-used context window).
    let all_zero = Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-all-zero"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-detail-zero"),
        execution_id: None,
        provider_request_id: None,
        provider_response_id: None,
        gen_index: 0,
        timestamp_ms: now_ms - 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-detail-zero")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Neon (XHigh)"),
        model_enum: Some(1535),
        response_model: None,
        response_model_full: None,
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: None,
        tokens: NormalizedTokenUsage::from_raw(0, 0, 0, 0, 0, 0, true),
        timing: TimingMetrics {
            ttft_ms: Some(0),
            streaming_ms: None,
            total_duration_ms: Some(0),
        },
        context_window: Some(ContextWindowUsage {
            used_tokens: 0,
            max_tokens: 200_000,
            categories: vec![ContextCategoryUsage {
                label: Arc::from("空分类"),
                tokens: 0,
                children: vec![],
            }],
        }),
        status: RequestStatus::Canceled,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![],
        source_path: Arc::from(r"C:\data\conv-detail-zero.db"),
        from_fallback: false,
    });

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let snap = Arc::new(build_snapshot_with_tz(
        vec![partial_zero, all_zero],
        sessions,
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));

    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Requests,
            ..Default::default()
        },
        settings_path,
        Some(now_ms),
    );
    let mut h = make_harness(app);

    // 1. Inspect partial-zero request (row 0)
    let partial_idx = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-partial-zero")
        .unwrap();
    h.app.select_row(Some(partial_idx));
    h.app.pending_open_dialog = Some("request-detail");
    h.frame();
    h.frame();

    // Summary: unknown cost must NOT show `等效费用`
    assert!(
        !h.all(Role::Label)
            .iter()
            .any(|el| el.name().is_some_and(|n| n.starts_with("等效费用"))),
        "unknown/$0.00 cost must omit `等效费用` in Summary"
    );

    // Token Breakdown: positive rows shown, zero rows & 0.0% cache hit rate omitted
    assert!(h.find(Role::Label, "Token 精确明细").is_some());
    assert!(
        !h.all(Role::Label)
            .iter()
            .any(|el| el.name().is_some_and(|n| n.starts_with("缓存命中率 "))),
        "0.0% cache hit rate without anomaly must be omitted from Token Breakdown header"
    );
    assert!(h.find(Role::Label, "未缓存输入 (Uncached Input)").is_some());
    assert!(h.find(Role::Label, "可见输出 (Visible Output)").is_some());
    assert!(h.find(Role::Label, "总计 (Grand Total)").is_some());
    assert!(h.find(Role::Label, "缓存读取 (Cache Read)").is_none());
    assert!(h.find(Role::Label, "缓存写入 (Cache Write)").is_none());
    assert!(h.find(Role::Label, "思考链 (Thinking)").is_none());

    // Context Window: positive categories shown, zero-only categories recursively omitted
    assert!(
        h.find(Role::Label, "上下文窗口占用 (Context Window)")
            .is_some()
    );
    assert!(h.find(Role::Label, "系统提示").is_some());
    assert!(h.find(Role::Label, "含正子项分类").is_some());
    assert!(h.find(Role::Label, "正值子项").is_some());
    assert!(h.find(Role::Label, "零值空分类").is_none());
    assert!(h.find(Role::Label, "全零父分类").is_none());
    assert!(h.find(Role::Label, "全零子分类").is_none());
    assert!(h.find(Role::Label, "零值兄弟子项").is_none());

    // Timing Forensics: `ttft_ms == 0` omitted while positive Streaming/Total/Speed tiles remain
    assert!(h.find(Role::Label, "时延与吞吐量诊断").is_some());
    assert!(h.find(Role::Label, "首字延迟 (TTFT)").is_none());
    assert!(h.find(Role::Label, "流式时长 (Streaming)").is_some());
    assert!(h.find(Role::Label, "总耗时 (Total)").is_some());
    assert!(h.find(Role::Label, "展示速度").is_some());

    // Scroll detail sheet down to Provenance card: BOTH `项目` and `工作区路径` MUST render!
    h.scroll_at((1100.0, 500.0), 0.0, 600.0);
    h.frame();
    assert!(h.find(Role::Label, "会话与工作区溯源").is_some());
    assert!(h.find(Role::Label, "项目").is_some());
    assert!(h.find(Role::Label, "work/token-trace").is_some());
    assert!(h.find(Role::Label, "工作区路径").is_some());
    assert!(h.find(Role::Label, r"E:\work\token-trace").is_some());

    // 2. Step to all-zero aborted request (`ev-all-zero`): Token, Context, Timing cards + `等效费用` all omitted!
    let zero_idx = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-all-zero")
        .unwrap();
    h.app.select_row(Some(zero_idx));
    h.frame();
    assert!(
        !h.all(Role::Label)
            .iter()
            .any(|el| el.name().is_some_and(|n| n.starts_with("等效费用"))),
        "$0.00 cost on zero-token request must omit `等效费用`"
    );
    assert!(h.find(Role::Label, "Token 精确明细").is_none());
    assert!(
        h.find(Role::Label, "上下文窗口占用 (Context Window)")
            .is_none()
    );
    assert!(h.find(Role::Label, "时延与吞吐量诊断").is_none());
    // Summary & Provenance (with both `项目` and `工作区路径`) remain visible!
    assert!(h.find(Role::Label, "会话与工作区溯源").is_some());
    assert!(h.find(Role::Label, "项目").is_some());
    assert!(h.find(Role::Label, "工作区路径").is_some());
}

fn rect_has_green_success_pixels(snap: &Snapshot, rect: cpui::Rect) -> bool {
    let x0 = (rect.x.floor().max(0.0) as u32).min(snap.width);
    let y0 = (rect.y.floor().max(0.0) as u32).min(snap.height);
    let x1 = ((rect.x + rect.w).ceil().max(0.0) as u32).min(snap.width);
    let y1 = ((rect.y + rect.h).ceil().max(0.0) as u32).min(snap.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = snap.pixels[(y * snap.width + x) as usize];
            let r = ((p >> 16) & 0xff) as i32;
            let g = ((p >> 8) & 0xff) as i32;
            let b = (p & 0xff) as i32;
            // Light `#16A34A` (22, 163, 74) / Dark `#22C55E` (34, 197, 94)
            if g - r >= 40 && g - b >= 20 {
                return true;
            }
        }
    }
    false
}

fn rect_has_amber_warning_pixels(snap: &Snapshot, rect: cpui::Rect) -> bool {
    let x0 = (rect.x.floor().max(0.0) as u32).min(snap.width);
    let y0 = (rect.y.floor().max(0.0) as u32).min(snap.height);
    let x1 = ((rect.x + rect.w).ceil().max(0.0) as u32).min(snap.width);
    let y1 = ((rect.y + rect.h).ceil().max(0.0) as u32).min(snap.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = snap.pixels[(y * snap.width + x) as usize];
            let r = ((p >> 16) & 0xff) as i32;
            let g = ((p >> 8) & 0xff) as i32;
            let b = (p & 0xff) as i32;
            // Light `#D97706` (217, 119, 6) / Dark `#F59E0B` (245, 158, 11)
            if r - g >= 30 && g - b >= 30 {
                return true;
            }
        }
    }
    false
}

fn build_live_update_snapshot(
    extra_requests: usize,
    scan_stats: ScanStats,
) -> Arc<AnalyticsSnapshot> {
    let now_ms = fixed_now().timestamp_millis();
    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-live"),
        SessionMetadata {
            conversation_id: Arc::from("conv-live"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("实时监听稳态测试会话")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("main")),
            source_path: Arc::from(r"C:\data\conv-live.db"),
            ..Default::default()
        },
    );

    let mut raw = Vec::new();
    for idx in 0..=extra_requests {
        raw.push(Arc::new(RawRequestRecord {
            event_id: Arc::from(format!("ev-live-{idx}")),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-live"),
            execution_id: Some(Arc::from(format!("exec-live-{idx}"))),
            provider_request_id: Some(Arc::from(format!("req-live-{idx}"))),
            provider_response_id: None,
            gen_index: idx as u32,
            timestamp_ms: now_ms - (10 - idx.min(9) as i64) * 1_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-live")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: Some(1535),
            response_model: Some(Arc::from("gemini-4-neon-control")),
            response_model_full: None,
            api_provider: Some(Arc::from("google-antigravity")),
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1_000, 10_000, 0, 500, 200, 300, true),
            timing: TimingMetrics {
                ttft_ms: Some(400),
                streaming_ms: Some(1_600),
                total_duration_ms: Some(2_000),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from(r"C:\data\conv-live.db"),
            from_fallback: false,
        }));
    }

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    Arc::new(build_snapshot_with_tz(
        raw,
        sessions,
        &detected,
        scan_stats,
        vec![],
        &Local,
    ))
}

#[test]
fn live_watch_pill_stays_steady_green_without_jitter_across_background_updates_and_resets_foreground()
 {
    use token_trace::topbar::format_watch_status_tooltip;
    use token_trace_engine::EngineEvent;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");

    // 1. Initial startup: Empty State 1 + amber `索引中...` / `索引中 X/Y` titlebar pill
    let mut startup_app = TokenTraceApp::new_indexing_headless(
        EngineProgress {
            phase: IndexPhase::Discovering,
            total_sources: 0,
            processed_sources: 0,
            cached_sources: 0,
            parsed_sources: 0,
        },
        settings_path.clone(),
    );
    startup_app.fixed_now_ms = Some(fixed_now().timestamp_millis());
    startup_app.filter.time_range = TimeRangePreset::All;
    let mut h = make_harness(startup_app);

    assert!(h.app.is_initial_indexing());
    assert!(h.app.is_refreshing());
    assert!(h.find(Role::Label, "正在索引本地遥测数据").is_some());
    let startup_pill = h
        .find(Role::Label, "索引中...")
        .expect("initial startup must show amber `索引中...` pill");
    assert!(rect_has_amber_warning_pixels(
        h.snapshot(),
        startup_pill.rect()
    ));
    assert!(!rect_has_green_success_pixels(
        h.snapshot(),
        startup_pill.rect()
    ));

    h.app
        .handle_engine_event(EngineEvent::Progress(EngineProgress {
            phase: IndexPhase::Parsing,
            total_sources: 48,
            processed_sources: 12,
            cached_sources: 10,
            parsed_sources: 2,
        }));
    h.frame();
    assert!(h.find(Role::Label, "正在索引本地遥测数据").is_some());
    let startup_progress_pill = h
        .find(Role::Label, "索引中 12/48")
        .expect("initial startup progress must show `索引中 12/48`");
    assert!(rect_has_amber_warning_pixels(
        h.snapshot(),
        startup_progress_pill.rect()
    ));

    // 2. First snapshot arrives -> steady green `实时监听中` pill, Empty State 1 dismissed
    let snap1 = build_live_update_snapshot(
        0,
        ScanStats {
            duration_ms: 42,
            total_sources: 48,
            cached_sources: 46,
            parsed_sources: 2,
            failed_sources: 0,
            staged_wal_sources: 0,
            warm_cache_hit: false,
        },
    );
    h.app
        .handle_engine_event(EngineEvent::Progress(EngineProgress {
            phase: IndexPhase::Ready,
            total_sources: 48,
            processed_sources: 48,
            cached_sources: 46,
            parsed_sources: 2,
        }));
    h.app.handle_engine_event(EngineEvent::Snapshot(snap1));
    h.app.handle_engine_event(EngineEvent::WatchStatus {
        watching: true,
        root_count: 2,
        message: "实时监控中 (2 个目录)".to_string(),
    });
    h.frame();

    assert!(!h.app.is_initial_indexing());
    assert!(!h.app.is_refreshing());
    assert!(h.find(Role::Label, "正在索引本地遥测数据").is_none());
    assert_eq!(h.app.snapshot.requests.len(), 1);
    assert_eq!(h.app.view.filtered_indices.len(), 1);

    let pill_before = h
        .find(Role::Label, "实时监听中")
        .expect("post-startup watching pill must display `实时监听中`");
    let pill_rect_before = pill_before.rect();
    let refresh_rect_before = h.find(Role::Button, "刷新").unwrap().rect();
    assert!(rect_has_green_success_pixels(
        h.snapshot(),
        pill_rect_before
    ));
    assert!(!rect_has_amber_warning_pixels(
        h.snapshot(),
        pill_rect_before
    ));
    let tooltip_before = format_watch_status_tooltip(&h.app);
    assert!(tooltip_before.contains("最近扫描 42 ms（源文件 48，缓存命中 46，新解析 2）"));

    // 3. Background live-watch update (+ defense-in-depth stray Progress events):
    //    pill MUST remain steady green `实时监听中` with zero amber flash and invariant horizontal bounds
    for phase in [
        IndexPhase::Discovering,
        IndexPhase::HydratingCache,
        IndexPhase::Parsing,
        IndexPhase::Finalizing,
    ] {
        h.app
            .handle_engine_event(EngineEvent::Progress(EngineProgress {
                phase,
                total_sources: 49,
                processed_sources: 24,
                cached_sources: 48,
                parsed_sources: 1,
            }));
        h.frame();

        assert!(!h.app.is_refreshing());
        assert!(h.find(Role::Label, "索引中...").is_none());
        assert!(h.find(Role::Label, "索引中 24/49").is_none());
        let pill_now = h
            .find(Role::Label, "实时监听中")
            .expect("stray background progress must not switch pill away from `实时监听中`");
        let rect_now = pill_now.rect();
        assert!(rect_has_green_success_pixels(h.snapshot(), rect_now));
        assert!(!rect_has_amber_warning_pixels(h.snapshot(), rect_now));
        assert!((rect_now.x - pill_rect_before.x).abs() < 0.01);
        assert!((rect_now.w - pill_rect_before.w).abs() < 0.01);
    }

    let snap2 = build_live_update_snapshot(
        2,
        ScanStats {
            duration_ms: 19,
            total_sources: 49,
            cached_sources: 48,
            parsed_sources: 1,
            failed_sources: 0,
            staged_wal_sources: 1,
            warm_cache_hit: false,
        },
    );
    h.app.handle_engine_event(EngineEvent::Snapshot(snap2));
    h.frame();

    assert_eq!(h.app.snapshot.requests.len(), 3);
    assert_eq!(h.app.view.filtered_indices.len(), 3);
    let pill_after_live = h
        .find(Role::Label, "实时监听中")
        .expect("background snapshot must preserve `实时监听中`");
    let pill_rect_after_live = pill_after_live.rect();
    let refresh_rect_after_live = h.find(Role::Button, "刷新").unwrap().rect();
    assert!(rect_has_green_success_pixels(
        h.snapshot(),
        pill_rect_after_live
    ));
    assert!(!rect_has_amber_warning_pixels(
        h.snapshot(),
        pill_rect_after_live
    ));
    assert!(
        (pill_rect_after_live.x - pill_rect_before.x).abs() < 0.01
            && (pill_rect_after_live.w - pill_rect_before.w).abs() < 0.01,
        "status pill horizontal bounds must not jitter ({pill_rect_before:?} -> {pill_rect_after_live:?})"
    );
    assert!(
        (refresh_rect_after_live.x - refresh_rect_before.x).abs() < 0.01
            && (refresh_rect_after_live.w - refresh_rect_before.w).abs() < 0.01,
        "adjacent titlebar controls must not jitter ({refresh_rect_before:?} -> {refresh_rect_after_live:?})"
    );
    let tooltip_after_live = format_watch_status_tooltip(&h.app);
    assert!(tooltip_after_live.contains("最近扫描 19 ms（源文件 49，缓存命中 48，新解析 1）"));

    // 4. Explicit cache reset enters foreground amber `索引中` progress (keeping Overview visible)
    //    and returns cleanly to steady green `实时监听中` with original horizontal bounds once rebuilt
    h.app.begin_foreground_rebuild();
    h.frame();
    assert!(h.app.is_refreshing());
    assert!(!h.app.is_initial_indexing());
    assert!(
        h.find(Role::Label, "正在索引本地遥测数据").is_none(),
        "post-startup cache reset must keep workspace visible instead of returning to Empty State 1"
    );
    let reset_pill = h
        .find(Role::Label, "索引中...")
        .expect("explicit cache reset must show amber `索引中...` pill");
    assert!(rect_has_amber_warning_pixels(
        h.snapshot(),
        reset_pill.rect()
    ));

    h.app
        .handle_engine_event(EngineEvent::Progress(EngineProgress {
            phase: IndexPhase::Parsing,
            total_sources: 49,
            processed_sources: 20,
            cached_sources: 0,
            parsed_sources: 20,
        }));
    h.frame();
    let reset_progress_pill = h
        .find(Role::Label, "索引中 20/49")
        .expect("explicit cache reset must show `索引中 20/49`");
    assert!(rect_has_amber_warning_pixels(
        h.snapshot(),
        reset_progress_pill.rect()
    ));

    let snap3 = build_live_update_snapshot(
        2,
        ScanStats {
            duration_ms: 85,
            total_sources: 49,
            cached_sources: 0,
            parsed_sources: 49,
            failed_sources: 0,
            staged_wal_sources: 0,
            warm_cache_hit: false,
        },
    );
    h.app.handle_engine_event(EngineEvent::Snapshot(snap3));
    h.frame();

    assert!(!h.app.foreground_rebuild_in_flight);
    assert!(!h.app.is_refreshing());
    let pill_rebuilt = h
        .find(Role::Label, "实时监听中")
        .expect("completed cache rebuild must return cleanly to `实时监听中`");
    assert!(rect_has_green_success_pixels(
        h.snapshot(),
        pill_rebuilt.rect()
    ));
    assert!(!rect_has_amber_warning_pixels(
        h.snapshot(),
        pill_rebuilt.rect()
    ));
    assert!((pill_rebuilt.rect().x - pill_rect_before.x).abs() < 0.01);
    assert!((pill_rebuilt.rect().w - pill_rect_before.w).abs() < 0.01);
    assert!(
        format_watch_status_tooltip(&h.app)
            .contains("最近扫描 85 ms（源文件 49，缓存命中 0，新解析 49）")
    );

    // 5. Compact titlebar width (1080x860 -> `监听中`) stays steady green with invariant horizontal bounds
    let compact_snap = build_live_update_snapshot(
        0,
        ScanStats {
            duration_ms: 15,
            total_sources: 12,
            cached_sources: 12,
            parsed_sources: 0,
            failed_sources: 0,
            staged_wal_sources: 0,
            warm_cache_hit: true,
        },
    );
    let compact_app = TokenTraceApp::with_snapshot(
        compact_snap,
        AppSettings {
            default_time_range: TimeRangePreset::All,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut ch = make_harness_with_size(compact_app, 1080, 860);
    let compact_before = ch
        .find(Role::Label, "监听中")
        .expect("compact titlebar must show `监听中`")
        .rect();
    assert!(rect_has_green_success_pixels(ch.snapshot(), compact_before));

    ch.app
        .handle_engine_event(EngineEvent::Progress(EngineProgress {
            phase: IndexPhase::Parsing,
            total_sources: 12,
            processed_sources: 6,
            cached_sources: 6,
            parsed_sources: 6,
        }));
    ch.app
        .handle_engine_event(EngineEvent::Snapshot(build_live_update_snapshot(
            1,
            ScanStats {
                duration_ms: 18,
                total_sources: 13,
                cached_sources: 12,
                parsed_sources: 1,
                failed_sources: 0,
                staged_wal_sources: 0,
                warm_cache_hit: false,
            },
        )));
    ch.frame();
    assert!(ch.find(Role::Label, "索引中").is_none());
    let compact_after = ch
        .find(Role::Label, "监听中")
        .expect("compact titlebar must stay `监听中` across background updates")
        .rect();
    assert!(rect_has_green_success_pixels(ch.snapshot(), compact_after));
    assert!(!rect_has_amber_warning_pixels(ch.snapshot(), compact_after));
    assert!((compact_after.x - compact_before.x).abs() < 0.01);
    assert!((compact_after.w - compact_before.w).abs() < 0.01);
}

#[test]
fn live_engine_background_update_and_reset_cache_in_headless_app() {
    use token_trace::topbar::format_watch_status_tooltip;
    use token_trace_engine::EngineHandle;

    let dir = tempfile::tempdir().unwrap();
    let data_root = dir.path().join("antigravity");
    let cache_dir = dir.path().join("cache");
    let settings_path = dir.path().join("settings.json");
    let log_dir = data_root
        .join("brain")
        .join("conv-live-ui")
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();

    let now_ms = chrono::Utc::now().timestamp_millis();
    let transcript_path = log_dir.join("transcript.jsonl");
    let line1 = format!(
        r#"{{"model":"Gemini Neon (XHigh)","requestId":"req-ui-1","timestampMs":{},"usage":{{"inputTokens":1200,"outputTokens":300,"cacheReadTokens":4000}}}}"#,
        now_ms - 5_000
    );
    std::fs::write(&transcript_path, format!("{line1}\n")).unwrap();

    let mut app = TokenTraceApp::new_indexing_headless(
        EngineProgress {
            phase: IndexPhase::Discovering,
            total_sources: 0,
            processed_sources: 0,
            cached_sources: 0,
            parsed_sources: 0,
        },
        settings_path,
    );
    app.filter.time_range = TimeRangePreset::All;
    app.scan_config = ScanConfig {
        cache_dir,
        custom_paths: vec![data_root],
        include_default_roots: false,
    };
    app.engine = Some(EngineHandle::spawn(app.scan_config.clone(), || {}));

    let mut h = make_harness(app);

    // Wait for initial startup snapshot + watch status
    let startup_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < startup_deadline {
        if h.app.poll_engine_events() {
            h.frame();
        }
        if h.app.has_received_snapshot && h.app.watch_status.watching {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    h.frame();
    assert!(h.app.has_received_snapshot);
    assert!(h.app.watch_status.watching);
    assert_eq!(h.app.snapshot.requests.len(), 1);
    let baseline_rect = h
        .find(Role::Label, "实时监听中")
        .expect("live engine must reach steady `实时监听中`")
        .rect();
    assert!(rect_has_green_success_pixels(h.snapshot(), baseline_rect));

    // Append second turn to transcript.jsonl -> background live update must NEVER flip `is_refreshing()`
    let line2 = format!(
        r#"{{"model":"Gemini Neon (XHigh)","requestId":"req-ui-2","timestampMs":{},"usage":{{"inputTokens":1500,"outputTokens":450,"cacheReadTokens":5000}}}}"#,
        now_ms - 1_000
    );
    std::fs::write(&transcript_path, format!("{line1}\n{line2}\n")).unwrap();

    let live_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < live_deadline {
        if h.app.poll_engine_events() {
            h.frame();
            assert!(
                !h.app.is_refreshing(),
                "background live-watch update must never set is_refreshing()"
            );
            let pill = h
                .find(Role::Label, "实时监听中")
                .expect("live-watch update must keep `实时监听中` pill");
            assert!((pill.rect().x - baseline_rect.x).abs() < 0.01);
            assert!((pill.rect().w - baseline_rect.w).abs() < 0.01);
        }
        if h.app.snapshot.requests.len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(h.app.snapshot.requests.len(), 2);
    assert!(format_watch_status_tooltip(&h.app).contains("新解析 1"));

    // Explicit `trigger_reset_cache` with live engine enters foreground rebuild immediately and returns to steady green
    h.app.trigger_reset_cache();
    h.frame();
    assert!(h.app.foreground_rebuild_in_flight);
    assert!(h.app.is_refreshing());
    assert!(h.find(Role::Label, "索引中...").is_some());

    let reset_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < reset_deadline {
        if h.app.poll_engine_events() {
            h.frame();
        }
        if !h.app.foreground_rebuild_in_flight && !h.app.is_refreshing() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    h.frame();
    assert!(!h.app.foreground_rebuild_in_flight);
    assert!(!h.app.is_refreshing());
    assert_eq!(h.app.snapshot.requests.len(), 2);
    let rebuilt_rect = h
        .find(Role::Label, "实时监听中")
        .expect("post-reset rebuild must return to steady `实时监听中`")
        .rect();
    assert!(rect_has_green_success_pixels(h.snapshot(), rebuilt_rect));
    assert!((rebuilt_rect.x - baseline_rect.x).abs() < 0.01);
    assert!((rebuilt_rect.w - baseline_rect.w).abs() < 0.01);

    if let Some(mut engine) = h.app.engine.take() {
        engine.shutdown();
    }
}

#[test]
fn command_palette_fuzzy_search_keyboard_execution_and_tab_shortcut_guards() {
    use cpui::{Key, Shortcut};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            theme: ThemeMode::Light,
            unit_mode: UnitMode::Km,
            default_time_range: TimeRangePreset::Last7d,
            last_active_tab: ActiveTab::Overview,
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // 1. Plain `2` / `1` outside text inputs or modals switches tabs and persists `last_active_tab`.
    assert_eq!(h.app.active_tab, ActiveTab::Overview);
    h.shortcut(Shortcut::new('2'));
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );

    h.shortcut(Shortcut::new('1'));
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Overview);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Overview
    );

    // 2. Focus global filter search box -> typing plain `2` and `1` inserts characters into
    //    `search_query` and NEVER switches tabs!
    let search_box = h.only(Role::TextInput);
    h.click_at(search_box.center());
    h.frame();
    h.shortcut(Shortcut::new('2'));
    h.shortcut(Shortcut::new('1'));
    h.frame();
    assert_eq!(h.app.filter.search_query, "21");
    assert_eq!(
        h.app.active_tab,
        ActiveTab::Overview,
        "typing 1/2 inside focused filter search input must never switch tabs"
    );

    // ⌘2 / Ctrl+2 still switches tabs even while a text input has focus.
    h.shortcut(Shortcut::command('2'));
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    h.shortcut(Shortcut::command('1'));
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Overview);

    // Clear search query before opening Command Palette
    h.app.filter.search_query.clear();
    h.app.rebuild_view_slice();
    h.frame();

    // 3. Press ⌘K / Ctrl+K -> opens Command Palette and focuses its search box.
    h.shortcut(Shortcut::command('k'));
    h.frame();
    assert!(h.find(Role::TextInput, "命令搜索").is_some());

    // Typing plain `2` inside Command Palette search box types into palette query, NOT tab switch!
    h.shortcut(Shortcut::new('2'));
    h.frame();
    assert_eq!(h.app.command_palette.query, "2");
    assert_eq!(
        h.app.active_tab,
        ActiveTab::Overview,
        "typing 2 inside Command Palette search input must not trigger plain tab switch"
    );

    // Esc dismisses the palette without executing any command
    h.key(Key::Escape);
    h.frame();
    assert!(h.find(Role::TextInput, "命令搜索").is_none());
    assert_eq!(h.app.active_tab, ActiveTab::Overview);

    // 4. Open ⌘K, fuzzy-search `请求追踪`, press Enter -> switches to Requests and closes palette
    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("请求追踪");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert!(h.find(Role::TextInput, "命令搜索").is_none());
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );

    // 5. Open ⌘K, fuzzy-search `时间范围`, navigate with Down/Up, verify selection changes, execute
    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("时间范围");
    h.frame();
    assert_eq!(h.app.command_palette.selected_idx, 0); // 今日
    h.key(Key::Down);
    h.frame();
    assert_eq!(h.app.command_palette.selected_idx, 1); // 24小时
    h.key(Key::Down);
    h.key(Key::Down);
    h.key(Key::Down);
    h.frame();
    assert_eq!(h.app.command_palette.selected_idx, 4); // 30天
    h.key(Key::Enter);
    h.frame();
    assert_eq!(h.app.filter.time_range, TimeRangePreset::Last30d);

    // 6. Open ⌘K, filter dynamic model `Gemini Neon (XHigh)` -> executes FilterModel
    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("Neon");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert_eq!(h.app.filter.model.as_deref(), Some("Gemini Neon (XHigh)"));

    // 7. Open ⌘K, switch theme to Dark & unit to 万/亿 & reset filters
    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("深色");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert_eq!(h.app.settings.theme, ThemeMode::Dark);
    assert!(h.ctx.theme().is_dark());

    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("万/亿");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert_eq!(h.app.settings.unit_mode, UnitMode::WanYi);

    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("重置全部筛选");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert!(h.app.filter.model.is_none());

    // 8. Open ⌘K, execute `打开设置` -> Settings sheet opens cleanly
    h.shortcut(Shortcut::command('k'));
    h.frame();
    h.type_text("打开设置");
    h.frame();
    h.key(Key::Enter);
    h.frame();
    assert!(h.find(Role::Label, "自定义扫描目录").is_some());
}

#[test]
fn sidebar_collapse_expand_persists_and_keeps_rail_controls_accessible() {
    use cpui::Shortcut;
    use token_trace::sidebar::{SIDEBAR_COLLAPSED_W, SIDEBAR_EXPANDED_W};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let app1 = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h1 = make_harness(app1);

    // 1. Starts expanded: `数据源导航` & `收起侧边栏` button visible, workspace starts near 204px
    assert!(!h1.app.settings.sidebar_collapsed);
    assert!(h1.find(Role::Button, "收起侧边栏").is_some());
    let expanded_catalog = h1.get(Role::Button, "支持列表 (1 / 25)").rect();
    assert!(
        expanded_catalog.x + expanded_catalog.w <= SIDEBAR_EXPANDED_W + 2.0
            && expanded_catalog.w > 120.0,
        "expanded sidebar catalog button should span expanded sidebar ({expanded_catalog:?})"
    );

    // 2. Click `收起侧边栏` -> collapses smoothly (snaps under motion=0) & persists to settings.json
    h1.click(Role::Button, "收起侧边栏");
    let settle_out = h1.frame();
    assert!(
        !settle_out.repaint,
        "collapsed sidebar under motion=0 must settle with zero idle redraws"
    );
    assert!(h1.app.settings.sidebar_collapsed);
    assert!(load_settings_from(&settings_path).sidebar_collapsed);
    assert!(h1.find(Role::Button, "展开侧边栏").is_some());
    assert!(h1.find(Role::Button, "收起侧边栏").is_none());

    let rail_catalog = h1.get(Role::Button, "支持列表 (1 / 25)").rect();
    assert!(
        rail_catalog.x + rail_catalog.w <= SIDEBAR_COLLAPSED_W + 2.0,
        "collapsed rail button must fit inside {SIDEBAR_COLLAPSED_W}px rail ({rail_catalog:?})"
    );

    // 3. Collapsed icon rail keeps all navigation sources & catalog interactive!
    assert!(h1.find(Role::Button, "全部 Harness").is_some());
    assert!(h1.find(Role::Button, "Google Antigravity").is_some());
    assert!(h1.find(Role::Button, "Desktop (App)").is_some());
    assert!(h1.find(Role::Button, "CLI 终端").is_some());

    h1.click(Role::Button, "CLI 终端");
    h1.frame();
    assert_eq!(h1.app.filter.harness, Some(HarnessId::GoogleAntigravity));
    assert_eq!(h1.app.filter.sub_source, Some(SubSource::Cli));

    h1.click(Role::Button, "全部 Harness");
    h1.frame();
    assert_eq!(h1.app.filter.harness, None);
    assert_eq!(h1.app.filter.sub_source, None);

    h1.click(Role::Button, "支持列表 (1 / 25)");
    h1.frame();
    assert!(h1.find(Role::Label, "CLI 与终端 AI Harness (14)").is_some());
    h1.click(Role::Button, "关闭");
    h1.frame();
    assert!(h1.find(Role::Label, "CLI 与终端 AI Harness (14)").is_none());

    // 4. Relaunch with persisted settings.json -> restores collapsed icon-rail state!
    let persisted = load_settings_from(&settings_path);
    assert!(persisted.sidebar_collapsed);
    let app2 = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        persisted,
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h2 = make_harness(app2);
    assert!(h2.app.settings.sidebar_collapsed);
    assert!(h2.find(Role::Button, "展开侧边栏").is_some());
    assert_frame_non_blank(h2.snapshot());

    // 5. Press ⌘B / Ctrl+B -> expands back to 204px & persists sidebar_collapsed = false!
    h2.shortcut(Shortcut::command('b'));
    h2.frame();
    assert!(!h2.app.settings.sidebar_collapsed);
    assert!(!load_settings_from(&settings_path).sidebar_collapsed);
    assert!(h2.find(Role::Button, "收起侧边栏").is_some());
    assert!(h2.find(Role::Link, "全部 Harness").is_some());
}

#[test]
fn topbar_command_trigger_and_adaptive_filter_bar_at_1024x680_minimum_window() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use cpui::{Key, Shortcut};
    use token_trace::{RegistrySource, ReleaseInfo, UpdateUiState};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let release = ReleaseInfo {
        version: "0.2.0".to_string(),
        package_name: "@token-trace/win32-x64".to_string(),
        tarball_url: "http://127.0.0.1:9/pkg.tgz".to_string(),
        integrity: format!("sha512-{}", BASE64_STANDARD.encode([0x22u8; 64])),
        expected_sha512: [0x22u8; 64],
        source: RegistrySource::Primary,
    };

    // Test both 1540x920 default and 1024x680 minimum window (with expanded sidebar + active update capsule)
    for (width, height) in [(1540u32, 920u32), (1024u32, 680u32)] {
        let mut app = TokenTraceApp::with_snapshot(
            Arc::clone(&snap),
            AppSettings {
                default_time_range: TimeRangePreset::Last30d,
                sidebar_collapsed: false,
                ..Default::default()
            },
            settings_path.clone(),
            Some(fixed_now().timestamp_millis()),
        );
        app.update_state = UpdateUiState::Available(release.clone());

        let mut h = make_harness_with_size(app, width, height);
        assert_frame_non_blank(h.snapshot());

        // 1. Every visible titlebar button (including Command Palette trigger, update capsule,
        //    theme button, and Settings) MUST lie strictly within [0, width].
        let cmd_btn = h
            .find(Role::Button, "命令面板")
            .expect("titlebar Command Palette trigger must be visible");
        let update_btn = h
            .find(Role::Button, "有新版本 v0.2.0")
            .expect("titlebar update capsule must be visible");
        let theme_btn = h
            .find(Role::Button, "跟随系统")
            .expect("titlebar theme button must be visible");
        let settings_btn = h
            .find(Role::Button, "设置")
            .expect("titlebar settings button must be visible");

        for (label, el) in [
            ("命令面板", &cmd_btn),
            ("有新版本 v0.2.0", &update_btn),
            ("跟随系统", &theme_btn),
            ("设置", &settings_btn),
        ] {
            let r = el.rect();
            assert!(
                r.x >= 0.0 && r.x + r.w <= width as f32 + 0.01,
                "titlebar button {label} overflowed {width}px window width: {r:?}"
            );
        }

        // Also assert every top-row titlebar button (y < 46px) fits within `width`!
        for btn in h.all(Role::Button) {
            let r = btn.rect();
            if r.y < 46.0 {
                assert!(
                    r.x >= 0.0 && r.x + r.w <= width as f32 + 0.01,
                    "titlebar control {:?} overflowed {width}px width: {r:?}",
                    btn.name()
                );
            }
        }

        // 2. Filter bar keyword search input MUST stay >= 140px wide even at 1024x680 expanded sidebar!
        let search_input = h.only(Role::TextInput);
        let search_rect = search_input.rect();
        assert!(
            search_rect.w >= 140.0,
            "filter search input must be >= 140px wide at {width}x{height}, got {search_rect:?}"
        );
        assert!(
            search_rect.x + search_rect.w <= width as f32 + 0.01,
            "filter search input overflowed {width}px width: {search_rect:?}"
        );

        // Verify search input is focusable via Ctrl+F / ⌘F and accepts typing
        h.shortcut(Shortcut::command('f'));
        h.frame();
        h.type_text("Neon");
        h.frame();
        assert_eq!(h.app.filter.search_query, "Neon");

        // 3. Clicking the titlebar Command Palette trigger opens the Command Palette modal!
        h.click(Role::Button, "命令面板");
        h.frame();
        assert!(h.find(Role::TextInput, "命令搜索").is_some());
        h.key(Key::Escape);
        h.frame();
        assert!(h.find(Role::TextInput, "命令搜索").is_none());
    }
}

#[test]
fn requests_table_10_columns_unclipped_at_1540x920_and_lockstep_horizontal_scroll() {
    use token_trace::requests::required_table_content_width;
    use token_trace::sidebar::SIDEBAR_EXPANDED_W;
    use token_trace_core::format_usd;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let now_ms = fixed_now().timestamp_millis();

    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-wide-check"),
        SessionMetadata {
            conversation_id: Arc::from("conv-wide-check"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("星轨遥测 10 列零裁切与横向同步滚动验证会话")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("main")),
            source_path: Arc::from("wide.db"),
            ..Default::default()
        },
    );

    // Buffered-tail row whose speed + TTFT renders `142.8 tok/s [尾]` + `· 1.95s`
    // (1428 output tokens / 10_000ms total = 142.8 tok/s; streaming_ms = 200ms < 1500ms & < 6% of total)
    let buffered_tail_req = Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-tail-142"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-wide-check"),
        execution_id: None,
        provider_request_id: None,
        provider_response_id: None,
        gen_index: 0,
        timestamp_ms: now_ms - 30_000,
        scope: RequestScope::Subagent,
        subagent_type: Some(Arc::from("research")),
        cascade_id: Some(Arc::from("conv-wide-check")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Neon (XHigh)"),
        model_enum: Some(1535),
        response_model: Some(Arc::from("gemini-4-neon-control")),
        response_model_full: None,
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: Some(Arc::from("priority")),
        tokens: NormalizedTokenUsage::from_raw(45_000, 120_000, 0, 1_428, 728, 700, true),
        timing: TimingMetrics {
            ttft_ms: Some(1_950),
            streaming_ms: Some(200),
            total_duration_ms: Some(10_000),
        },
        context_window: None,
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![],
        source_path: Arc::from("wide.db"),
        from_fallback: false,
    });

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let snap = Arc::new(build_snapshot_with_tz(
        vec![buffered_tail_req],
        sessions,
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));
    let expected_cost_str = format_usd(snap.requests[0].estimated_cost_usd);

    // (a) 1540x920 default window with expanded sidebar (204px): ALL 10 columns fit unclipped!
    assert!(
        required_table_content_width(&[]) <= 1540.0 - SIDEBAR_EXPANDED_W - 30.0,
        "default 10-column required width must fit inside 1540x920 expanded-sidebar table viewport"
    );
    let app_wide = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Requests,
            sidebar_collapsed: false,
            ..Default::default()
        },
        settings_path.clone(),
        Some(now_ms),
    );
    let mut h_wide = make_harness_with_size(app_wide, 1540, 920);
    assert_frame_non_blank(h_wide.snapshot());

    let col_names = [
        "时间",
        "会话",
        "模型",
        "状态",
        "速度 / TTFT",
        "未缓存输入",
        "缓存读取",
        "缓存命中率",
        "输出(含思考)",
        "预估费用",
    ];
    let table_right_limit = 1540.0 - 14.0;
    let mut prev_right = SIDEBAR_EXPANDED_W;
    for name in col_names {
        let hdr = h_wide
            .find(Role::ColumnHeader, name)
            .unwrap_or_else(|| panic!("missing column header {name}"));
        let r = hdr.rect();
        assert!(
            r.x >= prev_right - 0.5 && r.x + r.w <= table_right_limit + 0.5,
            "column header {name} clipped or out of bounds at 1540x920: {r:?} (prev_right={prev_right}, limit={table_right_limit})"
        );
        prev_right = r.x + r.w;
    }

    // Verify `速度 / TTFT` displays `142.8 tok/s [尾]` + `· 1.95s` completely unclipped inside column!
    let speed_hdr = h_wide.get(Role::ColumnHeader, "速度 / TTFT").rect();
    let tps_lbl = h_wide
        .find(Role::Label, "142.8 tok/s [尾]")
        .expect("buffered tail speed text `142.8 tok/s [尾]` must render");
    let ttft_lbl = h_wide
        .find(Role::Label, "· 1.95s")
        .expect("TTFT suffix `· 1.95s` must render");
    assert!(
        tps_lbl.rect().x >= speed_hdr.x - 1.0
            && ttft_lbl.rect().x + ttft_lbl.rect().w <= speed_hdr.x + speed_hdr.w + 1.0,
        "speed/TTFT cells must fit completely within `速度 / TTFT` column ({speed_hdr:?}, tps={:?}, ttft={:?})",
        tps_lbl.rect(),
        ttft_lbl.rect()
    );
    // Verify rightmost `预估费用` cell aligns strictly inside `预估费用` header and viewport!
    let cost_hdr_wide = h_wide.get(Role::ColumnHeader, "预估费用").rect();
    let cost_cell_wide = h_wide
        .find(Role::Label, &expected_cost_str)
        .expect("estimated cost cell must render");
    assert!(
        (cost_cell_wide.rect().right() - cost_hdr_wide.right()).abs() < 2.0
            && cost_cell_wide.rect().right() <= table_right_limit,
        "rightmost `预估费用` cell must align with header without clipping (hdr={cost_hdr_wide:?}, cell={:?})",
        cost_cell_wide.rect()
    );

    // Drag `模型` column significantly wider at 1540x920 -> triggers horizontal overflow & scroll sync
    let splitter = h_wide.get(Role::Splitter, "模型").center();
    h_wide.drag_at(splitter, (splitter.0 + 260.0, splitter.1));
    h_wide.frame();
    let cost_hdr_overflow = h_wide.get(Role::ColumnHeader, "预估费用").rect();
    assert!(
        cost_hdr_overflow.right() > table_right_limit,
        "widening `模型` by 260px should push `预估费用` past viewport ({cost_hdr_overflow:?})"
    );
    h_wide.scroll_at((800.0, 320.0), 400.0, 0.0);
    h_wide.frame();
    let cost_hdr_panned = h_wide.get(Role::ColumnHeader, "预估费用").rect();
    let cost_cell_panned = h_wide.get(Role::Label, &expected_cost_str).rect();
    assert!(
        cost_hdr_panned.right() <= table_right_limit + 1.0,
        "horizontal scroll must reveal `预估费用` after widening column ({cost_hdr_panned:?})"
    );
    assert!(
        (cost_cell_panned.right() - cost_hdr_panned.right()).abs() < 2.0,
        "header and virtualized row must stay horizontally aligned after panning (hdr={cost_hdr_panned:?}, cell={cost_cell_panned:?})"
    );

    // (b) 1024x680 narrow window with expanded sidebar: horizontal scroll brings `输出(含思考)` and
    //     `预估费用` cleanly into view in exact lockstep, and `预估费用` is clickable to sort!
    let app_narrow = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Requests,
            sidebar_collapsed: false,
            ..Default::default()
        },
        settings_path,
        Some(now_ms),
    );
    let mut h_narrow = make_harness_with_size(app_narrow, 1024, 680);
    assert_frame_non_blank(h_narrow.snapshot());

    let time_before = h_narrow.get(Role::ColumnHeader, "时间").rect();
    let cost_before = h_narrow.get(Role::ColumnHeader, "预估费用").rect();
    assert!(
        cost_before.right() > 1024.0,
        "at 1024x680 with expanded sidebar, `预估费用` should start beyond right viewport edge ({cost_before:?})"
    );

    // Scroll horizontally right across the table container
    h_narrow.scroll_at((600.0, 320.0), 600.0, 0.0);
    h_narrow.frame();

    let time_after = h_narrow.get(Role::ColumnHeader, "时间").rect();
    let out_after = h_narrow.get(Role::ColumnHeader, "输出(含思考)").rect();
    let cost_after = h_narrow.get(Role::ColumnHeader, "预估费用").rect();
    let cost_cell_narrow = h_narrow.get(Role::Label, &expected_cost_str).rect();
    assert!(
        time_after.x < time_before.x - 100.0,
        "sticky header must pan left on horizontal scroll ({time_before:?} -> {time_after:?})"
    );
    assert!(
        out_after.x >= SIDEBAR_EXPANDED_W && out_after.right() <= 1024.0,
        "`输出(含思考)` must scroll cleanly into view at 1024x680 ({out_after:?})"
    );
    assert!(
        cost_after.x >= SIDEBAR_EXPANDED_W && cost_after.right() <= 1024.0,
        "`预估费用` must scroll cleanly into view at 1024x680 ({cost_after:?})"
    );
    assert!(
        (cost_cell_narrow.right() - cost_after.right()).abs() < 2.0,
        "virtualized row cell and sticky header must remain strictly aligned at 1024x680 (hdr={cost_after:?}, cell={cost_cell_narrow:?})"
    );

    // Click the scrolled-into-view `预估费用` header -> triggers sort without opening detail sheet!
    h_narrow.click(Role::ColumnHeader, "预估费用");
    h_narrow.frame();
    assert_eq!(h_narrow.app.sort.column, SortColumn::EstimatedCost);
    assert!(h_narrow.find(Role::Label, "Token 精确明细").is_none());
}

#[test]
fn overview_sparkline_hover_zero_layout_shift_and_token_composition_bidirectional_hover() {
    use token_trace_core::{format_comma_u64, format_compact_count};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            theme: ThemeMode::Dark,
            unit_mode: UnitMode::Km,
            default_time_range: TimeRangePreset::Last30d,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);
    assert!(
        !h.frame().repaint,
        "idle overview must settle with zero repaint"
    );

    // Record baseline layout rects for zero-layout-shift verification
    let token_section_before = h.get(Role::Label, "Token 构成与缓存效率").rect();
    let token_bar_before = h.get(Role::Image, "Token 构成比例条").rect();
    let trend_chart_before = h.get(Role::Image, "时序趋势图").rect();

    // 1. Hover across all 4 KPI 32-bucket sparklines: pixels must update with ZERO height shift
    for aria in [
        "请求次数微型趋势图",
        "累计 Token 微型趋势图",
        "生成速度微型趋势图",
        "预估费用微型趋势图",
    ] {
        let sp = h
            .find(Role::Image, aria)
            .unwrap_or_else(|| panic!("missing KPI sparkline {aria}"));
        let sp_rect = sp.rect();
        let baseline_pixels = h.snapshot().pixels.clone();

        h.move_to((sp_rect.x + sp_rect.w * 0.45, sp_rect.y + sp_rect.h * 0.5));
        let hover_out = h.frame();
        assert!(
            !hover_out.repaint,
            "sparkline hover under motion=0 must settle cleanly ({aria})"
        );

        let changed = h
            .snapshot()
            .pixels
            .iter()
            .zip(baseline_pixels.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 30,
            "hovering KPI sparkline {aria} should visibly draw tracking crosshair & preview (changed={changed})"
        );

        // Card height and downstream layout must not shift by even 0.01px!
        let sp_after = h.get(Role::Image, aria).rect();
        let token_section_after = h.get(Role::Label, "Token 构成与缓存效率").rect();
        assert!((sp_after.h - sp_rect.h).abs() < 0.01);
        assert!((token_section_after.y - token_section_before.y).abs() < 0.01);

        h.leave();
        h.frame();
    }

    // 2. Hover the stacked Token Composition bar -> focuses segment, shows exact comma + compact + % readout
    let comp = h.app.view.overview.token_composition;
    let ratios = comp.ratios();
    let expected_cache_readout = format!(
        "缓存读取 · {} ({}) · {:.1}%",
        format_comma_u64(comp.cache_read),
        format_compact_count(comp.cache_read, UnitMode::Km),
        ratios[0] * 100.0
    );
    // Cache read is the leftmost largest segment in our fixture
    h.move_to((
        token_bar_before.x + token_bar_before.w * 0.15,
        token_bar_before.y + token_bar_before.h * 0.5,
    ));
    let bar_hover_out = h.frame();
    assert!(!bar_hover_out.repaint);
    assert_eq!(h.app.hovered_token_segment, Some(0));
    assert!(
        h.find(Role::Label, &expected_cache_readout).is_some(),
        "expected exact Token Composition hover readout `{expected_cache_readout}`"
    );

    // Zero vertical layout shift on Token Composition hover
    let trend_after_bar = h.get(Role::Image, "时序趋势图").rect();
    assert!((trend_after_bar.y - trend_chart_before.y).abs() < 0.01);

    // 3. Hover the `思考 Token` legend item -> bidirectional sync highlights segment 2 & updates readout
    let thinking_lbl = h.get(Role::Label, "思考 Token").center();
    let expected_thinking_readout = format!(
        "思考 Token · {} ({}) · {:.1}%",
        format_comma_u64(comp.thinking),
        format_compact_count(comp.thinking, UnitMode::Km),
        ratios[2] * 100.0
    );
    h.move_to(thinking_lbl);
    let legend_hover_out = h.frame();
    assert!(!legend_hover_out.repaint);
    assert_eq!(h.app.hovered_token_segment, Some(2));
    assert!(
        h.find(Role::Label, &expected_thinking_readout).is_some(),
        "expected bidirectional legend hover readout `{expected_thinking_readout}`"
    );

    h.leave();
    let settle = h.frame();
    assert!(!settle.repaint);
    assert_eq!(h.app.hovered_token_segment, None);
}

#[test]
fn overview_anomaly_pulse_bar_jumps_with_tab_persistence_and_shows_healthy_badge_when_clean() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    // Part A: Rich dataset with all 4 anomaly kinds present
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            theme: ThemeMode::Dark,
            unit_mode: UnitMode::Km,
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Overview,
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);
    let ov = h.app.view.overview.clone();
    assert!(ov.error_or_retry_count > 0);
    assert!(ov.cache_anomaly_count > 0);
    assert!(ov.routing_change_count > 0);
    assert!(ov.buffered_tail_count > 0);

    let err_btn = format!("错误/重试 {}", ov.error_or_retry_count);
    let cache_btn = format!("缓存异常 {}", ov.cache_anomaly_count);
    let route_btn = format!("路由异动 {}", ov.routing_change_count);
    let tail_btn = format!("尾部刷出 {}", ov.buffered_tail_count);

    assert!(h.find(Role::Button, &err_btn).is_some());
    assert!(h.find(Role::Button, &cache_btn).is_some());
    assert!(h.find(Role::Button, &route_btn).is_some());
    assert!(h.find(Role::Button, &tail_btn).is_some());
    assert!(h.find(Role::Label, "遥测链路健康 · 无异常告警").is_none());

    // Click `尾部刷出 <N>` -> jumps to Request Trace, applies BufferedTail scope + chip, persists tab!
    h.click(Role::Button, &tail_btn);
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    assert_eq!(h.app.filter.scope, ScopeFilter::BufferedTail);
    assert!(h.find(Role::Label, "范围: 尾部刷出").is_some());
    assert_eq!(h.app.view.filtered_indices.len(), ov.buffered_tail_count);
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );

    // Return to Overview, reset scope, click `缓存异常 <N>` -> jumps with CacheAnomaly scope
    h.app.filter.scope = ScopeFilter::All;
    h.app.set_active_tab(ActiveTab::Overview);
    h.app.rebuild_view_slice();
    h.frame();
    h.click(Role::Button, &cache_btn);
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    assert_eq!(h.app.filter.scope, ScopeFilter::CacheAnomaly);
    assert!(h.find(Role::Label, "范围: 缓存异常").is_some());

    // Part B: Zero-anomaly clean dataset -> shows calm green health badge & zero warning buttons
    let now_ms = fixed_now().timestamp_millis();
    let clean_raw = vec![Arc::new(RawRequestRecord {
        event_id: Arc::from("ev-clean-1"),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: Arc::from("conv-clean"),
        execution_id: None,
        provider_request_id: None,
        provider_response_id: None,
        gen_index: 0,
        timestamp_ms: now_ms - 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(Arc::from("conv-clean")),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from("Gemini Neon (XHigh)"),
        model_enum: Some(1535),
        response_model: Some(Arc::from("gemini-4-neon")),
        response_model_full: None,
        api_provider: Some(Arc::from("google-antigravity")),
        service_tier: Some(Arc::from("standard")),
        tokens: NormalizedTokenUsage::from_raw(2_000, 18_000, 0, 800, 300, 500, true),
        timing: TimingMetrics {
            ttft_ms: Some(500),
            streaming_ms: Some(6_000),
            total_duration_ms: Some(6_500),
        },
        context_window: None,
        status: RequestStatus::Success,
        retries: 0,
        error: None,
        retry_errors: vec![],
        step_indices: vec![],
        source_path: Arc::from("clean.db"),
        from_fallback: false,
    })];
    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let clean_snap = Arc::new(build_snapshot_with_tz(
        clean_raw,
        HashMap::new(),
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));
    let clean_app = TokenTraceApp::with_snapshot(
        clean_snap,
        AppSettings {
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Overview,
            ..Default::default()
        },
        dir.path().join("clean_settings.json"),
        Some(now_ms),
    );
    let h_clean = make_harness(clean_app);
    assert_eq!(h_clean.app.view.overview.error_or_retry_count, 0);
    assert_eq!(h_clean.app.view.overview.cache_anomaly_count, 0);
    assert_eq!(h_clean.app.view.overview.routing_change_count, 0);
    assert_eq!(h_clean.app.view.overview.buffered_tail_count, 0);
    assert!(
        h_clean
            .find(Role::Label, "遥测链路健康 · 无异常告警")
            .is_some(),
        "clean slice must show steady green health badge"
    );
    assert!(h_clean.find(Role::Button, "错误/重试 0").is_none());
    assert!(h_clean.find(Role::Button, "缓存异常 0").is_none());
    assert!(h_clean.find(Role::Button, "路由异动 0").is_none());
    assert!(h_clean.find(Role::Button, "尾部刷出 0").is_none());
}

#[test]
fn overview_heatmap_vitals_model_health_dual_drilldown_and_project_micro_heatmap_hover() {
    use token_trace::ChartMetric;
    use token_trace::charts::compute_heatmap_vitals;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();
    let app = TokenTraceApp::with_snapshot(
        snap,
        AppSettings {
            theme: ThemeMode::Dark,
            unit_mode: UnitMode::Km,
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Overview,
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // 1. Verify Heatmap header vitals (`活跃天数`, `连续活跃`, `单日峰值`) & 5-step `少`/`多` legend
    let expected_vitals = compute_heatmap_vitals(
        &h.app.view.overview.heatmap_371,
        ChartMetric::Tokens,
        UnitMode::Km,
    );
    assert!(expected_vitals.active_days > 0);
    assert!(
        h.find(
            Role::Label,
            &format!("活跃天数: {} 天", expected_vitals.active_days)
        )
        .is_some(),
        "heatmap header must display computed 活跃天数 MetricPill"
    );
    assert!(
        h.find(
            Role::Label,
            &format!(
                "连续活跃: {} 天 / 最长 {} 天",
                expected_vitals.current_streak, expected_vitals.max_streak
            )
        )
        .is_some(),
        "heatmap header must display computed 连续活跃 MetricPill"
    );
    assert!(
        h.find(
            Role::Label,
            &format!("单日峰值: {}", expected_vitals.peak_day_label)
        )
        .is_some(),
        "heatmap header must display computed 单日峰值 MetricPill"
    );
    assert!(h.find(Role::Label, "少").is_some());
    assert!(h.find(Role::Label, "多").is_some());

    // Hovering the Trend Chart activates moving-average + crosshair tooltip and settles cleanly
    let trend_rect = h.get(Role::Image, "时序趋势图").rect();
    let trend_before = h.snapshot().pixels.clone();
    h.move_to((trend_rect.x + trend_rect.w * 0.5, trend_rect.y + 80.0));
    let trend_out = h.frame();
    assert!(!trend_out.repaint);
    assert!(h.app.hovered_trend_idx.is_some());
    let trend_changed = h
        .snapshot()
        .pixels
        .iter()
        .zip(trend_before.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(trend_changed > 80);
    h.leave();
    h.frame();

    // 2. Scroll down to Model Health Timeline -> hover slice & click for dual-dimension drill-down
    h.scroll_at((760.0, 500.0), 0.0, 620.0);
    h.frame();
    let health_row = h.app.view.overview.model_health[0].clone();
    let active_slice_idx = health_row
        .slice_details
        .iter()
        .position(|s| s.total_requests > 0)
        .expect("fixture top model must have at least one populated health slice");
    let expected_slice = health_row.slice_details[active_slice_idx];
    let health_aria = format!("{} 健康度时间轴", health_row.model);
    let strip_rect = h
        .find(Role::Image, &health_aria)
        .unwrap_or_else(|| panic!("missing health strip {health_aria}"))
        .rect();

    // Compute exact X coordinate of `active_slice_idx` inside the 32-slice strip
    let gap = 2.5_f32;
    let cell_w = ((strip_rect.w - gap * 31.0) / 32.0).max(2.0);
    let slice_cx = strip_rect.x + active_slice_idx as f32 * (cell_w + gap) + cell_w * 0.5;
    let slice_cy = strip_rect.y + strip_rect.h * 0.5;

    h.move_to((slice_cx, slice_cy));
    let health_hover_out = h.frame();
    assert!(!health_hover_out.repaint);
    assert_eq!(h.app.hovered_health_cell, Some((0, active_slice_idx)));
    assert!(
        !h.all(Role::Tooltip).is_empty(),
        "hovering a 32-slice Model Health cell must display a floating tooltip"
    );

    // Click slice -> applies BOTH `filter.model` and `filter.time_slice`!
    h.click_at((slice_cx, slice_cy));
    h.frame();
    assert_eq!(
        h.app.filter.model.as_deref(),
        Some(health_row.model.as_str())
    );
    let applied_ts = h
        .app
        .filter
        .time_slice
        .as_ref()
        .expect("clicking a Model Health slice must apply TimeSliceFilter");
    assert_eq!(applied_ts.start_ms, expected_slice.start_ms);
    assert_eq!(applied_ts.end_ms, expected_slice.end_ms);
    assert_eq!(
        h.app.view.filtered_indices.len() as u32,
        expected_slice.total_requests,
        "dual model+slice filter must match exact slice request count"
    );

    // Clear filters for Project micro-heatmap + Breakdown Table checks
    h.app.filter.reset_non_time_filters();
    h.app.rebuild_view_slice();
    h.frame();

    // 3. Scroll to Project/Workspace distribution -> hover 28-bucket micro-heatmap strip
    h.scroll_at((760.0, 500.0), 0.0, 480.0);
    h.frame();
    let top_project = h.app.view.overview.project_usages[0].project_label.clone();
    let micro_aria = format!("{top_project} 活跃度微缩条");
    let micro_rect = h
        .find(Role::Image, &micro_aria)
        .unwrap_or_else(|| panic!("missing project micro-heatmap {micro_aria}"))
        .rect();
    h.move_to((
        micro_rect.x + micro_rect.w * 0.5,
        micro_rect.y + micro_rect.h * 0.5,
    ));
    let proj_hover_out = h.frame();
    assert!(!proj_hover_out.repaint);
    assert!(
        h.app
            .hovered_project_bucket
            .is_some_and(|(r, b)| r == 0 && b < 28),
        "hovering project 28-bucket micro-heatmap must record hovered bucket, got {:?}",
        h.app.hovered_project_bucket
    );
    assert!(
        !h.all(Role::Tooltip).is_empty(),
        "hovering project 28-bucket micro-heatmap must show floating slice tooltip"
    );
    h.leave();
    h.frame();

    // 4. Scroll to Model Statistics Breakdown Table -> verify MicroBars, variant expand pill,
    //    tree-guided `↳ responseModel` rows, and click-to-drill-down persistence!
    h.scroll_at((760.0, 500.0), 0.0, 600.0);
    h.frame();
    assert!(
        h.find(Role::Meter, "Gemini Neon (XHigh) Token 份额")
            .is_some(),
        "breakdown table must render inline Token share MicroBar"
    );
    assert!(
        h.find(Role::Meter, "Gemini Neon (XHigh) 缓存命中率")
            .is_some(),
        "breakdown table must render inline cache hit rate MicroBar"
    );

    // Click variant expand pill `Gemini Neon (XHigh) · 2 变体` -> reveals `↳ gemini-4-neon-control`
    h.click(Role::Button, "Gemini Neon (XHigh) · 2 变体");
    h.frame();
    let child_el = h
        .find(Role::Label, "↳ gemini-4-neon-control")
        .expect("clicking variant pill must reveal ↳ gemini-4-neon-control child row");
    h.click_at(child_el.center());
    h.frame();
    assert_eq!(h.app.active_tab, ActiveTab::Requests);
    assert_eq!(h.app.filter.model.as_deref(), Some("Gemini Neon (XHigh)"));
    assert_eq!(
        h.app.filter.response_model.as_deref(),
        Some("gemini-4-neon-control")
    );
    assert_eq!(
        load_settings_from(&settings_path).last_active_tab,
        ActiveTab::Requests
    );
}

#[test]
fn overview_responsive_layout_zero_overflow_at_1024x680_narrow_window() {
    use token_trace::sidebar::SIDEBAR_EXPANDED_W;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    for theme_mode in [ThemeMode::Dark, ThemeMode::Light] {
        let app = TokenTraceApp::with_snapshot(
            Arc::clone(&snap),
            AppSettings {
                theme: theme_mode,
                unit_mode: UnitMode::Km,
                default_time_range: TimeRangePreset::Last30d,
                last_active_tab: ActiveTab::Overview,
                sidebar_collapsed: false,
                ..Default::default()
            },
            settings_path.clone(),
            Some(fixed_now().timestamp_millis()),
        );
        let mut h = make_harness_with_size(app, 1024, 680);
        assert_frame_non_blank(h.snapshot());
        assert!(
            !h.frame().repaint,
            "narrow 1024x680 overview must settle cleanly ({theme_mode:?})"
        );

        // At 1024x680 with expanded sidebar (204px), KPI matrix degrades to 2x2 grid with zero overflow
        let kpi1 = h.get(Role::Label, "请求次数").rect();
        let kpi2 = h.get(Role::Label, "累计 Token").rect();
        let kpi3 = h.get(Role::Label, "生成速度 & TTFT").rect();
        let kpi4 = h.get(Role::Label, "预估等效费用").rect();

        assert!(
            (kpi1.y - kpi2.y).abs() < 2.0
                && kpi3.y > kpi1.y + 40.0
                && (kpi3.y - kpi4.y).abs() < 2.0,
            "KPI cards must wrap cleanly into 2x2 grid at 1024x680 ({kpi1:?}, {kpi2:?}, {kpi3:?}, {kpi4:?})"
        );

        for (name, r) in [
            ("请求次数", kpi1),
            ("累计 Token", kpi2),
            ("生成速度 & TTFT", kpi3),
            ("预估等效费用", kpi4),
        ] {
            assert!(
                r.x >= SIDEBAR_EXPANDED_W && r.right() <= 1024.0 + 0.5,
                "KPI label {name} overflowed 1024px viewport: {r:?}"
            );
        }

        // Scroll to bottom and verify Model Breakdown Table 8 headers all fit <= 1024px!
        h.scroll_at((600.0, 420.0), 0.0, 1800.0);
        h.frame();
        for col in [
            "模型",
            "请求数",
            "总 Token",
            "缓存命中率",
            "预估费用",
            "平均 TTFT",
            "平均速度",
            "峰值速度",
        ] {
            let r = h
                .find(Role::Label, col)
                .unwrap_or_else(|| panic!("missing breakdown column header {col} at 1024x680"))
                .rect();
            assert!(
                r.x >= SIDEBAR_EXPANDED_W && r.right() <= 1024.0 + 0.5,
                "breakdown table header `{col}` overflowed 1024px viewport: {r:?}"
            );
        }
    }
}

#[test]
fn requests_workbench_toolbar_density_persisted_widths_and_inline_micro_bars() {
    use token_trace::TableDensity;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let now_ms = fixed_now().timestamp_millis();

    let mut sessions = HashMap::new();
    sessions.insert(
        Arc::from("conv-wb"),
        SessionMetadata {
            conversation_id: Arc::from("conv-wb"),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some(Arc::from("请求工作台微条与密度回归会话")),
            workspace_path: Some(Arc::from(r"E:\work\token-trace")),
            git_branch: Some(Arc::from("main")),
            source_path: Arc::from("wb.db"),
            ..Default::default()
        },
    );

    let raws = vec![
        // Row 2: Matched row with NO cache_hit_rate (0 input) and 0 output -> no micro-bars!
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-wb-empty"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-wb"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 0,
            timestamp_ms: now_ms - 180_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-wb")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Carbon (High)"),
            model_enum: Some(1427),
            response_model: Some(Arc::from("gemini-4-carbon")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(0, 0, 0, 0, 0, 0, true),
            timing: TimingMetrics::default(),
            context_window: None,
            status: RequestStatus::Canceled,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("wb.db"),
            from_fallback: false,
        }),
        // Row 1: Matched row WITH cache_hit_rate and thinking/output -> both inline 2px micro-bars!
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-wb-matched"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-wb"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 1,
            timestamp_ms: now_ms - 120_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-wb")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Helium (XHigh)"),
            model_enum: Some(1559),
            response_model: Some(Arc::from("gemini-4-helium")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(2_000, 18_000, 0, 100, 80, 20, true),
            timing: TimingMetrics {
                ttft_ms: Some(520),
                streaming_ms: Some(1_800),
                total_duration_ms: Some(2_320),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("wb.db"),
            from_fallback: false,
        }),
        // Row 0: Variant row -> 2 lines taller than Matched in both densities!
        Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-wb-variant"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-wb"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 2,
            timestamp_ms: now_ms - 60_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-wb")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: Some(1535),
            response_model: Some(Arc::from("gemini-4-neon-control")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1_500, 12_500, 0, 240, 120, 120, true),
            timing: TimingMetrics {
                ttft_ms: Some(410),
                streaming_ms: Some(1_900),
                total_duration_ms: Some(2_310),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("wb.db"),
            from_fallback: false,
        }),
    ];

    let mut detected = HashSet::new();
    detected.insert(HarnessId::GoogleAntigravity);
    let snap = Arc::new(build_snapshot_with_tz(
        raws,
        sessions,
        &detected,
        ScanStats::default(),
        vec![],
        &Local,
    ));

    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            theme: ThemeMode::Light,
            default_time_range: TimeRangePreset::All,
            last_active_tab: ActiveTab::Requests,
            ..Default::default()
        },
        settings_path.clone(),
        Some(now_ms),
    );
    let mut h = make_harness(app);

    // 1. Verify orbital toolbar MetricPills & density toggle
    assert!(h.find(Role::Label, "请求数: 3").is_some());
    assert!(h.find(Role::RadioButton, "紧凑").is_some());
    assert!(h.find(Role::RadioButton, "舒适").is_some());
    assert!(h.find(Role::Button, "重置列宽").is_some());

    // 2. Verify row-unique inline 2px MicroBars appear on populated rows and omit on zero rows
    let cache_meter = h
        .find(Role::Meter, "ev-wb-matched 缓存命中率")
        .expect("populated cache hit rate row must render inline 2px MicroBar");
    assert!((cache_meter.rect().h - 2.0).abs() < 0.5);
    let out_meter = h
        .find(Role::Meter, "ev-wb-matched 输出构成")
        .expect("populated output row must render inline 2px MicroBar");
    assert!((out_meter.rect().h - 2.0).abs() < 0.5);
    assert!(
        h.find(Role::Meter, "ev-wb-empty 缓存命中率").is_none(),
        "row without cache_hit_rate must omit cache micro-bar"
    );
    assert!(
        h.find(Role::Meter, "ev-wb-empty 输出构成").is_none(),
        "row with output_tokens == 0 must omit output micro-bar"
    );

    // 3. Compact density: Matched row WITH micro-bars has exact same height as Matched row WITHOUT
    //    micro-bars, strictly shorter than Variant row, and purple `80` remains intact!
    let rows_compact = h.all(Role::Row);
    assert_eq!(rows_compact.len(), 3);
    let compact_variant_h = rows_compact[0].rect().h;
    let compact_matched_h = rows_compact[1].rect().h;
    let compact_empty_h = rows_compact[2].rect().h;
    assert!(
        (compact_matched_h - compact_empty_h).abs() < 1.5,
        "inline 2px MicroBars must not increase Matched row height in Compact ({compact_matched_h} vs {compact_empty_h})"
    );
    assert!(
        compact_matched_h < compact_variant_h,
        "Compact Matched row ({compact_matched_h}) must stay shorter than Variant row ({compact_variant_h})"
    );
    let think_80 = h
        .all(Role::Label)
        .into_iter()
        .find(|el| {
            el.name() == Some("80")
                && el.rect().y >= rows_compact[1].rect().y - 1.0
                && el.rect().bottom() <= rows_compact[1].rect().bottom() + 1.0
        })
        .expect("thinking count 80 must render in matched row");
    assert!(rect_has_purple_thinking_pixels(
        h.snapshot(),
        think_80.rect()
    ));

    // 4. Switch to `舒适` (Comfortable) density -> rows get taller, invariant still holds, persists!
    h.click(Role::RadioButton, "舒适");
    h.frame();
    assert_eq!(
        h.app.settings.request_table_density,
        TableDensity::Comfortable
    );
    assert_eq!(
        load_settings_from(&settings_path).request_table_density,
        TableDensity::Comfortable
    );

    let rows_comfort = h.all(Role::Row);
    let comfort_variant_h = rows_comfort[0].rect().h;
    let comfort_matched_h = rows_comfort[1].rect().h;
    let comfort_empty_h = rows_comfort[2].rect().h;
    assert!(
        comfort_matched_h > compact_matched_h + 4.0,
        "Comfortable rows ({comfort_matched_h}) must be taller than Compact rows ({compact_matched_h})"
    );
    assert!(
        (comfort_matched_h - comfort_empty_h).abs() < 1.5,
        "inline 2px MicroBars must not increase Matched row height in Comfortable ({comfort_matched_h} vs {comfort_empty_h})"
    );
    assert!(
        comfort_matched_h < comfort_variant_h,
        "Comfortable Matched row ({comfort_matched_h}) must stay shorter than Variant row ({comfort_variant_h})"
    );

    // 5. Drag `模型` splitter wider -> persists custom column width to settings.json -> survives relaunch!
    let model_w_default = h.get(Role::ColumnHeader, "模型").rect().w;
    let splitter = h.get(Role::Splitter, "模型").center();
    h.drag_at(splitter, (splitter.0 + 70.0, splitter.1));
    h.frame();
    let persisted_after_drag = load_settings_from(&settings_path);
    let saved_model_w = persisted_after_drag
        .request_column_widths
        .as_ref()
        .and_then(|v| v.get(2))
        .and_then(|&w| w)
        .expect("dragging column splitter must persist custom width to settings.json");
    assert!(f32::from(saved_model_w) > model_w_default + 40.0);

    // Relaunch with persisted settings.json -> restores Comfortable density + custom `模型` column width!
    let relaunched = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        load_settings_from(&settings_path),
        settings_path.clone(),
        Some(now_ms),
    );
    let mut h2 = make_harness(relaunched);
    assert_eq!(
        h2.app.settings.request_table_density,
        TableDensity::Comfortable
    );
    assert!(
        h2.get(Role::ColumnHeader, "模型").rect().w > model_w_default + 40.0,
        "relaunched app must restore persisted custom column width"
    );
    assert!(
        h2.all(Role::Row)[1].rect().h > compact_matched_h + 4.0,
        "relaunched app must restore Comfortable row density"
    );

    // 6. Click `重置列宽` -> restores default width and clears request_column_widths back to None!
    h2.click(Role::Button, "重置列宽");
    h2.frame();
    assert!(!h2.app.has_custom_column_widths());
    assert_eq!(
        load_settings_from(&settings_path).request_column_widths,
        None
    );
    assert!(
        (h2.get(Role::ColumnHeader, "模型").rect().w - model_w_default).abs() < 2.0,
        "resetting column widths must restore default `模型` column width"
    );
}

#[test]
fn requests_row_right_click_context_menu_actions_and_conditional_parent_item() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Requests,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // Locate a Primary row (`ev-compaction-01` is top row 0) and the Subagent row (`ev-sub-buffered`, row 1)
    let primary_row_idx = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-compaction-01")
        .expect("ev-compaction-01 must exist");
    let subagent_row_idx = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-sub-buffered")
        .expect("ev-sub-buffered must exist");

    // 1. Secondary-click Primary/Compaction row (no parent session):
    //    `过滤父会话` MUST be hidden while all other 5 forensic items appear!
    let primary_center = h.all(Role::Row)[primary_row_idx].center();
    h.secondary_click_at(primary_center);
    h.frame();
    assert_eq!(
        h.app.selected_event_id.as_deref(),
        Some("ev-compaction-01"),
        "right-clicking a row must anchor selection on that row"
    );
    assert!(
        h.find(Role::Label, "Token 精确明细").is_none(),
        "right-clicking alone must not open detail sheet"
    );
    assert!(h.find(Role::MenuItem, "查看请求详情").is_some());
    assert!(h.find(Role::MenuItem, "仅看此会话").is_some());
    assert!(
        h.find(Role::MenuItem, "过滤父会话").is_none(),
        "non-subagent row without parent cascade must omit `过滤父会话`"
    );
    assert!(h.find(Role::MenuItem, "按此模型筛选").is_some());
    assert!(h.find(Role::MenuItem, "复制 Event ID").is_some());
    assert!(h.find(Role::MenuItem, "复制完整 JSON").is_some());

    // Choose `复制 Event ID` -> writes exact event_id to clipboard!
    let copy_id_out = h.click(Role::MenuItem, "复制 Event ID");
    assert_eq!(copy_id_out.clipboard.as_deref(), Some("ev-compaction-01"));
    h.frame();

    // 2. Secondary-click Subagent row (`ev-sub-buffered`) -> `过滤父会话` MUST appear!
    let sub_center = h.all(Role::Row)[subagent_row_idx].center();
    h.secondary_click_at(sub_center);
    h.frame();
    assert_eq!(h.app.selected_event_id.as_deref(), Some("ev-sub-buffered"));
    assert!(
        h.find(Role::MenuItem, "过滤父会话").is_some(),
        "subagent row with parent_cascade_id must expose `过滤父会话`"
    );

    // Choose `复制完整 JSON` -> writes valid JSON containing `ev-sub-buffered`!
    let copy_json_out = h.click(Role::MenuItem, "复制完整 JSON");
    let copied_json = copy_json_out
        .clipboard
        .as_deref()
        .expect("复制完整 JSON must populate clipboard");
    let parsed: serde_json::Value =
        serde_json::from_str(copied_json).expect("copied JSON must be valid JSON");
    assert_eq!(parsed[0]["event_id"].as_str(), Some("ev-sub-buffered"));
    h.frame();

    // 3. Choose `查看请求详情` -> opens Request Detail Inspector for `ev-sub-buffered`!
    let sub_center2 = h.all(Role::Row)[subagent_row_idx].center();
    h.secondary_click_at(sub_center2);
    h.frame();
    h.click(Role::MenuItem, "查看请求详情");
    h.frame();
    assert!(
        h.find(Role::Label, "Token 精确明细").is_some(),
        "`查看请求详情` menu item must open Request Detail sheet"
    );
    h.key(cpui::Key::Escape);
    h.frame();
    assert!(
        h.find(Role::Label, "Token 精确明细").is_none(),
        "request-detail sheet must close on Escape"
    );

    // 4. Choose `过滤父会话` -> filters to parent `conv-main-1`!
    let sub_center3 = h.all(Role::Row)[subagent_row_idx].center();
    h.secondary_click_at(sub_center3);
    h.frame();
    h.click(Role::MenuItem, "过滤父会话");
    h.frame();
    assert_eq!(h.app.filter.conversation_id.as_deref(), Some("conv-main-1"));
    assert!(!h.app.view.filtered_indices.is_empty());

    // Reset filters, then verify `仅看此会话` and `按此模型筛选`!
    h.app.filter.reset_non_time_filters();
    h.app.rebuild_view_slice();
    h.frame();

    let sub_idx_again = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-sub-buffered")
        .unwrap();
    let sub_center4 = h.all(Role::Row)[sub_idx_again].center();
    h.secondary_click_at(sub_center4);
    h.frame();
    h.click(Role::MenuItem, "仅看此会话");
    h.frame();
    assert_eq!(h.app.filter.conversation_id.as_deref(), Some("conv-sub-1"));

    h.app.filter.reset_non_time_filters();
    h.app.rebuild_view_slice();
    h.frame();

    let sub_idx_model = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-sub-buffered")
        .unwrap();
    let sub_center5 = h.all(Role::Row)[sub_idx_model].center();
    h.secondary_click_at(sub_center5);
    h.frame();
    h.click(Role::MenuItem, "按此模型筛选");
    h.frame();
    assert_eq!(h.app.filter.model.as_deref(), Some("Gemini Helium (High)"));
    assert_eq!(h.app.filter.response_model, None);
}

#[test]
fn detail_sheet_timing_waterfall_context_micro_bars_and_bracket_keyboard_stepping() {
    use cpui::{Key, Shortcut};

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Requests,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // Select `ev-sub-buffered` (row 1: has Context Window categories AND Buffered Tail Flush timing!)
    let sub_idx = h
        .app
        .view
        .find_row_by_event_id(&h.app.snapshot, "ev-sub-buffered")
        .expect("ev-sub-buffered must exist");
    h.app.select_row(Some(sub_idx));
    h.app.pending_open_dialog = Some("request-detail");
    h.frame();
    h.frame();

    // 1. Verify `[` / `]` ShortcutPills alongside exact `"上一条"` / `"下一条"` buttons
    assert!(h.find(Role::Button, "上一条").is_some());
    assert!(h.find(Role::Button, "下一条").is_some());
    assert!(
        h.all(Role::Label).iter().any(|el| el.name() == Some("[")),
        "detail inspector header must display `[` ShortcutPill"
    );
    assert!(
        h.all(Role::Label).iter().any(|el| el.name() == Some("]")),
        "detail inspector header must display `]` ShortcutPill"
    );

    // 2. Verify Context Window overall + per-positive-category proportional MicroBars
    assert!(
        h.find(Role::Meter, "上下文窗口总占用率").is_some(),
        "Context Window card must render overall utilization MicroBar"
    );
    assert!(
        h.find(Role::Meter, "系统提示 占用占比").is_some(),
        "positive context category must render proportional MicroBar"
    );
    assert!(
        h.find(Role::Meter, "文件检索内容 占用占比").is_some(),
        "positive context category must render proportional MicroBar"
    );

    // 3. Scroll down slightly if needed to locate TimingWaterfall, verify Role::Image & hover tooltip!
    let wf = match h.find(Role::Image, "请求时延瀑布图") {
        Some(el) => el,
        None => {
            h.scroll_at((1280.0, 480.0), 0.0, 240.0);
            h.frame();
            h.get(Role::Image, "请求时延瀑布图")
        }
    };
    let wf_rect = wf.rect();
    assert!(wf_rect.w > 260.0 && wf_rect.h >= 50.0);

    // Hover trailing amber Buffered Tail Flush end of TimingWaterfall -> tooltip displays `尾部刷出`!
    h.move_to((wf_rect.x + wf_rect.w - 6.0, wf_rect.y + 26.0));
    let wf_hover_out = h.frame();
    assert!(!wf_hover_out.repaint);
    assert!(
        !h.all(Role::Tooltip).is_empty(),
        "hovering TimingWaterfall in detail sheet must show tooltip"
    );
    assert!(
        h.all(Role::Label)
            .iter()
            .any(|el| el.name().is_some_and(|n| n.contains("尾部刷出"))),
        "buffered-tail waterfall hover tooltip must describe 尾部刷出"
    );
    h.leave();
    h.frame();

    // 4. Press `]` to step to `下一条`, then `[` to step back to `上一条`, then `[` again to row 0!
    let before_ev = h.app.selected_event_id.clone().unwrap();
    h.shortcut(Shortcut::new(']'));
    h.frame();
    assert_eq!(h.app.selected_row, Some(sub_idx + 1));
    assert_ne!(h.app.selected_event_id.as_deref(), Some(before_ev.as_str()));

    h.shortcut(Shortcut::new('['));
    h.frame();
    assert_eq!(h.app.selected_row, Some(sub_idx));
    assert_eq!(h.app.selected_event_id.as_deref(), Some(before_ev.as_str()));

    // Stepping clamped at row 0: press `[` twice from row 1 -> stops at 0 without underflow!
    h.shortcut(Shortcut::new('['));
    h.frame();
    assert_eq!(h.app.selected_row, Some(0));
    h.shortcut(Shortcut::new('['));
    h.frame();
    assert_eq!(h.app.selected_row, Some(0));

    // 5. While Command Palette (higher modal with focused search input) is open, `[` / `]` must
    //    NOT step the underlying Request Detail sheet!
    h.shortcut(Shortcut::command('k'));
    h.frame();
    assert!(h.find(Role::TextInput, "命令搜索").is_some());
    h.shortcut(Shortcut::new(']'));
    h.frame();
    assert_eq!(
        h.app.selected_row,
        Some(0),
        "`]` while Command Palette is open must not step underlying detail sheet"
    );
    h.key(Key::Escape);
    h.frame();

    // 6. Close Detail Inspector -> `[` / `]` outside detail sheet must not step rows unexpectedly!
    h.key(Key::Escape);
    h.frame();
    assert!(h.find(Role::Label, "Token 精确明细").is_none());
    h.shortcut(Shortcut::new(']'));
    h.frame();
    assert_eq!(
        h.app.selected_row,
        Some(0),
        "`]` after closing Detail Inspector must not step selection"
    );
}

#[test]
fn harness_catalog_instant_search_and_settings_density_and_layout_reset() {
    use token_trace::TableDensity;

    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Requests,
            window_width: Some(1680),
            window_height: Some(980),
            window_maximized: true,
            request_table_density: TableDensity::Compact,
            request_column_widths: Some(vec![None, None, Some(288)]),
            ..Default::default()
        },
        settings_path.clone(),
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness(app);

    // 1. Open 25-Harness Support Catalog drawer -> verify status capsules & all 3 full groups
    h.click(Role::Button, "支持列表 (1 / 25)");
    h.frame();
    assert!(h.find(Role::Label, "已支持 1").is_some());
    assert!(h.find(Role::Label, "规划中 24").is_some());
    assert!(h.find(Role::Label, "CLI 与终端 AI Harness (14)").is_some());
    assert!(h.find(Role::Label, "AI IDE 与桌面客户端 (6)").is_some());
    assert!(h.find(Role::Label, "IDE 扩展与插件 Harness (5)").is_some());

    // Type vendor keyword `Anthropic` -> filters in real time to Claude Code only!
    h.click(Role::TextInput, "搜索支持列表");
    h.frame();
    h.type_text("Anthropic");
    h.frame();
    assert_eq!(h.app.harness_catalog_query, "Anthropic");
    assert!(h.find(Role::Label, "Claude Code").is_some());
    assert!(h.find(Role::Label, "Cursor").is_none());
    assert!(h.find(Role::Label, "Cline").is_none());
    assert!(h.find(Role::Label, "匹配 1 / 25").is_some());

    // Type host keyword `JetBrains` -> matches Continue & GitHub Copilot Extension!
    h.app.harness_catalog_query = "JetBrains".to_string();
    h.frame();
    assert!(h.find(Role::Label, "Continue").is_some());
    assert!(
        h.find(Role::Label, "GitHub Copilot (VS Code / JetBrains)")
            .is_some()
    );
    assert!(h.find(Role::Label, "Claude Code").is_none());

    // Type unmatched query -> shows empty search feedback + `清空搜索` button -> clears & restores all 25!
    h.app.harness_catalog_query = "no-such-harness-zzz".to_string();
    h.frame();
    assert!(h.find(Role::Label, "未找到匹配的 AI Harness").is_some());
    h.click(Role::Button, "清空搜索");
    h.frame();
    assert!(h.app.harness_catalog_query.is_empty());
    assert!(h.find(Role::Label, "CLI 与终端 AI Harness (14)").is_some());
    assert!(h.find(Role::Label, "AI IDE 与桌面客户端 (6)").is_some());
    assert!(h.find(Role::Label, "IDE 扩展与插件 Harness (5)").is_some());

    h.click(Role::Button, "关闭");
    h.frame();

    // 2. Open Settings sheet -> switch `请求列表密度` to `舒适` and click `重置窗口与列宽布局`!
    assert!(h.app.has_custom_column_widths());
    let compact_row_h = h.all(Role::Row)[0].rect().h;

    h.click(Role::Button, "设置");
    h.frame();
    assert!(h.find(Role::Label, "请求列表密度").is_some());
    assert!(h.find(Role::Button, "重置窗口与列宽布局").is_some());

    h.click(Role::RadioButton, "舒适");
    h.frame();
    assert_eq!(
        h.app.settings.request_table_density,
        TableDensity::Comfortable
    );
    assert_eq!(
        load_settings_from(&settings_path).request_table_density,
        TableDensity::Comfortable
    );

    h.click(Role::Button, "重置窗口与列宽布局");
    h.frame();
    assert!(!h.app.has_custom_column_widths());
    let cleared = load_settings_from(&settings_path);
    assert_eq!(cleared.window_width, None);
    assert_eq!(cleared.window_height, None);
    assert!(!cleared.window_maximized);
    assert_eq!(cleared.request_column_widths, None);

    h.click(Role::Button, "完成");
    h.frame();

    // Confirm underlying Request Trace immediately reflects Comfortable density!
    let comfort_row_h = h.all(Role::Row)[0].rect().h;
    assert!(
        comfort_row_h > compact_row_h + 4.0,
        "switching density in Settings must update Request Trace rows immediately ({compact_row_h} -> {comfort_row_h})"
    );
}

#[test]
fn orbital_empty_states_render_radar_hero_in_both_themes_and_settle_zero_motion() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");

    for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
        // State 1: Initial background indexing progress
        {
            let mut app = TokenTraceApp::new_indexing_headless(
                EngineProgress {
                    phase: IndexPhase::Parsing,
                    total_sources: 100,
                    processed_sources: 42,
                    cached_sources: 30,
                    parsed_sources: 12,
                },
                settings_path.clone(),
            );
            app.settings.theme = theme_mode;
            let mut h = make_harness(app);
            assert!(
                !h.frame().repaint,
                "State 1 indexing hero must settle with zero repaint under motion=0 ({theme_mode:?})"
            );
            assert!(h.find(Role::Image, "遥测索引星轨雷达图").is_some());
            assert!(h.find(Role::Label, "正在索引本地遥测数据").is_some());
            assert_frame_non_blank(h.snapshot());
        }

        // State 2: Active Harness not detected
        {
            let app = TokenTraceApp::with_snapshot(
                Arc::new(AnalyticsSnapshot::default()),
                AppSettings {
                    theme: theme_mode,
                    ..Default::default()
                },
                settings_path.clone(),
                Some(fixed_now().timestamp_millis()),
            );
            let mut h = make_harness(app);
            assert!(
                !h.frame().repaint,
                "State 2 undetected hero must settle with zero repaint under motion=0 ({theme_mode:?})"
            );
            assert!(h.find(Role::Image, "未检测到 Harness 星轨雷达图").is_some());
            assert!(h.find(Role::Button, "配置自定义扫描目录").is_some());
            assert_frame_non_blank(h.snapshot());
        }

        // State 3: Empty selected time range while historical records exist
        {
            let snap = build_rich_fixture_snapshot();
            let future_ms = (fixed_now() + Duration::days(2)).timestamp_millis();
            let app = TokenTraceApp::with_snapshot(
                snap,
                AppSettings {
                    theme: theme_mode,
                    default_time_range: TimeRangePreset::Today,
                    ..Default::default()
                },
                settings_path.clone(),
                Some(future_ms),
            );
            let mut h = make_harness(app);
            assert!(
                !h.frame().repaint,
                "State 3 empty time-range hero must settle with zero repaint under motion=0 ({theme_mode:?})"
            );
            assert!(h.find(Role::Image, "空时间范围星轨雷达图").is_some());
            assert!(h.find(Role::Button, "切换至近 30 天").is_some());
            assert_frame_non_blank(h.snapshot());
        }

        // State 4: Zero matches for active filters
        {
            let snap = build_rich_fixture_snapshot();
            let mut app = TokenTraceApp::with_snapshot(
                snap,
                AppSettings {
                    theme: theme_mode,
                    default_time_range: TimeRangePreset::All,
                    ..Default::default()
                },
                settings_path.clone(),
                Some(fixed_now().timestamp_millis()),
            );
            app.filter.search_query = "never-matches-000".to_string();
            app.rebuild_view_slice();
            let mut h = make_harness(app);
            assert!(
                !h.frame().repaint,
                "State 4 empty filter hero must settle with zero repaint under motion=0 ({theme_mode:?})"
            );
            assert!(h.find(Role::Image, "筛选无匹配星轨雷达图").is_some());
            assert!(h.find(Role::Button, "重置全部筛选").is_some());
            assert_frame_non_blank(h.snapshot());
        }

        // Fallback State: Detected harness root with 0 LLM requests yet
        {
            let mut detected = HashSet::new();
            detected.insert(HarnessId::GoogleAntigravity);
            let detected_empty_snap = Arc::new(build_snapshot_with_tz(
                vec![],
                HashMap::new(),
                &detected,
                ScanStats::default(),
                vec![],
                &Local,
            ));
            let app = TokenTraceApp::with_snapshot(
                detected_empty_snap,
                AppSettings {
                    theme: theme_mode,
                    ..Default::default()
                },
                settings_path.clone(),
                Some(fixed_now().timestamp_millis()),
            );
            let mut h = make_harness(app);
            assert!(
                !h.frame().repaint,
                "Detected zero-request hero must settle with zero repaint under motion=0 ({theme_mode:?})"
            );
            assert!(h.find(Role::Image, "零请求目录星轨雷达图").is_some());
            assert!(
                h.find(Role::Label, "已检测到数据目录，但尚未记录到 LLM 请求")
                    .is_some()
            );
            assert_frame_non_blank(h.snapshot());
        }
    }
}

#[test]
fn icon_only_buttons_expose_chinese_tooltips_and_labels_across_views() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let snap = build_rich_fixture_snapshot();

    // 1. Collapsed sidebar + narrow 1024x680 topbar: all icon-only controls expose Chinese labels
    //    and non-empty Chinese tooltips upon resting hover!
    let app = TokenTraceApp::with_snapshot(
        Arc::clone(&snap),
        AppSettings {
            default_time_range: TimeRangePreset::Last30d,
            last_active_tab: ActiveTab::Requests,
            sidebar_collapsed: true,
            ..Default::default()
        },
        settings_path,
        Some(fixed_now().timestamp_millis()),
    );
    let mut h = make_harness_with_size(app, 1024, 680);

    for name in [
        "展开侧边栏",
        "全部 Harness",
        "Google Antigravity",
        "支持列表 (1 / 25)",
        "命令面板",
        "刷新",
        "导出 CSV",
        "导出 JSON",
    ] {
        let btn = h.find(Role::Button, name).unwrap_or_else(|| {
            panic!("expected icon-only button `{name}` to have accessible label")
        });
        h.move_to(btn.center());
        h.advance(std::time::Duration::from_millis(700));
        assert!(
            !h.all(Role::Tooltip).is_empty(),
            "hovering icon-only button `{name}` must show a non-empty Chinese tooltip"
        );
        h.leave();
        h.frame();
    }

    // 2. Detail Inspector copy icon-only buttons also carry Chinese accessible labels & tooltips
    h.app.select_row(Some(0));
    h.app.pending_open_dialog = Some("request-detail");
    h.frame();
    h.frame();
    h.scroll_at((780.0, 480.0), 0.0, 620.0);
    h.frame();
    let copy_btn = h
        .find(Role::Button, "复制 Request Event ID")
        .expect("detail sheet copy icon-only button must carry accessible label");
    h.move_to(copy_btn.center());
    h.advance(std::time::Duration::from_millis(700));
    assert!(
        !h.all(Role::Tooltip).is_empty(),
        "hovering detail sheet copy icon-only button must show tooltip"
    );
}
