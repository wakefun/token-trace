use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Local;
use token_trace_core::{
    FilterState, SortState, TimeRangePreset, UnitMode, evaluate_view_slice, format_cache_hit_rate,
    format_comma_u64, format_compact_count, format_duration_ms, format_tps, format_usd,
};
use token_trace_engine::{ScanConfig, ScanCoordinator, load_default_settings};
use token_trace_providers::{GoogleAntigravityProvider, HarnessProvider, sqlite_sidecar_paths};

/// Snapshot of cold SQLite databases (those lacking `-wal`, `-shm`, or `-journal` sidecars)
/// taken prior to scanning so zero-intrusion invariants can be verified afterward.
#[derive(Debug, Default)]
pub struct RootColdDbSnapshot {
    pub cold_dbs_without_wal: HashSet<PathBuf>,
    pub cold_dbs_without_shm: HashSet<PathBuf>,
    pub cold_dbs_without_journal: HashSet<PathBuf>,
}

/// Captures pre-scan sidecar absence for every SQLite DB under the discovered roots.
pub fn snapshot_cold_sidecars(roots: &[PathBuf]) -> Vec<RootColdDbSnapshot> {
    let mut out = Vec::new();
    for root in roots {
        let mut snap = RootColdDbSnapshot::default();
        let mut dbs_to_check = Vec::new();
        let summaries = root.join("conversation_summaries.db");
        if summaries.is_file() {
            dbs_to_check.push(summaries);
        }
        let conv_dir = root.join("conversations");
        if let Ok(entries) = std::fs::read_dir(&conv_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("db"))
                {
                    dbs_to_check.push(p);
                }
            }
        }
        for db in dbs_to_check {
            let (wal, journal) = sqlite_sidecar_paths(&db);
            let shm = PathBuf::from(format!("{}-shm", db.display()));
            if !wal.exists() {
                snap.cold_dbs_without_wal.insert(db.clone());
            }
            if !shm.exists() {
                snap.cold_dbs_without_shm.insert(db.clone());
            }
            if !journal.exists() {
                snap.cold_dbs_without_journal.insert(db.clone());
            }
        }
        out.push(snap);
    }
    out
}

/// Asserts that zero `-wal`, `-shm`, or `-journal` sidecars were created for previously cold DBs.
pub fn verify_zero_sidecars_created(before: &[RootColdDbSnapshot]) -> Result<usize, String> {
    let mut verified_cold = 0usize;
    let mut violations = Vec::new();
    for snap in before {
        for db in &snap.cold_dbs_without_wal {
            verified_cold += 1;
            let (wal, _) = sqlite_sidecar_paths(db);
            if wal.exists() {
                violations.push(format!(
                    "Created unexpected -wal sidecar: {}",
                    wal.display()
                ));
            }
        }
        for db in &snap.cold_dbs_without_shm {
            let shm = PathBuf::from(format!("{}-shm", db.display()));
            if shm.exists() {
                violations.push(format!(
                    "Created unexpected -shm sidecar: {}",
                    shm.display()
                ));
            }
        }
        for db in &snap.cold_dbs_without_journal {
            let (_, journal) = sqlite_sidecar_paths(db);
            if journal.exists() {
                violations.push(format!(
                    "Created unexpected -journal sidecar: {}",
                    journal.display()
                ));
            }
        }
    }
    if violations.is_empty() {
        Ok(verified_cold)
    } else {
        Err(violations.join("\n"))
    }
}

