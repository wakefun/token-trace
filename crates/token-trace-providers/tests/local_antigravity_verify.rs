use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use token_trace_core::{
    FilterState, ScanStats, SortState, TimeRangePreset, build_snapshot, evaluate_view_slice,
};
use token_trace_providers::{
    GoogleAntigravityProvider, HarnessProvider, StagingBudget, sqlite_sidecar_paths,
};

#[test]
fn local_antigravity_dataset_zero_intrusion_and_metrics_validation() {
    let provider = GoogleAntigravityProvider::new();
    let roots = provider.discover_roots(&[]);
    if roots.is_empty() {
        // Gracefully skip on hosts without a local Antigravity installation
        return;
    }

    // Record cold DBs that currently have NO -wal/-shm/-journal sidecars before scanning
    let mut pre_no_wal: Vec<PathBuf> = Vec::new();
    let mut pre_no_shm: Vec<PathBuf> = Vec::new();
    let mut pre_no_journal: Vec<PathBuf> = Vec::new();

    for root in &roots {
        let conv_dir = root.root_path.join("conversations");
        if let Ok(entries) = std::fs::read_dir(&conv_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("db"))
                {
                    let (wal, journal) = sqlite_sidecar_paths(&p);
                    let shm = PathBuf::from(format!("{}-shm", p.display()));
                    if !wal.exists() {
                        pre_no_wal.push(p.clone());
                    }
                    if !shm.exists() {
                        pre_no_shm.push(p.clone());
                    }
                    if !journal.exists() {
                        pre_no_journal.push(p.clone());
                    }
                }
            }
        }
    }

    let sources = provider.discover_sources(&roots);
    assert!(
        !sources.is_empty(),
        "expected discovered Antigravity sources"
    );

    let budget = StagingBudget::default_scan_budget();
    let outputs: Vec<_> = sources
        .iter()
        .map(|s| provider.parse_source(s, Some(&budget)))
        .collect();
    let refs: Vec<&_> = outputs.iter().collect();
    let finalized = provider.finalize_and_deduplicate(&refs);

    // Strictly verify ZERO sidecars were created for any previously cold DB
    for db in &pre_no_wal {
        let (wal, _) = sqlite_sidecar_paths(db);
        assert!(
            !wal.exists(),
            "zero-intrusion violated: created -wal sidecar at {}",
            wal.display()
        );
    }
    for db in &pre_no_shm {
        let shm = PathBuf::from(format!("{}-shm", db.display()));
        assert!(
            !shm.exists(),
            "zero-intrusion violated: created -shm sidecar at {}",
            shm.display()
        );
    }
    for db in &pre_no_journal {
        let (_, journal) = sqlite_sidecar_paths(db);
        assert!(
            !journal.exists(),
            "zero-intrusion violated: created -journal sidecar at {}",
            journal.display()
        );
    }

    let mut detected = HashSet::new();
    detected.insert(provider.harness_id());
    let snap = build_snapshot(
        finalized.requests,
        finalized.sessions,
        &detected,
        ScanStats::default(),
        finalized.diagnostics,
    );

    let slice = evaluate_view_slice(
        &snap,
        &FilterState {
            time_range: TimeRangePreset::All,
            ..Default::default()
        },
        &SortState::default(),
    );
    let ov = &slice.overview;

    assert!(
        ov.total_requests > 0,
        "expected non-zero local Antigravity requests"
    );
    assert!(ov.active_sessions > 0, "expected non-zero active sessions");
    assert!(ov.total_tokens > 0, "expected non-zero total tokens");
    assert!(
        ov.aggregate_cache_hit_rate.is_some(),
        "expected valid aggregate cache hit rate"
    );
    assert!(
        ov.throughput.avg_tps.is_some(),
        "expected valid aggregate throughput"
    );

    // Verify no staging bytes leaked
    assert_eq!(budget.used_bytes(), 0);

    // Verify non-double-counted invariant across the entire real dataset
    assert_eq!(
        ov.total_tokens,
        ov.total_input_tokens + ov.output_tokens,
        "total_tokens must equal total_input + output_tokens without double-counting thinking"
    );
    assert!(
        ov.output_tokens >= ov.thinking_tokens,
        "output_tokens must include thinking_tokens"
    );

    // Verify no duplicate event_ids exist
    let mut seen_events: HashMap<&str, usize> = HashMap::new();
    for r in &snap.requests {
        *seen_events.entry(r.event_id()).or_default() += 1;
    }
    assert!(
        seen_events.values().all(|&c| c == 1),
        "duplicate event_ids found after deduplication"
    );
}
