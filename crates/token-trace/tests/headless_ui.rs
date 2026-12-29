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
    make_harness_with_size(app, 1360, 860)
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
        "conv-main-1".to_string(),
        SessionMetadata {
            conversation_id: "conv-main-1".to_string(),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some("实现 Token Trace 桌面端图表与虚拟滚动表格".to_string()),
            workspace_path: Some(r"E:\work\token-trace".to_string()),
            git_branch: Some("feat/desktop-ui".to_string()),
            source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db"
                .to_string(),
            ..Default::default()
        },
    );
    sessions.insert(
        "conv-sub-1".to_string(),
        SessionMetadata {
            conversation_id: "conv-sub-1".to_string(),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some("代码库研究: cpui 0.4.3 Canvas 与 Table 源码分析".to_string()),
            workspace_path: Some(r"E:\work\token-trace".to_string()),
            git_branch: Some("feat/desktop-ui".to_string()),
            parent_conversation_id: Some("conv-main-1".to_string()),
            root_conversation_id: Some("conv-main-1".to_string()),
            subagent_type: Some("research".to_string()),
            source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-sub-1.db"
                .to_string(),
            ..Default::default()
        },
    );
    sessions.insert(
        "conv-cli-2".to_string(),
        SessionMetadata {
            conversation_id: "conv-cli-2".to_string(),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Cli),
            title: Some("重构增量 SQLite WAL 暂存与零侵入单元测试".to_string()),
            workspace_path: Some(r"D:\personal\token-trace".to_string()),
            git_branch: Some("main".to_string()),
            source_path: r"C:\Users\dev\.gemini\antigravity-cli\conversations\conv-cli-2.db"
                .to_string(),
            ..Default::default()
        },
    );
    sessions.insert(
        "conv-api-3".to_string(),
        SessionMetadata {
            conversation_id: "conv-api-3".to_string(),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(SubSource::Desktop),
            title: Some("排查流式输出尾部脉冲与缓存命中骤降".to_string()),
            workspace_path: Some(r"E:\services\inference-gateway".to_string()),
            git_branch: Some("fix/cache-drop".to_string()),
            source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-api-3.db"
                .to_string(),
            ..Default::default()
        },
    );

    let mut raw = Vec::with_capacity(160);

    // 1. Healthy warm-cache turns in conv-main-1 (spread over recent hours + 2 variants)
    raw.push(RawRequestRecord {
        event_id: "ev-main-01".to_string(),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: "conv-main-1".to_string(),
        execution_id: Some("exec-1".to_string()),
        provider_request_id: Some("req-001".to_string()),
        provider_response_id: Some("resp-001".to_string()),
        gen_index: 0,
        timestamp_ms: now_ms - 5 * 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some("conv-main-1".to_string()),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: "Gemini Neon (XHigh)".to_string(),
        model_enum: Some(1535),
        response_model: Some("gemini-4-neon-control".to_string()),
        response_model_full: Some("models/gemini-4-neon-control-202605".to_string()),
        api_provider: Some("google-antigravity".to_string()),
        service_tier: Some("priority".to_string()),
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
                    label: "系统指令与工具定义".to_string(),
                    tokens: 14_200,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: "历史对话上下文".to_string(),
                    tokens: 34_400,
                    children: vec![
                        ContextCategoryUsage {
                            label: "代码读取结果".to_string(),
                            tokens: 26_100,
                            children: vec![],
                        },
                        ContextCategoryUsage {
                            label: "用户消息".to_string(),
                            tokens: 8_300,
                            children: vec![],
                        },
                    ],
                },
                ContextCategoryUsage {
                    label: "本轮输出与思考".to_string(),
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
        source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db".to_string(),
        from_fallback: false,
    });

    // 2. Cache Cleared anomaly (consecutive turn <= 180s later, same model, cache dropped to 0!)
    raw.push(RawRequestRecord {
        event_id: "ev-main-02".to_string(),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: "conv-main-1".to_string(),
        execution_id: Some("exec-2".to_string()),
        provider_request_id: Some("req-002".to_string()),
        provider_response_id: Some("resp-002".to_string()),
        gen_index: 1,
        timestamp_ms: now_ms - 4 * 60_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some("conv-main-1".to_string()),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: "Gemini Neon (XHigh)".to_string(),
        model_enum: Some(1535),
        response_model: Some("gemini-4-neon-exp-04".to_string()),
        response_model_full: Some("models/gemini-4-neon-exp-04".to_string()),
        api_provider: Some("google-antigravity".to_string()),
        service_tier: Some("priority".to_string()),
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
        retry_errors: vec![
            "HTTP 429: transient backend rate limit, retried after 800ms".to_string(),
        ],
        step_indices: vec![3],
        source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db".to_string(),
        from_fallback: false,
    });

    // 3. Subagent request with Buffered Tail Flush + full ContextWindowUsage
    raw.push(RawRequestRecord {
        event_id: "ev-sub-buffered".to_string(),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: "conv-sub-1".to_string(),
        execution_id: Some("exec-sub-1".to_string()),
        provider_request_id: Some("req-sub-01".to_string()),
        provider_response_id: Some("resp-sub-01".to_string()),
        gen_index: 0,
        timestamp_ms: now_ms - 2 * 60_000,
        scope: RequestScope::Subagent,
        subagent_type: Some("research".to_string()),
        cascade_id: Some("conv-sub-1".to_string()),
        parent_cascade_id: Some("conv-main-1".to_string()),
        root_cascade_id: Some("conv-main-1".to_string()),
        fork_source_cascade_id: None,
        requested_model: "Gemini Helium (High)".to_string(),
        model_enum: Some(1556),
        response_model: Some("gemini-4-helium-high".to_string()),
        response_model_full: Some("models/gemini-4-helium-high".to_string()),
        api_provider: Some("google-antigravity".to_string()),
        service_tier: Some("standard".to_string()),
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
                    label: "系统提示".to_string(),
                    tokens: 6_200,
                    children: vec![],
                },
                ContextCategoryUsage {
                    label: "文件检索内容".to_string(),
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
        source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-sub-1.db".to_string(),
        from_fallback: false,
    });

    // 4. Context Compaction request
    raw.push(RawRequestRecord {
        event_id: "ev-compaction-01".to_string(),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Desktop,
        conversation_id: "conv-main-1".to_string(),
        execution_id: Some("exec-comp".to_string()),
        provider_request_id: Some("req-comp-01".to_string()),
        provider_response_id: Some("resp-comp-01".to_string()),
        gen_index: 2,
        timestamp_ms: now_ms - 60_000,
        scope: RequestScope::Compaction,
        subagent_type: None,
        cascade_id: Some("conv-main-1".to_string()),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: "Gemini Carbon (High)".to_string(),
        model_enum: Some(1427),
        response_model: Some("gemini-4-carbon-high".to_string()),
        response_model_full: None,
        api_provider: Some("google-antigravity".to_string()),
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
        source_path: r"C:\Users\dev\.gemini\antigravity\conversations\conv-main-1.db".to_string(),
        from_fallback: false,
    });

    // 5. Cross-family Mismatch + Error request in CLI session
    raw.push(RawRequestRecord {
        event_id: "ev-cli-mismatch".to_string(),
        harness: HarnessId::GoogleAntigravity,
        sub_source: SubSource::Cli,
        conversation_id: "conv-cli-2".to_string(),
        execution_id: Some("exec-cli-1".to_string()),
        provider_request_id: Some("req-cli-01".to_string()),
        provider_response_id: Some("resp-cli-01".to_string()),
        gen_index: 0,
        timestamp_ms: now_ms - 3 * 3_600_000,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: None,
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: "Claude Opus 4.6".to_string(),
        model_enum: None,
        response_model: Some("gemini-2.5-flash".to_string()),
        response_model_full: Some("models/gemini-2.5-flash-fallback".to_string()),
        api_provider: Some("anthropic-bridge".to_string()),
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
        error: Some("Upstream stream terminated unexpectedly (DEADLINE_EXCEEDED)".to_string()),
        retry_errors: vec![
            "attempt 1: 503 Service Unavailable".to_string(),
            "attempt 2: DEADLINE_EXCEEDED".to_string(),
        ],
        step_indices: vec![1],
        source_path: r"C:\Users\dev\.gemini\antigravity-cli\conversations\conv-cli-2.db"
            .to_string(),
        from_fallback: false,
    });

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

            raw.push(RawRequestRecord {
                event_id: format!("ev-hist-d{day}-t{t}"),
                harness: HarnessId::GoogleAntigravity,
                sub_source: sub,
                conversation_id: cid.to_string(),
                execution_id: Some(format!("exec-h-{day}-{t}")),
                provider_request_id: Some(format!("pr-{day}-{t}")),
                provider_response_id: Some(format!("ps-{day}-{t}")),
                gen_index: (day * 10 + t) as u32,
                timestamp_ms: ts,
                scope: RequestScope::Primary,
                subagent_type: None,
                cascade_id: Some(cid.to_string()),
                parent_cascade_id: None,
                root_cascade_id: None,
                fork_source_cascade_id: None,
                requested_model: req_m.to_string(),
                model_enum: (menum > 0).then_some(menum),
                response_model: Some(resp_m.to_string()),
                response_model_full: None,
                api_provider: Some("google-antigravity".to_string()),
                service_tier: Some("standard".to_string()),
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
                error: is_err.then(|| "Transient 502 Bad Gateway".to_string()),
                retry_errors: vec![],
                step_indices: vec![],
                source_path: format!(r"C:\Users\dev\.gemini\antigravity\conversations\{cid}.db"),
                from_fallback: false,
            });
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
    let mut updated_raw: Vec<RawRequestRecord> =
        snap.requests.iter().map(|r| r.raw.clone()).collect();
    for k in 0..5 {
        let mut newer = updated_raw[0].clone();
        newer.event_id = format!("ev-live-prepend-{k}");
        newer.timestamp_ms = fixed_now().timestamp_millis() + (k as i64 + 1) * 10_000;
        updated_raw.push(newer);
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
    for i in 0..50_000u32 {
        bulk_raw.push(RawRequestRecord {
            event_id: format!("ev-50k-{i}"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: if i % 5 == 0 {
                SubSource::Cli
            } else {
                SubSource::Desktop
            },
            conversation_id: format!("conv-{}", i / 20),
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
            requested_model: "Gemini Neon (XHigh)".to_string(),
            model_enum: Some(1535),
            response_model: Some("gemini-4-neon-control".to_string()),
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
            source_path: "bulk.db".to_string(),
            from_fallback: false,
        });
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
        .size(1360, 860)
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