/// Runs the `--verify-local` CLI inspection report over the host's local Antigravity telemetry.
pub fn run_verify_local(reset_cache: bool, json_mode: bool) -> Result<(), String> {
    let settings = load_default_settings();
    let provider = GoogleAntigravityProvider::new();
    let pre_roots = provider.discover_roots(&settings.custom_scan_paths);
    let root_paths: Vec<PathBuf> = pre_roots.iter().map(|r| r.root_path.clone()).collect();
    let pre_sidecars = snapshot_cold_sidecars(&root_paths);

    let cfg = ScanConfig {
        custom_paths: settings.custom_scan_paths,
        ..Default::default()
    };
    let mut coordinator = ScanCoordinator::new(cfg);
    if reset_cache {
        coordinator
            .reset_cache()
            .map_err(|e| format!("failed to reset cache: {e}"))?;
    }

    let snapshot = coordinator.run_incremental_scan(|_| {});
    let verified_cold_dbs = verify_zero_sidecars_created(&pre_sidecars)?;

    let filter = FilterState {
        time_range: TimeRangePreset::All,
        ..Default::default()
    };
    let slice = evaluate_view_slice(&snapshot, &filter, &SortState::default());
    let ov = &slice.overview;

    let mut unknown_enum_models: BTreeMap<String, usize> = BTreeMap::new();
    for r in &snapshot.requests {
        if r.raw.requested_model.starts_with("Model #") {
            *unknown_enum_models
                .entry(r.raw.requested_model.to_string())
                .or_default() += 1;
        }
    }

    if json_mode {
        let payload = serde_json::json!({
            "checked_at_local": Local::now().to_rfc3339(),
            "roots": pre_roots.iter().map(|r| serde_json::json!({
                "sub_source": r.sub_source.display_name(),
                "path": r.root_path.display().to_string(),
            })).collect::<Vec<_>>(),
            "scan_stats": snapshot.scan_stats,
            "verified_cold_dbs_zero_sidecars": verified_cold_dbs,
            "sessions": snapshot.sessions.len(),
            "active_sessions": ov.active_sessions,
            "total_requests": ov.total_requests,
            "success_count": ov.success_count,
            "error_count": ov.error_count,
            "retry_request_count": ov.retry_request_count,
            "subagent_requests": ov.subagent_requests,
            "compaction_requests": ov.compaction_requests,
            "cache_anomaly_count": ov.cache_anomaly_count,
            "routing_change_count": ov.routing_change_count,
            "total_tokens": ov.total_tokens,
            "total_input_tokens": ov.total_input_tokens,
            "uncached_input_tokens": ov.uncached_input_tokens,
            "cache_read_tokens": ov.cache_read_tokens,
            "cache_write_tokens": ov.cache_write_tokens,
            "output_tokens": ov.output_tokens,
            "thinking_tokens": ov.thinking_tokens,
            "visible_output_tokens": ov.visible_output_tokens,
            "aggregate_cache_hit_rate": ov.aggregate_cache_hit_rate,
            "throughput": ov.throughput,
            "ttft": ov.ttft,
            "estimated_cost_usd": ov.estimated_cost_usd,
            "estimated_cache_savings_usd": ov.estimated_cache_savings_usd,
            "unpriced_request_count": ov.unpriced_request_count,
            "unknown_enum_models": unknown_enum_models,
            "diagnostics_count": snapshot.diagnostics.len(),
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(());
    }

    println!("=== Token Trace Local Verification ===");
    println!(
        "Checked At (Local): {}",
        Local::now().format("%Y-%m-%d %H:%M:%S %:z")
    );
    println!("Discovered Roots ({}):", pre_roots.len());
    for r in &pre_roots {
        println!(
            "  - [{}] {}",
            r.sub_source.display_name(),
            display_clean_path(&r.root_path)
        );
    }
    println!(
        "Scan Performance: {} ms | warm_cache_hit={} | sources={} (cached={}, parsed={}, staged_wal={}, failed={})",
        snapshot.scan_stats.duration_ms,
        snapshot.scan_stats.warm_cache_hit,
        snapshot.scan_stats.total_sources,
        snapshot.scan_stats.cached_sources,
        snapshot.scan_stats.parsed_sources,
        snapshot.scan_stats.staged_wal_sources,
        snapshot.scan_stats.failed_sources
    );
    println!(
        "Zero-Intrusion Check: PASS ({} cold DBs verified without new -wal/-shm/-journal sidecars)",
        verified_cold_dbs
    );
    println!();
    println!(
        "Requests: {} (ok={}, err={}, retried={}, subagent={}, compaction={}, cache_anomaly={}, routing_change={})",
        format_comma_u64(ov.total_requests as u64),
        format_comma_u64(ov.success_count as u64),
        format_comma_u64(ov.error_count as u64),
        format_comma_u64(ov.retry_request_count as u64),
        format_comma_u64(ov.subagent_requests as u64),
        format_comma_u64(ov.compaction_requests as u64),
        format_comma_u64(ov.cache_anomaly_count as u64),
        format_comma_u64(ov.routing_change_count as u64),
    );
    println!(
        "Sessions: {} active ({} indexed metadata)",
        format_comma_u64(ov.active_sessions as u64),
        format_comma_u64(snapshot.sessions.len() as u64),
    );
    println!(
        "Tokens: Total={} ({}) | Input={} (Uncached={}, CacheRead={}, CacheWrite={}) | Output={} (Thinking={}, Visible={})",
        format_comma_u64(ov.total_tokens),
        format_compact_count(ov.total_tokens, UnitMode::Km),
        format_comma_u64(ov.total_input_tokens),
        format_comma_u64(ov.uncached_input_tokens),
        format_comma_u64(ov.cache_read_tokens),
        format_comma_u64(ov.cache_write_tokens),
        format_comma_u64(ov.output_tokens),
        format_comma_u64(ov.thinking_tokens),
        format_comma_u64(ov.visible_output_tokens),
    );
    println!(
        "Cache Hit Rate: {}",
        format_cache_hit_rate(ov.aggregate_cache_hit_rate)
    );
    println!(
        "Throughput: Avg={} | P50={} | Peak={} (samples={}, fenced_outliers={})",
        format_tps(ov.throughput.avg_tps),
        format_tps(ov.throughput.p50_tps),
        format_tps(ov.throughput.peak_tps),
        ov.throughput.sample_count,
        ov.throughput.fenced_outlier_count,
    );
    println!(
        "TTFT: Avg={} | P50={} | P90={} (samples={})",
        format_duration_ms(ov.ttft.avg_ms.map(|v| v.round() as u64)),
        format_duration_ms(ov.ttft.p50_ms.map(|v| v.round() as u64)),
        format_duration_ms(ov.ttft.p90_ms.map(|v| v.round() as u64)),
        ov.ttft.sample_count,
    );
    println!(
        "API-Equivalent Est. Cost: {} | Cache Savings: {} (unpriced_requests={})",
        format_usd(ov.estimated_cost_usd),
        format_usd(ov.estimated_cache_savings_usd),
        ov.unpriced_request_count,
    );

    if !ov.model_breakdown.is_empty() {
        println!("\nTop Models:");
        for row in ov.model_breakdown.iter().take(10) {
            println!(
                "  - {:<30} reqs={:<6} tokens={:<10} cache={:<6} avg_tps={:<12} peak_tps={:<12} variants={}",
                row.model,
                row.requests,
                format_compact_count(row.total_tokens, UnitMode::Km),
                format_cache_hit_rate(row.cache_hit_rate),
                format_tps(row.avg_tps),
                format_tps(row.peak_tps),
                row.variants.len(),
            );
            for v in &row.variants {
                println!(
                    "      ↳ {:<36} reqs={:<6} tokens={:<10} cache={:<6}",
                    v.response_model,
                    v.requests,
                    format_compact_count(v.total_tokens, UnitMode::Km),
                    format_cache_hit_rate(v.cache_hit_rate),
                );
            }
        }
    }

    if !unknown_enum_models.is_empty() {
        println!("\nUnmapped numeric model enums encountered:");
        for (m, count) in &unknown_enum_models {
            println!("  - {m}: {count} requests");
        }
    }

    if !snapshot.diagnostics.is_empty() {
        println!("\nDiagnostics ({}):", snapshot.diagnostics.len());
        for d in snapshot.diagnostics.iter().take(10) {
            println!("  ! {d}");
        }
    }

    Ok(())
}

fn display_clean_path(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
