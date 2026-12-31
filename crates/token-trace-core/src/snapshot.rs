use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::analytics::{
    ThroughputSummary, TtftSummary, annotate_conversation_sequences,
    compute_aggregate_cache_hit_rate, compute_aggregate_throughput, compute_aggregate_ttft,
    compute_cache_hit_rate, compute_request_speed,
};
use crate::catalog::{HARNESS_CATALOG, HarnessId, ImplementationStatus};
use crate::filter::{FilterState, SortState, TimeRangePreset};
use crate::model::{
    RawRequestRecord, RequestRecord, RequestScope, RequestStatus, RoutingStatus, SessionMetadata,
    SubSource,
};
use crate::models_norm::{
    classify_routing_with_enum, parse_model_identity, resolve_canonical_requested_model,
};
use crate::pricing::{ModelPricingRate, estimate_cost_with_rate, lookup_pricing_by_family};
use crate::string_pool::StringPool;

/// Summary of indexing scan performance and coverage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanStats {
    pub duration_ms: u64,
    pub total_sources: usize,
    pub cached_sources: usize,
    pub parsed_sources: usize,
    pub failed_sources: usize,
    pub staged_wal_sources: usize,
    pub warm_cache_hit: bool,
}

/// Per-harness summary displayed in the sidebar navigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessStatsSummary {
    pub harness: HarnessId,
    pub detected: bool,
    pub total_requests: usize,
    pub total_tokens: u64,
    pub session_count: usize,
    pub sub_source_counts: BTreeMap<SubSource, usize>,
}

/// Immutable analytics snapshot published by `token-trace-engine` to the UI.
#[derive(Debug, Clone, Default)]
pub struct AnalyticsSnapshot {
    pub generated_at_ms: i64,
    pub requests: Vec<RequestRecord>,
    pub sessions: HashMap<Arc<str>, SessionMetadata>,
    pub harness_summaries: Vec<HarnessStatsSummary>,
    pub available_models: Vec<String>,
    pub available_projects: Vec<String>,
    pub diagnostics: Vec<String>,
    pub scan_stats: ScanStats,
}

impl AnalyticsSnapshot {
    pub fn has_detected_harness(&self) -> bool {
        self.harness_summaries.iter().any(|h| h.detected)
    }

    pub fn request_by_id(&self, idx: u32) -> Option<&RequestRecord> {
        self.requests.get(idx as usize)
    }
}

/// Builds a normalized, pre-enriched `AnalyticsSnapshot` using the host local timezone.
pub fn build_snapshot(
    raw_requests: Vec<Arc<RawRequestRecord>>,
    sessions: HashMap<Arc<str>, SessionMetadata>,
    detected_harnesses: &HashSet<HarnessId>,
    scan_stats: ScanStats,
    diagnostics: Vec<String>,
) -> AnalyticsSnapshot {
    build_snapshot_with_tz(
        raw_requests,
        sessions,
        detected_harnesses,
        scan_stats,
        diagnostics,
        &Local,
    )
}

/// Deterministic snapshot builder parameterized by a `chrono::TimeZone` for reproducible tests.
pub fn build_snapshot_with_tz<Tz: TimeZone>(
    raw_requests: Vec<Arc<RawRequestRecord>>,
    mut sessions: HashMap<Arc<str>, SessionMetadata>,
    detected_harnesses: &HashSet<HarnessId>,
    scan_stats: ScanStats,
    diagnostics: Vec<String>,
    tz: &Tz,
) -> AnalyticsSnapshot {
    let mut local_pool = StringPool::new();
    // Disambiguate project labels across all sessions so shared basenames display `parent/name`.
    disambiguate_session_project_labels_with_pool(&mut sessions, &mut local_pool);

    struct MemoizedModel {
        canonical_model: Arc<str>,
        family: Arc<str>,
        effort: Option<Arc<str>>,
        pricing_rate: Option<ModelPricingRate>,
    }

    type ModelMemoKey = (Arc<str>, Option<u32>);
    type RoutingMemoKey = (Arc<str>, Option<u32>, Option<Arc<str>>);

    let unlinked_project = local_pool.intern("未关联项目");
    let mut model_memo: HashMap<ModelMemoKey, MemoizedModel> = HashMap::new();
    let mut routing_memo: HashMap<RoutingMemoKey, RoutingStatus> = HashMap::new();
    let mut fallback_title_memo: HashMap<Arc<str>, Arc<str>> = HashMap::new();

    let mut requests: Vec<RequestRecord> = Vec::with_capacity(raw_requests.len());
    for mut raw in raw_requests {
        // Memoize canonical model resolution, `(family, effort)` parsing, and pricing rate lookup.
        let model_key = (Arc::clone(&raw.requested_model), raw.model_enum);
        let memo = model_memo.entry(model_key).or_insert_with(|| {
            let canonical = resolve_canonical_requested_model(&raw.requested_model, raw.model_enum);
            let canonical_model = if raw.requested_model.as_ref() == canonical.as_str() {
                local_pool.intern(&raw.requested_model)
            } else {
                local_pool.intern(&canonical)
            };
            let model_id = parse_model_identity(&canonical_model);
            let family = local_pool.intern(&model_id.family);
            let effort = model_id.effort.as_deref().map(|e| local_pool.intern(e));
            let pricing_rate = lookup_pricing_by_family(&family);
            MemoizedModel {
                canonical_model,
                family,
                effort,
                pricing_rate,
            }
        });

        // Copy-on-write ONLY when an unnormalized model string differs from its canonical form,
        // preserving 100% `Arc::ptr_eq` sharing between DiskIndexCache and AnalyticsSnapshot.
        if raw.requested_model.as_ref() != memo.canonical_model.as_ref() {
            Arc::make_mut(&mut raw).requested_model = Arc::clone(&memo.canonical_model);
        }

        let model_family = Arc::clone(&memo.family);
        let model_effort = memo.effort.clone();
        let cost = memo
            .pricing_rate
            .map(|rate| estimate_cost_with_rate(rate, &raw.tokens));

        let routing_key = (
            Arc::clone(&memo.canonical_model),
            raw.model_enum,
            raw.response_model.clone(),
        );
        let routing_status = *routing_memo.entry(routing_key).or_insert_with(|| {
            classify_routing_with_enum(
                &raw.requested_model,
                raw.model_enum,
                raw.response_model.as_deref(),
            )
        });

        let session = sessions.get(&raw.conversation_id);
        let session_title: Arc<str> = session
            .and_then(|s| s.title.as_ref())
            .and_then(|t| {
                let trimmed = t.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.len() == t.len() {
                    Some(Arc::clone(t))
                } else {
                    Some(local_pool.intern(trimmed))
                }
            })
            .unwrap_or_else(|| {
                if let Some(existing) = fallback_title_memo.get(raw.conversation_id.as_ref()) {
                    Arc::clone(existing)
                } else {
                    let fb = local_pool.intern(&short_conv_fallback(&raw.conversation_id));
                    fallback_title_memo.insert(Arc::clone(&raw.conversation_id), Arc::clone(&fb));
                    fb
                }
            });

        let workspace_path = session.and_then(|s| s.workspace_path.clone());
        let project_label = session
            .and_then(|s| s.project_label.as_ref())
            .filter(|s| !s.is_empty())
            .map(Arc::clone)
            .unwrap_or_else(|| Arc::clone(&unlinked_project));
        let git_branch = session.and_then(|s| s.git_branch.clone());

        let dt = tz
            .timestamp_millis_opt(raw.timestamp_ms)
            .single()
            .unwrap_or_else(|| tz.timestamp_millis_opt(0).single().unwrap());
        let local_date = dt.date_naive();
        let local_hour = dt.hour().min(23) as u8;

        let cache_hit_rate = compute_cache_hit_rate(&raw.tokens);
        let speed = compute_request_speed(&raw.tokens, &raw.timing);

        requests.push(RequestRecord {
            id: 0,
            raw,
            session_title,
            workspace_path,
            project_label,
            git_branch,
            model_family,
            model_effort,
            local_date,
            local_hour,
            cache_hit_rate,
            cache_anomaly: None,
            speed,
            routing_status,
            model_switched: false,
            previous_model: None,
            estimated_cost_usd: cost.map(|c| c.total_cost_usd),
            estimated_cache_savings_usd: cost.map(|c| c.cache_savings_usd),
        });
    }

    // Sort chronologically for deterministic IDs & per-conversation sequential anomaly detection.
    requests.sort_by(|a, b| {
        a.raw
            .timestamp_ms
            .cmp(&b.raw.timestamp_ms)
            .then_with(|| a.raw.conversation_id.cmp(&b.raw.conversation_id))
            .then_with(|| a.raw.gen_index.cmp(&b.raw.gen_index))
            .then_with(|| a.raw.event_id.cmp(&b.raw.event_id))
    });

    annotate_conversation_sequences(&mut requests);

    for (idx, req) in requests.iter_mut().enumerate() {
        req.id = idx as u32;
    }

    // Build per-harness summaries
    let mut per_harness_reqs: HashMap<HarnessId, usize> = HashMap::new();
    let mut per_harness_tokens: HashMap<HarnessId, u64> = HashMap::new();
    let mut per_harness_sessions: HashMap<HarnessId, HashSet<&str>> = HashMap::new();
    let mut per_harness_sub: HashMap<HarnessId, BTreeMap<SubSource, usize>> = HashMap::new();
    let mut model_set: HashSet<&str> = HashSet::new();
    let mut project_set: HashSet<&str> = HashSet::new();

    for req in &requests {
        *per_harness_reqs.entry(req.raw.harness).or_default() += 1;
        *per_harness_tokens.entry(req.raw.harness).or_default() += req.raw.tokens.total_tokens();
        per_harness_sessions
            .entry(req.raw.harness)
            .or_default()
            .insert(req.raw.conversation_id.as_ref());
        *per_harness_sub
            .entry(req.raw.harness)
            .or_default()
            .entry(req.raw.sub_source)
            .or_default() += 1;
        model_set.insert(req.raw.requested_model.as_ref());
        project_set.insert(req.project_label.as_ref());
    }

    let mut harness_summaries = Vec::new();
    for desc in HARNESS_CATALOG {
        if desc.status == ImplementationStatus::Active || detected_harnesses.contains(&desc.id) {
            let total_requests = per_harness_reqs.get(&desc.id).copied().unwrap_or(0);
            let total_tokens = per_harness_tokens.get(&desc.id).copied().unwrap_or(0);
            let session_count = per_harness_sessions.get(&desc.id).map_or(0, HashSet::len);
            let sub_source_counts = per_harness_sub.remove(&desc.id).unwrap_or_default();
            let detected = detected_harnesses.contains(&desc.id) || total_requests > 0;
            harness_summaries.push(HarnessStatsSummary {
                harness: desc.id,
                detected,
                total_requests,
                total_tokens,
                session_count,
                sub_source_counts,
            });
        }
    }

    let mut available_models: Vec<String> = model_set.into_iter().map(ToOwned::to_owned).collect();
    available_models.sort();
    let mut available_projects: Vec<String> =
        project_set.into_iter().map(ToOwned::to_owned).collect();
    available_projects.sort();

    AnalyticsSnapshot {
        generated_at_ms: Local::now().timestamp_millis(),
        requests,
        sessions,
        harness_summaries,
        available_models,
        available_projects,
        diagnostics,
        scan_stats,
    }
}

fn short_conv_fallback(conv_id: &str) -> String {
    let trimmed = conv_id.trim();
    if trimmed.len() > 8 {
        format!("会话 {}", &trimmed[..8])
    } else if !trimmed.is_empty() {
        format!("会话 {trimmed}")
    } else {
        "未命名会话".to_string()
    }
}

/// Computes disambiguated `parent/name` labels for workspace paths so projects with identical basenames stay distinct.
pub fn disambiguate_session_project_labels(sessions: &mut HashMap<Arc<str>, SessionMetadata>) {
    let mut label_pool = StringPool::new();
    disambiguate_session_project_labels_with_pool(sessions, &mut label_pool);
}

fn disambiguate_session_project_labels_with_pool(
    sessions: &mut HashMap<Arc<str>, SessionMetadata>,
    label_pool: &mut StringPool,
) {
    let mut basename_to_paths: HashMap<String, HashSet<String>> = HashMap::new();
    for meta in sessions.values() {
        if let Some(ws) = meta.workspace_path.as_deref()
            && let Some(base) = path_basename(ws)
        {
            basename_to_paths
                .entry(base.to_ascii_lowercase())
                .or_default()
                .insert(ws.to_ascii_lowercase());
        }
    }

    for meta in sessions.values_mut() {
        if let Some(existing) = meta.project_label.as_deref()
            && !existing.is_empty()
        {
            label_pool.intern_opt_arc(&mut meta.project_label);
            continue;
        }
        if let Some(ws) = meta.workspace_path.as_deref() {
            let label = format_disambiguated_project_label(ws, &basename_to_paths);
            if !label.is_empty() {
                meta.project_label = Some(label_pool.intern(&label));
                continue;
            }
        }
        if let Some(repo) = meta.repo_name.as_deref()
            && !repo.trim().is_empty()
        {
            meta.project_label = Some(label_pool.intern(repo.trim()));
        }
    }
}

/// Formats a normalized workspace path into a clean label, always using `parent/name` when a non-root parent exists.
pub fn format_disambiguated_project_label(
    workspace_path: &str,
    _basename_map: &HashMap<String, HashSet<String>>,
) -> String {
    let parts: Vec<&str> = workspace_path
        .trim()
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && !p.ends_with(':'))
        .collect();
    match parts.as_slice() {
        [] => String::new(),
        [only] => (*only).to_string(),
        [.., parent, name] => format!("{parent}/{name}"),
    }
}

fn path_basename(path: &str) -> Option<&str> {
    path.trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|p| !p.is_empty() && !p.ends_with(':'))
}

// =============================================================================
// Filter-Slice Evaluation & Overview Aggregates (Tab 1 & Tab 2)
// =============================================================================

/// 32-bucket area sparklines for the four Overview KPI cards.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KpiSparklines {
    pub requests: Vec<f64>,
    pub tokens: Vec<f64>,
    pub avg_tps: Vec<f64>,
    pub cost_usd: Vec<f64>,
}

/// Four-segment proportional token composition bar (segments sum to `total_tokens` with zero double-counting).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenComposition {
    pub cache_read: u64,
    pub uncached_input: u64,
    pub thinking: u64,
    pub visible_output: u64,
    pub total_tokens: u64,
}

impl TokenComposition {
    pub fn ratios(&self) -> [f64; 4] {
        if self.total_tokens == 0 {
            return [0.0; 4];
        }
        let denom = self.total_tokens as f64;
        [
            self.cache_read as f64 / denom,
            self.uncached_input as f64 / denom,
            self.thinking as f64 / denom,
            self.visible_output as f64 / denom,
        ]
    }
}

/// Single time-series bucket for the interactive Overview trend chart.
#[derive(Debug, Clone, PartialEq)]
pub struct TrendBucket {
    pub start_ms: i64,
    pub end_ms: i64,
    pub label: String,
    pub requests: u64,
    pub tokens: u64,
    pub cost_usd: f64,
}

/// One day cell in the 371-cell local wall-clock daily activity heatmap.
#[derive(Debug, Clone, PartialEq)]
pub struct HeatmapCell {
    pub date: NaiveDate,
    pub start_ms: i64,
    pub end_ms: i64,
    pub requests: u64,
    pub tokens: u64,
    pub cost_usd: f64,
    /// Discrete intensity level `0..=4`.
    pub level: u8,
}

/// Health status for one of the 32 slices in the Model Health Timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthSliceStatus {
    Idle,
    Healthy,
    Degraded,
    Error,
}

/// Detailed telemetry for one of the 32 equal time slices in the Model Health Timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelHealthSlice {
    pub status: HealthSliceStatus,
    pub start_ms: i64,
    pub end_ms: i64,
    pub total_requests: u32,
    pub success_count: u32,
    pub error_count: u32,
    pub retry_count: u32,
}

impl ModelHealthSlice {
    /// Returns the slice success rate in `[0.0, 1.0]`, or `None` when the slice has no requests.
    pub fn success_rate(&self) -> Option<f64> {
        if self.total_requests == 0 {
            None
        } else {
            Some(self.success_count as f64 / self.total_requests as f64)
        }
    }
}

/// Computes the half-open `[start_ms, end_ms)` time window for slice `index` of `count` equal
/// partitions across `[span_start_ms, span_end_ms)`. Matches `bucket_index` exactly.
pub fn slice_time_bounds(
    span_start_ms: i64,
    span_end_ms: i64,
    index: usize,
    count: usize,
) -> (i64, i64) {
    let safe_end = span_end_ms.max(span_start_ms.saturating_add(1));
    if count <= 1 {
        return (span_start_ms, safe_end);
    }
    let span = i128::from(safe_end) - i128::from(span_start_ms);
    let idx = index.min(count - 1) as i128;
    let n = count as i128;
    let s = i128::from(span_start_ms) + (span * idx + n - 1) / n;
    let e = if index + 1 >= count {
        i128::from(safe_end)
    } else {
        i128::from(span_start_ms) + (span * (idx + 1) + n - 1) / n
    };
    let start = s as i64;
    let end = (e as i64).max(start);
    (start, end)
}

/// One model row in the 32-slice Model Health Timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelHealthRow {
    pub model: String,
    pub slices: [HealthSliceStatus; 32],
    pub slice_details: [ModelHealthSlice; 32],
    pub total_requests: usize,
    pub success_count: usize,
    pub error_count: usize,
    pub success_rate: f64,
}

/// Share row for the Model Share distribution card.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelShareRow {
    pub model: String,
    pub requests: usize,
    pub total_tokens: u64,
    pub token_share: f64,
    pub cost_usd: Option<f64>,
}

/// Project/Workspace distribution card row with 28-bucket activity micro-heatmap.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectUsageRow {
    pub project_label: String,
    pub workspace_path: Option<String>,
    pub requests: usize,
    pub total_tokens: u64,
    pub token_share: f64,
    pub cost_usd: Option<f64>,
    pub micro_heatmap: [u64; 28],
}

/// Child `↳ responseModel` routing variant metrics under a requested model row.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelVariantRow {
    pub response_model: String,
    pub requests: usize,
    pub total_tokens: u64,
    pub cache_hit_rate: Option<f64>,
    pub estimated_cost_usd: Option<f64>,
    pub avg_ttft_ms: Option<f64>,
    pub avg_tps: Option<f64>,
    pub peak_tps: Option<f64>,
}

/// Top-level model statistics breakdown row with expandable `variants`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelBreakdownRow {
    pub model: String,
    pub requests: usize,
    pub total_tokens: u64,
    pub cache_hit_rate: Option<f64>,
    pub estimated_cost_usd: Option<f64>,
    pub avg_ttft_ms: Option<f64>,
    pub avg_tps: Option<f64>,
    pub peak_tps: Option<f64>,
    pub variants: Vec<ModelVariantRow>,
}

/// Complete Overview (`数据概览`) dashboard aggregates for the active `FilterState`.
#[derive(Debug, Clone, Default)]
pub struct OverviewAggregates {
    pub span_start_ms: i64,
    pub span_end_ms: i64,
    pub total_requests: usize,
    pub success_count: usize,
    pub error_count: usize,
    pub retry_request_count: usize,
    pub error_or_retry_count: usize,
    pub total_retries: u64,
    pub total_tokens: u64,
    pub total_input_tokens: u64,
    pub uncached_input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub visible_output_tokens: u64,
    pub aggregate_cache_hit_rate: Option<f64>,
    pub cache_anomaly_count: usize,
    pub routing_change_count: usize,
    pub buffered_tail_count: usize,
    pub throughput: ThroughputSummary,
    pub ttft: TtftSummary,
    pub estimated_cost_usd: Option<f64>,
    pub estimated_cache_savings_usd: Option<f64>,
    pub unpriced_request_count: usize,
    pub active_sessions: usize,
    pub subagent_requests: usize,
    pub compaction_requests: usize,
    pub kpi_sparklines: KpiSparklines,
    pub token_composition: TokenComposition,
    pub trend_buckets: Vec<TrendBucket>,
    pub heatmap_371: Vec<HeatmapCell>,
    pub model_health: Vec<ModelHealthRow>,
    pub model_shares: Vec<ModelShareRow>,
    pub project_usages: Vec<ProjectUsageRow>,
    pub model_breakdown: Vec<ModelBreakdownRow>,
}

/// Cached filtered & sorted slice consumed by both UI tabs on every frame at zero per-frame allocation cost.
#[derive(Debug, Clone, Default)]
pub struct ViewSlice {
    pub filtered_indices: Vec<u32>,
    pub overview: Arc<OverviewAggregates>,
    /// True if matching records exist outside the active `time_range` (enables Empty State 3 CTA).
    pub has_records_outside_time_range: bool,
}

impl ViewSlice {
    /// Resolves the row index matching an anchored `event_id` after live updates or re-sorting.
    pub fn find_row_by_event_id(
        &self,
        snapshot: &AnalyticsSnapshot,
        event_id: &str,
    ) -> Option<usize> {
        self.filtered_indices.iter().position(|&idx| {
            snapshot
                .requests
                .get(idx as usize)
                .is_some_and(|r| r.raw.event_id.as_ref() == event_id)
        })
    }
}

/// Evaluates `FilterState` and `SortState` against an `AnalyticsSnapshot` using `Local::now()`.
pub fn evaluate_view_slice(
    snapshot: &AnalyticsSnapshot,
    filter: &FilterState,
    sort: &SortState,
) -> ViewSlice {
    evaluate_view_slice_with_tz(snapshot, filter, sort, &Local::now())
}

/// Deterministic `evaluate_view_slice` parameterized by current wall-clock `now`.
pub fn evaluate_view_slice_with_tz<Tz: TimeZone>(
    snapshot: &AnalyticsSnapshot,
    filter: &FilterState,
    sort: &SortState,
    now: &DateTime<Tz>,
) -> ViewSlice {
    let prepared = filter.prepare();
    let mut filtered_indices: Vec<u32> = Vec::new();
    let mut heatmap_records: Vec<&RequestRecord> = Vec::new();
    let mut has_records_outside_time_range = false;

    // Single pass: evaluate non-time filters once for both heatmap (371-day window) and active slice.
    for req in &snapshot.requests {
        if prepared.matches_without_time(req) {
            heatmap_records.push(req);
            if prepared.matches_time(req, now) {
                filtered_indices.push(req.id);
            } else {
                has_records_outside_time_range = true;
            }
        }
    }

    // Sort table rows according to active SortState
    filtered_indices.sort_by(|&a, &b| {
        sort.compare(
            &snapshot.requests[a as usize],
            &snapshot.requests[b as usize],
        )
    });

    let matched_refs: Vec<&RequestRecord> = filtered_indices
        .iter()
        .map(|&idx| &snapshot.requests[idx as usize])
        .collect();

    let overview = Arc::new(compute_overview_aggregates(
        &matched_refs,
        &heatmap_records,
        filter,
        now,
    ));

    ViewSlice {
        filtered_indices,
        overview,
        has_records_outside_time_range,
    }
}

fn compute_overview_aggregates<Tz: TimeZone>(
    records: &[&RequestRecord],
    heatmap_records: &[&RequestRecord],
    filter: &FilterState,
    now: &DateTime<Tz>,
) -> OverviewAggregates {
    let mut ov = OverviewAggregates::default();
    let mut session_ids: HashSet<&str> = HashSet::new();
    let mut known_cost_sum = 0.0_f64;
    let mut known_savings_sum = 0.0_f64;
    let mut priced_count = 0usize;

    let mut min_ts = i64::MAX;
    let mut max_ts = i64::MIN;

    for &r in records {
        ov.total_requests += 1;
        match r.raw.status {
            RequestStatus::Success => ov.success_count += 1,
            RequestStatus::Error => ov.error_count += 1,
            RequestStatus::Canceled => {}
        }
        if r.raw.retries > 0 {
            ov.retry_request_count += 1;
            ov.total_retries += r.raw.retries as u64;
        }
        if r.has_error_or_retry() {
            ov.error_or_retry_count += 1;
        }
        let t = &r.raw.tokens;
        ov.uncached_input_tokens += t.uncached_input;
        ov.cache_read_tokens += t.cache_read;
        ov.cache_write_tokens += t.cache_write;
        ov.total_input_tokens += t.total_input();
        ov.output_tokens += t.output_tokens;
        ov.thinking_tokens += t.thinking_tokens;
        ov.visible_output_tokens += t.bar_visible_output();
        ov.total_tokens += t.total_tokens();

        if r.cache_anomaly.is_some() {
            ov.cache_anomaly_count += 1;
        }
        if r.has_routing_change() {
            ov.routing_change_count += 1;
        }
        if r.speed.buffered_tail {
            ov.buffered_tail_count += 1;
        }
        if r.raw.scope == RequestScope::Subagent {
            ov.subagent_requests += 1;
        } else if r.raw.scope == RequestScope::Compaction {
            ov.compaction_requests += 1;
        }

        match (r.estimated_cost_usd, r.estimated_cache_savings_usd) {
            (Some(c), Some(s)) => {
                known_cost_sum += c;
                known_savings_sum += s;
                priced_count += 1;
            }
            (Some(c), None) => {
                known_cost_sum += c;
                priced_count += 1;
            }
            _ => {
                ov.unpriced_request_count += 1;
            }
        }

        session_ids.insert(&r.raw.conversation_id);
        min_ts = min_ts.min(r.raw.timestamp_ms);
        max_ts = max_ts.max(r.raw.timestamp_ms);
    }

    ov.active_sessions = session_ids.len();
    ov.aggregate_cache_hit_rate =
        compute_aggregate_cache_hit_rate(records.iter().map(|r| &r.raw.tokens));
    ov.throughput = compute_aggregate_throughput(records.iter().copied());
    ov.ttft = compute_aggregate_ttft(records.iter().copied());

    if priced_count > 0 {
        ov.estimated_cost_usd = Some(known_cost_sum);
        ov.estimated_cache_savings_usd = Some(known_savings_sum);
    }

    ov.token_composition = TokenComposition {
        cache_read: ov.cache_read_tokens,
        uncached_input: ov.uncached_input_tokens + ov.cache_write_tokens,
        thinking: ov.thinking_tokens,
        visible_output: ov.visible_output_tokens,
        total_tokens: ov.total_tokens,
    };

    // Determine effective time bounds for 32-bucket sparklines, health timeline, and 28-bucket project strips
    let (span_start, span_end) = effective_time_bounds(filter, now, min_ts, max_ts);
    ov.span_start_ms = span_start;
    ov.span_end_ms = span_end;

    ov.kpi_sparklines = build_kpi_sparklines(records, span_start, span_end);
    ov.trend_buckets = build_trend_buckets(records, filter, now, span_start, span_end);
    ov.heatmap_371 = build_heatmap_371(heatmap_records, now);
    ov.model_health = build_model_health(records, span_start, span_end);
    ov.model_shares = build_model_shares(records, ov.total_tokens);
    ov.project_usages = build_project_usages(records, ov.total_tokens, span_start, span_end);
    ov.model_breakdown = build_model_breakdown(records);

    ov
}

fn local_day_start_ms<Tz: TimeZone>(tz: &Tz, date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).unwrap();
    tz.from_local_datetime(&naive)
        .earliest()
        .or_else(|| tz.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| naive.and_utc().timestamp_millis())
}

fn effective_time_bounds<Tz: TimeZone>(
    filter: &FilterState,
    now: &DateTime<Tz>,
    min_ts: i64,
    max_ts: i64,
) -> (i64, i64) {
    if let Some(slice) = &filter.time_slice {
        return (slice.start_ms, slice.end_ms.max(slice.start_ms + 1));
    }
    let tz = now.timezone();
    let today = now.date_naive();
    let now_ms = now.timestamp_millis();
    match filter.time_range {
        TimeRangePreset::Today => {
            let start = local_day_start_ms(&tz, today);
            let end = local_day_start_ms(&tz, today + Duration::days(1));
            (start, end)
        }
        TimeRangePreset::Yesterday => {
            let yday = today - Duration::days(1);
            (
                local_day_start_ms(&tz, yday),
                local_day_start_ms(&tz, today),
            )
        }
        TimeRangePreset::Last24h => (now_ms - 86_400_000, now_ms.saturating_add(1)),
        TimeRangePreset::Last7d => (
            local_day_start_ms(&tz, today - Duration::days(6)),
            local_day_start_ms(&tz, today + Duration::days(1)),
        ),
        TimeRangePreset::Last30d => (
            local_day_start_ms(&tz, today - Duration::days(29)),
            local_day_start_ms(&tz, today + Duration::days(1)),
        ),
        TimeRangePreset::All => {
            if min_ts <= max_ts {
                (min_ts, max_ts.saturating_add(1))
            } else {
                (
                    local_day_start_ms(&tz, today - Duration::days(6)),
                    local_day_start_ms(&tz, today + Duration::days(1)),
                )
            }
        }
    }
}

fn bucket_index(ts_ms: i64, start_ms: i64, end_ms: i64, count: usize) -> usize {
    if count <= 1 || end_ms <= start_ms {
        return 0;
    }
    let span = i128::from(end_ms) - i128::from(start_ms);
    let rel = (i128::from(ts_ms) - i128::from(start_ms)).clamp(0, span - 1);
    let idx = ((rel * count as i128) / span) as usize;
    idx.min(count - 1)
}

fn build_kpi_sparklines(records: &[&RequestRecord], start_ms: i64, end_ms: i64) -> KpiSparklines {
    const N: usize = 32;
    let mut reqs = vec![0.0; N];
    let mut tokens = vec![0.0; N];
    let mut cost = vec![0.0; N];
    let mut tps_out = [0u128; N];
    let mut tps_ms = [0u128; N];

    for &r in records {
        let i = bucket_index(r.raw.timestamp_ms, start_ms, end_ms, N);
        reqs[i] += 1.0;
        tokens[i] += r.raw.tokens.total_tokens() as f64;
        if let Some(c) = r.estimated_cost_usd {
            cost[i] += c;
        }
        if r.raw.scope != RequestScope::Compaction && r.speed.denom_ms > 0 {
            tps_out[i] += r.raw.tokens.output_tokens as u128;
            tps_ms[i] += r.speed.denom_ms as u128;
        }
    }

    let avg_tps = (0..N)
        .map(|i| {
            if tps_ms[i] > 0 {
                (tps_out[i] as f64) * 1000.0 / (tps_ms[i] as f64)
            } else {
                0.0
            }
        })
        .collect();

    KpiSparklines {
        requests: reqs,
        tokens,
        avg_tps,
        cost_usd: cost,
    }
}

fn build_trend_buckets<Tz: TimeZone>(
    records: &[&RequestRecord],
    filter: &FilterState,
    now: &DateTime<Tz>,
    span_start: i64,
    span_end: i64,
) -> Vec<TrendBucket> {
    let tz = now.timezone();
    let today = now.date_naive();

    let hourly = matches!(
        filter.time_range,
        TimeRangePreset::Today | TimeRangePreset::Yesterday | TimeRangePreset::Last24h
    ) && filter.time_slice.is_none();

    if hourly {
        let mut buckets: Vec<TrendBucket> = Vec::with_capacity(24);
        let base_start = match filter.time_range {
            TimeRangePreset::Today => local_day_start_ms(&tz, today),
            TimeRangePreset::Yesterday => local_day_start_ms(&tz, today - Duration::days(1)),
            _ => {
                // Align to hour boundary 23 hours ago
                let start_dt = now.clone() - Duration::hours(23);
                start_dt
                    .with_minute(0)
                    .and_then(|d| d.with_second(0))
                    .and_then(|d| d.with_nanosecond(0))
                    .unwrap_or(start_dt)
                    .timestamp_millis()
            }
        };
        for h in 0..24i64 {
            let s = base_start + h * 3_600_000;
            let e = s + 3_600_000;
            let label = tz
                .timestamp_millis_opt(s)
                .single()
                .map(|dt| dt.naive_local().format("%H:00").to_string())
                .unwrap_or_else(|| format!("{h:02}:00"));
            buckets.push(TrendBucket {
                start_ms: s,
                end_ms: e,
                label,
                requests: 0,
                tokens: 0,
                cost_usd: 0.0,
            });
        }
        for &r in records {
            let offset = r.raw.timestamp_ms - base_start;
            if offset >= 0 {
                let idx = (offset / 3_600_000) as usize;
                if let Some(b) = buckets.get_mut(idx) {
                    b.requests += 1;
                    b.tokens += r.raw.tokens.total_tokens();
                    b.cost_usd += r.estimated_cost_usd.unwrap_or(0.0);
                }
            }
        }
        return buckets;
    }

    // Daily local wall-clock buckets
    let start_date = tz
        .timestamp_millis_opt(span_start)
        .single()
        .map(|d| d.date_naive())
        .unwrap_or(today - Duration::days(6));
    let end_date = tz
        .timestamp_millis_opt((span_end - 1).max(span_start))
        .single()
        .map(|d| d.date_naive())
        .unwrap_or(today)
        .max(start_date);

    let total_days = ((end_date - start_date).num_days() + 1).clamp(1, 366) as usize;
    // Cap very wide All-time spans to at most 60 aggregated buckets for crisp chart bars
    if total_days > 60 {
        let bucket_count = 45usize;
        let step_ms = ((span_end - span_start) as f64 / bucket_count as f64).max(1.0);
        let mut buckets: Vec<TrendBucket> = (0..bucket_count)
            .map(|i| {
                let s = span_start + (i as f64 * step_ms) as i64;
                let e = if i + 1 == bucket_count {
                    span_end
                } else {
                    span_start + ((i + 1) as f64 * step_ms) as i64
                };
                let label = tz
                    .timestamp_millis_opt(s)
                    .single()
                    .map(|dt| dt.naive_local().format("%m-%d").to_string())
                    .unwrap_or_default();
                TrendBucket {
                    start_ms: s,
                    end_ms: e,
                    label,
                    requests: 0,
                    tokens: 0,
                    cost_usd: 0.0,
                }
            })
            .collect();
        for &r in records {
            let idx = bucket_index(r.raw.timestamp_ms, span_start, span_end, bucket_count);
            buckets[idx].requests += 1;
            buckets[idx].tokens += r.raw.tokens.total_tokens();
            buckets[idx].cost_usd += r.estimated_cost_usd.unwrap_or(0.0);
        }
        return buckets;
    }

    let mut buckets: Vec<TrendBucket> = Vec::with_capacity(total_days);
    let mut date_to_idx: HashMap<NaiveDate, usize> = HashMap::with_capacity(total_days);
    for d in 0..total_days {
        let date = start_date + Duration::days(d as i64);
        let s = local_day_start_ms(&tz, date);
        let e = local_day_start_ms(&tz, date + Duration::days(1));
        date_to_idx.insert(date, d);
        buckets.push(TrendBucket {
            start_ms: s,
            end_ms: e,
            label: date.format("%m-%d").to_string(),
            requests: 0,
            tokens: 0,
            cost_usd: 0.0,
        });
    }

    for &r in records {
        if let Some(&idx) = date_to_idx.get(&r.local_date) {
            buckets[idx].requests += 1;
            buckets[idx].tokens += r.raw.tokens.total_tokens();
            buckets[idx].cost_usd += r.estimated_cost_usd.unwrap_or(0.0);
        }
    }

    buckets
}

fn build_heatmap_371<Tz: TimeZone>(
    records: &[&RequestRecord],
    now: &DateTime<Tz>,
) -> Vec<HeatmapCell> {
    const DAYS: usize = 371; // 53 weeks x 7 days
    let tz = now.timezone();
    let today = now.date_naive();
    let start_date = today - Duration::days((DAYS - 1) as i64);

    let mut cells: Vec<HeatmapCell> = Vec::with_capacity(DAYS);
    let mut date_map: HashMap<NaiveDate, usize> = HashMap::with_capacity(DAYS);

    for i in 0..DAYS {
        let date = start_date + Duration::days(i as i64);
        let s = local_day_start_ms(&tz, date);
        let e = local_day_start_ms(&tz, date + Duration::days(1));
        date_map.insert(date, i);
        cells.push(HeatmapCell {
            date,
            start_ms: s,
            end_ms: e,
            requests: 0,
            tokens: 0,
            cost_usd: 0.0,
            level: 0,
        });
    }

    for &r in records {
        if let Some(&idx) = date_map.get(&r.local_date) {
            cells[idx].requests += 1;
            cells[idx].tokens += r.raw.tokens.total_tokens();
            cells[idx].cost_usd += r.estimated_cost_usd.unwrap_or(0.0);
        }
    }

    let max_tokens = cells.iter().map(|c| c.tokens).max().unwrap_or(0);
    if max_tokens > 0 {
        for cell in &mut cells {
            if cell.tokens == 0 {
                cell.level = 0;
            } else {
                let ratio = cell.tokens as f64 / max_tokens as f64;
                cell.level = if ratio < 0.15 {
                    1
                } else if ratio < 0.40 {
                    2
                } else if ratio < 0.70 {
                    3
                } else {
                    4
                };
            }
        }
    }

    cells
}

fn build_model_health(
    records: &[&RequestRecord],
    start_ms: i64,
    end_ms: i64,
) -> Vec<ModelHealthRow> {
    let mut by_model: HashMap<&str, Vec<&RequestRecord>> = HashMap::new();
    for &r in records {
        by_model
            .entry(r.raw.requested_model.as_ref())
            .or_default()
            .push(r);
    }

    let mut ranked: Vec<(&str, Vec<&RequestRecord>)> = by_model.into_iter().collect();
    ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(b.0)));
    ranked.truncate(6);

    ranked
        .into_iter()
        .map(|(model, reqs)| {
            let mut slice_total = [0u32; 32];
            let mut slice_ok = [0u32; 32];
            let mut slice_err = [0u32; 32];
            let mut slice_retry = [0u32; 32];
            let mut slice_degraded = [0u32; 32];
            let mut success_count = 0usize;
            let mut error_count = 0usize;

            for r in &reqs {
                let idx = bucket_index(r.raw.timestamp_ms, start_ms, end_ms, 32);
                slice_total[idx] = slice_total[idx].saturating_add(1);
                if r.raw.retries > 0 {
                    slice_retry[idx] = slice_retry[idx].saturating_add(1);
                }
                match r.raw.status {
                    RequestStatus::Success => {
                        success_count += 1;
                        slice_ok[idx] = slice_ok[idx].saturating_add(1);
                        if r.raw.retries > 0 {
                            slice_degraded[idx] = slice_degraded[idx].saturating_add(1);
                        }
                    }
                    RequestStatus::Error => {
                        error_count += 1;
                        slice_err[idx] = slice_err[idx].saturating_add(1);
                    }
                    RequestStatus::Canceled => {
                        slice_degraded[idx] = slice_degraded[idx].saturating_add(1);
                    }
                }
            }

            let mut slices = [HealthSliceStatus::Idle; 32];
            let mut slice_details = [ModelHealthSlice {
                status: HealthSliceStatus::Idle,
                start_ms,
                end_ms,
                total_requests: 0,
                success_count: 0,
                error_count: 0,
                retry_count: 0,
            }; 32];

            for i in 0..32 {
                let status = if slice_err[i] > 0 {
                    HealthSliceStatus::Error
                } else if slice_degraded[i] > 0 {
                    HealthSliceStatus::Degraded
                } else if slice_ok[i] > 0 {
                    HealthSliceStatus::Healthy
                } else {
                    HealthSliceStatus::Idle
                };
                slices[i] = status;
                let (s_ms, e_ms) = slice_time_bounds(start_ms, end_ms, i, 32);
                slice_details[i] = ModelHealthSlice {
                    status,
                    start_ms: s_ms,
                    end_ms: e_ms,
                    total_requests: slice_total[i],
                    success_count: slice_ok[i],
                    error_count: slice_err[i],
                    retry_count: slice_retry[i],
                };
            }

            let total_requests = reqs.len();
            let success_rate = if total_requests > 0 {
                success_count as f64 / total_requests as f64
            } else {
                0.0
            };

            ModelHealthRow {
                model: model.to_string(),
                slices,
                slice_details,
                total_requests,
                success_count,
                error_count,
                success_rate,
            }
        })
        .collect()
}

fn build_model_shares(records: &[&RequestRecord], grand_tokens: u64) -> Vec<ModelShareRow> {
    let mut map: HashMap<&str, (usize, u64, f64, bool)> = HashMap::new();
    for &r in records {
        let entry = map
            .entry(r.raw.requested_model.as_ref())
            .or_insert((0, 0, 0.0, false));
        entry.0 += 1;
        entry.1 += r.raw.tokens.total_tokens();
        if let Some(c) = r.estimated_cost_usd {
            entry.2 += c;
            entry.3 = true;
        }
    }

    let mut rows: Vec<ModelShareRow> = map
        .into_iter()
        .map(
            |(model, (requests, total_tokens, cost, has_cost))| ModelShareRow {
                model: model.to_string(),
                requests,
                total_tokens,
                token_share: if grand_tokens > 0 {
                    total_tokens as f64 / grand_tokens as f64
                } else {
                    0.0
                },
                cost_usd: has_cost.then_some(cost),
            },
        )
        .collect();

    rows.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.model.cmp(&b.model))
    });
    rows
}

fn build_project_usages(
    records: &[&RequestRecord],
    grand_tokens: u64,
    start_ms: i64,
    end_ms: i64,
) -> Vec<ProjectUsageRow> {
    struct Acc<'a> {
        ws: Option<&'a str>,
        requests: usize,
        tokens: u64,
        cost: f64,
        has_cost: bool,
        micro: [u64; 28],
    }

    let mut map: HashMap<&str, Acc<'_>> = HashMap::new();
    for &r in records {
        let acc = map.entry(r.project_label.as_ref()).or_insert(Acc {
            ws: r.workspace_path.as_deref(),
            requests: 0,
            tokens: 0,
            cost: 0.0,
            has_cost: false,
            micro: [0; 28],
        });
        if acc.ws.is_none() {
            acc.ws = r.workspace_path.as_deref();
        }
        acc.requests += 1;
        let tok = r.raw.tokens.total_tokens();
        acc.tokens += tok;
        if let Some(c) = r.estimated_cost_usd {
            acc.cost += c;
            acc.has_cost = true;
        }
        let b = bucket_index(r.raw.timestamp_ms, start_ms, end_ms, 28);
        acc.micro[b] += tok;
    }

    let mut rows: Vec<ProjectUsageRow> = map
        .into_iter()
        .map(|(project_label, acc)| ProjectUsageRow {
            project_label: project_label.to_string(),
            workspace_path: acc.ws.map(ToOwned::to_owned),
            requests: acc.requests,
            total_tokens: acc.tokens,
            token_share: if grand_tokens > 0 {
                acc.tokens as f64 / grand_tokens as f64
            } else {
                0.0
            },
            cost_usd: acc.has_cost.then_some(acc.cost),
            micro_heatmap: acc.micro,
        })
        .collect();

    rows.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.project_label.cmp(&b.project_label))
    });
    rows
}

fn build_model_breakdown(records: &[&RequestRecord]) -> Vec<ModelBreakdownRow> {
    let mut by_model: HashMap<&str, Vec<&RequestRecord>> = HashMap::new();
    for &r in records {
        by_model
            .entry(r.raw.requested_model.as_ref())
            .or_default()
            .push(r);
    }

    let mut rows: Vec<ModelBreakdownRow> = by_model
        .into_iter()
        .map(|(model, reqs)| {
            let total_tokens: u64 = reqs.iter().map(|r| r.raw.tokens.total_tokens()).sum();
            let cache_hit_rate =
                compute_aggregate_cache_hit_rate(reqs.iter().map(|r| &r.raw.tokens));
            let mut cost_sum = 0.0_f64;
            let mut has_cost = false;
            for r in &reqs {
                if let Some(c) = r.estimated_cost_usd {
                    cost_sum += c;
                    has_cost = true;
                }
            }
            let throughput = compute_aggregate_throughput(reqs.iter().copied());
            let ttft = compute_aggregate_ttft(reqs.iter().copied());

            // Group responseModel variants for expandable sub-rows
            let mut by_variant: HashMap<&str, Vec<&RequestRecord>> = HashMap::new();
            for &r in &reqs {
                if let Some(resp) = r.raw.response_model.as_deref()
                    && !resp.trim().is_empty()
                {
                    by_variant.entry(resp.trim()).or_default().push(r);
                }
            }

            let mut variants: Vec<ModelVariantRow> = by_variant
                .into_iter()
                .map(|(resp_model, v_reqs)| {
                    let v_tokens: u64 = v_reqs.iter().map(|r| r.raw.tokens.total_tokens()).sum();
                    let v_cache =
                        compute_aggregate_cache_hit_rate(v_reqs.iter().map(|r| &r.raw.tokens));
                    let mut v_cost = 0.0_f64;
                    let mut v_has_cost = false;
                    for r in &v_reqs {
                        if let Some(c) = r.estimated_cost_usd {
                            v_cost += c;
                            v_has_cost = true;
                        }
                    }
                    let v_tp = compute_aggregate_throughput(v_reqs.iter().copied());
                    let v_ttft = compute_aggregate_ttft(v_reqs.iter().copied());
                    ModelVariantRow {
                        response_model: resp_model.to_string(),
                        requests: v_reqs.len(),
                        total_tokens: v_tokens,
                        cache_hit_rate: v_cache,
                        estimated_cost_usd: v_has_cost.then_some(v_cost),
                        avg_ttft_ms: v_ttft.avg_ms,
                        avg_tps: v_tp.avg_tps,
                        peak_tps: v_tp.peak_tps,
                    }
                })
                .collect();

            variants.sort_by(|a, b| {
                b.total_tokens
                    .cmp(&a.total_tokens)
                    .then_with(|| b.requests.cmp(&a.requests))
                    .then_with(|| a.response_model.cmp(&b.response_model))
            });

            ModelBreakdownRow {
                model: model.to_string(),
                requests: reqs.len(),
                total_tokens,
                cache_hit_rate,
                estimated_cost_usd: has_cost.then_some(cost_sum),
                avg_ttft_ms: ttft.avg_ms,
                avg_tps: throughput.avg_tps,
                peak_tps: throughput.peak_tps,
                variants,
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.model.cmp(&b.model))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{ScopeFilter, SortColumn, SortDirection};
    use crate::model::{NormalizedTokenUsage, TimingMetrics};
    use chrono::FixedOffset;

    #[allow(clippy::too_many_arguments)]
    fn sample_raw(
        event_id: &str,
        conv_id: &str,
        ts_ms: i64,
        model: &str,
        resp_model: Option<&str>,
        uncached: u64,
        cache_read: u64,
        output: u64,
        thinking: u64,
    ) -> RawRequestRecord {
        let ev: Arc<str> = Arc::from(event_id);
        let conv: Arc<str> = Arc::from(conv_id);
        RawRequestRecord {
            event_id: Arc::clone(&ev),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::clone(&conv),
            execution_id: Some(Arc::from("exec-1")),
            provider_request_id: Some(ev),
            provider_response_id: Some(Box::from(event_id)),
            gen_index: 0,
            timestamp_ms: ts_ms,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(conv),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from(model),
            model_enum: None,
            response_model: resp_model.map(Arc::from),
            response_model_full: None,
            api_provider: Some(Arc::from("google")),
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(
                uncached,
                cache_read,
                0,
                output,
                thinking,
                output.saturating_sub(thinking),
                true,
            ),
            timing: TimingMetrics {
                ttft_ms: Some(800),
                streaming_ms: Some(4000),
                total_duration_ms: Some(4800),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: Vec::new(),
            step_indices: vec![1, 2],
            source_path: Arc::from("C:/data/conv.db"),
            from_fallback: false,
        }
    }

    #[test]
    fn snapshot_and_overview_aggregates_compute_variants_heatmap_and_disambiguation() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 5, 10, 15, 0, 0).unwrap();
        let t1 = tz
            .with_ymd_and_hms(2026, 5, 10, 10, 0, 0)
            .unwrap()
            .timestamp_millis();
        let t2 = tz
            .with_ymd_and_hms(2026, 5, 10, 10, 1, 0)
            .unwrap()
            .timestamp_millis();

        let mut sessions = HashMap::new();
        sessions.insert(
            Arc::from("conv-a"),
            SessionMetadata {
                conversation_id: Arc::from("conv-a"),
                title: Some(Arc::from("Backend API")),
                workspace_path: Some(Arc::from(r"E:\work\api")),
                ..Default::default()
            },
        );
        sessions.insert(
            Arc::from("conv-b"),
            SessionMetadata {
                conversation_id: Arc::from("conv-b"),
                title: Some(Arc::from("Personal API")),
                workspace_path: Some(Arc::from(r"D:\personal\api")),
                ..Default::default()
            },
        );

        let raws = vec![
            Arc::new(sample_raw(
                "r1",
                "conv-a",
                t1,
                "Gemini Neon (XHigh)",
                Some("gemini-4-neon-control"),
                1000,
                9000,
                800,
                500,
            )),
            Arc::new(sample_raw(
                "r2",
                "conv-b",
                t2,
                "Gemini Neon (XHigh)",
                Some("gemini-4-neon-exp"),
                2000,
                8000,
                600,
                300,
            )),
        ];

        let mut detected = HashSet::new();
        detected.insert(HarnessId::GoogleAntigravity);

        let snap =
            build_snapshot_with_tz(raws, sessions, &detected, ScanStats::default(), vec![], &tz);
        assert_eq!(snap.requests.len(), 2);
        assert_eq!(snap.requests[0].project_label.as_ref(), "work/api");
        assert_eq!(snap.requests[1].project_label.as_ref(), "personal/api");

        let filter = FilterState {
            time_range: TimeRangePreset::Today,
            scope: ScopeFilter::All,
            ..Default::default()
        };
        let sort = SortState {
            column: SortColumn::Timestamp,
            direction: SortDirection::Desc,
        };
        let slice = evaluate_view_slice_with_tz(&snap, &filter, &sort, &now);

        assert_eq!(slice.filtered_indices.len(), 2);
        // Descending order puts r2 first
        assert_eq!(
            snap.requests[slice.filtered_indices[0] as usize].event_id(),
            "r2"
        );
        assert_eq!(slice.find_row_by_event_id(&snap, "r1"), Some(1));

        let ov = &slice.overview;
        assert_eq!(ov.total_requests, 2);
        assert_eq!(ov.total_input_tokens, 20_000);
        assert_eq!(ov.output_tokens, 1_400);
        assert_eq!(ov.total_tokens, 21_400);
        let ratios = ov.token_composition.ratios();
        let ratio_sum: f64 = ratios.iter().sum();
        assert!((ratio_sum - 1.0).abs() < 1e-9);

        assert_eq!(ov.kpi_sparklines.requests.len(), 32);
        assert_eq!(ov.heatmap_371.len(), 371);
        assert_eq!(ov.heatmap_371.last().unwrap().date, now.date_naive());
        assert_eq!(ov.heatmap_371.last().unwrap().requests, 2);

        assert_eq!(ov.model_breakdown.len(), 1);
        assert_eq!(ov.model_breakdown[0].variants.len(), 2);
        assert_eq!(ov.project_usages.len(), 2);
        assert_eq!(ov.project_usages[0].micro_heatmap.len(), 28);
    }

    #[test]
    fn snapshot_re_resolves_cached_model_enum_placeholders_and_uses_enum_routing() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let t1 = tz
            .with_ymd_and_hms(2026, 5, 10, 10, 0, 0)
            .unwrap()
            .timestamp_millis();

        let mut r1 = sample_raw(
            "r-enum-1669",
            "conv-enum",
            t1,
            "Model #1669",
            Some("gemini-flash-worker-agy"),
            1000,
            2000,
            300,
            100,
        );
        r1.model_enum = Some(1669);

        let mut r2 = sample_raw(
            "r-enum-1417",
            "conv-enum",
            t1 + 1000,
            "Model #1417",
            Some("gemini-4-argon"),
            1000,
            2000,
            300,
            100,
        );
        r2.model_enum = Some(1417);

        let mut r3 = sample_raw(
            "r-enum-unknown",
            "conv-enum",
            t1 + 2000,
            "Model #9999",
            Some("gemini-4-neon"),
            1000,
            2000,
            300,
            100,
        );
        r3.model_enum = Some(9999);

        let mut detected = HashSet::new();
        detected.insert(HarnessId::GoogleAntigravity);
        let snap = build_snapshot_with_tz(
            vec![Arc::new(r1), Arc::new(r2), Arc::new(r3)],
            HashMap::new(),
            &detected,
            ScanStats::default(),
            vec![],
            &tz,
        );

        assert_eq!(
            snap.requests[0].raw.requested_model.as_ref(),
            "Gemini Hydrogen (Orchestrator)"
        );
        assert_eq!(
            snap.requests[0].routing_status,
            crate::model::RoutingStatus::Matched
        );

        assert_eq!(
            snap.requests[1].raw.requested_model.as_ref(),
            "Gemini Argon (High)"
        );
        assert_eq!(snap.requests[1].model_family.as_ref(), "Gemini Argon");
        assert_eq!(
            snap.requests[1].routing_status,
            crate::model::RoutingStatus::Matched
        );
        assert!(snap.requests[1].estimated_cost_usd.is_some());

        assert_eq!(snap.requests[2].raw.requested_model.as_ref(), "Model #9999");
        assert_eq!(
            snap.requests[2].routing_status,
            crate::model::RoutingStatus::Variant
        );
    }

    #[test]
    fn buffered_tail_scope_dedup_anomaly_counts_and_health_slice_details_align() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 6, 15, 18, 0, 0).unwrap();
        let day_start = local_day_start_ms(&tz, now.date_naive());
        let day_end = local_day_start_ms(&tz, now.date_naive() + Duration::days(1));

        // 1. Healthy normal request in early slice
        let r_ok = sample_raw(
            "r-ok",
            "conv-1",
            day_start + 3_600_000, // 01:00
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            1_000,
            8_000,
            600,
            200,
        );

        // 2. Request that is BOTH Error AND retries=2 in the exact same slice as r_ok
        //    -> error_or_retry_count must count it ONCE (deduplicated)
        let mut r_err_retry = sample_raw(
            "r-err-retry",
            "conv-1",
            day_start + 3_660_000, // 01:01 (same slice as 01:00)
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            1_200,
            6_000,
            400,
            100,
        );
        r_err_retry.status = RequestStatus::Error;
        r_err_retry.retries = 2;
        r_err_retry.error = Some(Box::from("503 Service Unavailable"));

        // 3. Successful retried request in mid-day slice -> Degraded slice with 100% success rate
        let mut r_retry_ok = sample_raw(
            "r-retry-ok",
            "conv-1",
            day_start + 12 * 3_600_000, // 12:00
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            1_500,
            7_000,
            500,
            150,
        );
        r_retry_ok.retries = 1;

        // 4. Buffered-tail flush request (streaming_ms=200ms < 1500ms & < 6% of 10s, output=1000 >= 500)
        let mut r_tail = sample_raw(
            "r-tail",
            "conv-1",
            day_start + 16 * 3_600_000, // 16:00
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            1_000,
            9_000,
            1_000,
            400,
        );
        r_tail.timing = TimingMetrics {
            ttft_ms: Some(9_800),
            streaming_ms: Some(200),
            total_duration_ms: Some(10_000),
        };

        let mut detected = HashSet::new();
        detected.insert(HarnessId::GoogleAntigravity);
        let snap = build_snapshot_with_tz(
            vec![
                Arc::new(r_ok),
                Arc::new(r_err_retry),
                Arc::new(r_retry_ok),
                Arc::new(r_tail),
            ],
            HashMap::new(),
            &detected,
            ScanStats::default(),
            vec![],
            &tz,
        );

        assert!(ScopeFilter::ALL.contains(&ScopeFilter::BufferedTail));
        assert_eq!(ScopeFilter::BufferedTail.label_zh(), "尾部刷出");

        // Evaluate Today overview
        let all_filter = FilterState {
            time_range: TimeRangePreset::Today,
            scope: ScopeFilter::All,
            ..Default::default()
        };
        let sort = SortState::default();
        let all_slice = evaluate_view_slice_with_tz(&snap, &all_filter, &sort, &now);
        let ov = &all_slice.overview;

        assert_eq!(ov.span_start_ms, day_start);
        assert_eq!(ov.span_end_ms, day_end);
        assert_eq!(ov.total_requests, 4);
        assert_eq!(ov.error_count, 1);
        assert_eq!(ov.retry_request_count, 2);
        // Deduplicated error_or_retry_count = 2 (r-err-retry + r-retry-ok), NOT 1 + 2 = 3!
        assert_eq!(ov.error_or_retry_count, 2);
        assert_eq!(ov.buffered_tail_count, 1);

        // Verify alignment with ScopeFilter::ErrorOrRetry and ScopeFilter::BufferedTail
        let err_slice = evaluate_view_slice_with_tz(
            &snap,
            &FilterState {
                time_range: TimeRangePreset::Today,
                scope: ScopeFilter::ErrorOrRetry,
                ..Default::default()
            },
            &sort,
            &now,
        );
        assert_eq!(err_slice.filtered_indices.len(), ov.error_or_retry_count);

        let tail_slice = evaluate_view_slice_with_tz(
            &snap,
            &FilterState {
                time_range: TimeRangePreset::Today,
                scope: ScopeFilter::BufferedTail,
                ..Default::default()
            },
            &sort,
            &now,
        );
        assert_eq!(tail_slice.filtered_indices.len(), ov.buffered_tail_count);
        assert_eq!(
            snap.requests[tail_slice.filtered_indices[0] as usize].event_id(),
            "r-tail"
        );

        // Verify 32-slice ModelHealthRow::slice_details contiguity, counts, rates, and TimeSliceFilter bijection
        assert_eq!(ov.model_health.len(), 1);
        let health = &ov.model_health[0];
        assert_eq!(health.slice_details[0].start_ms, day_start);
        assert_eq!(health.slice_details[31].end_ms, day_end);
        for i in 0..32 {
            let d = health.slice_details[i];
            assert_eq!(d.status, health.slices[i]);
            assert!(d.start_ms <= d.end_ms);
            if i + 1 < 32 {
                assert_eq!(d.end_ms, health.slice_details[i + 1].start_ms);
            }
            if d.total_requests == 0 {
                assert_eq!(d.success_rate(), None);
            } else {
                // Applying TimeSliceFilter with [d.start_ms, d.end_ms) must match exact slice requests
                let drilled = evaluate_view_slice_with_tz(
                    &snap,
                    &FilterState {
                        time_range: TimeRangePreset::Today,
                        model: Some(health.model.clone()),
                        time_slice: Some(crate::filter::TimeSliceFilter {
                            start_ms: d.start_ms,
                            end_ms: d.end_ms,
                            label: format!("slice-{i}"),
                        }),
                        ..Default::default()
                    },
                    &sort,
                    &now,
                );
                assert_eq!(drilled.filtered_indices.len() as u32, d.total_requests);
            }
        }

        // Slice at 01:00 has r_ok (Success) + r_err_retry (Error, retries=2) => 50% success rate, Error status
        let err_idx = bucket_index(day_start + 3_600_000, day_start, day_end, 32);
        let err_detail = health.slice_details[err_idx];
        assert_eq!(err_detail.status, HealthSliceStatus::Error);
        assert_eq!(err_detail.total_requests, 2);
        assert_eq!(err_detail.success_count, 1);
        assert_eq!(err_detail.error_count, 1);
        assert_eq!(err_detail.retry_count, 1);
        assert!((err_detail.success_rate().unwrap() - 0.5).abs() < 1e-9);

        // Slice at 12:00 has r_retry_ok (Success, retries=1) => Degraded status, 100% success rate
        let deg_idx = bucket_index(day_start + 12 * 3_600_000, day_start, day_end, 32);
        let deg_detail = health.slice_details[deg_idx];
        assert_eq!(deg_detail.status, HealthSliceStatus::Degraded);
        assert_eq!(deg_detail.total_requests, 1);
        assert_eq!(deg_detail.success_count, 1);
        assert_eq!(deg_detail.error_count, 0);
        assert_eq!(deg_detail.retry_count, 1);
        assert!((deg_detail.success_rate().unwrap() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn snapshot_preserves_arc_ptr_eq_for_canonical_records_and_memoizes_cost_and_routing() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let t1 = tz
            .with_ymd_and_hms(2026, 6, 15, 10, 0, 0)
            .unwrap()
            .timestamp_millis();

        // Already canonical record should NEVER trigger Arc::make_mut copy-on-write
        let r_canon_1 = Arc::new(sample_raw(
            "ev-c1",
            "conv-c",
            t1,
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            2_000,
            18_000,
            600,
            200,
        ));
        let r_canon_2 = Arc::new(sample_raw(
            "ev-c2",
            "conv-c",
            t1 + 5_000,
            "Gemini Neon (XHigh)",
            Some("gemini-4-neon-control"),
            3_000,
            22_000,
            800,
            300,
        ));
        // Unnormalized placeholder triggers copy-on-write ONLY for this record
        let mut r_unnorm_inner = sample_raw(
            "ev-u1",
            "conv-c",
            t1 + 10_000,
            "Model #1417",
            Some("gemini-4-argon"),
            1_000,
            5_000,
            400,
            100,
        );
        r_unnorm_inner.model_enum = Some(1417);
        let r_unnorm = Arc::new(r_unnorm_inner);

        let snap = build_snapshot_with_tz(
            vec![
                Arc::clone(&r_canon_1),
                Arc::clone(&r_canon_2),
                Arc::clone(&r_unnorm),
            ],
            HashMap::new(),
            &HashSet::new(),
            ScanStats::default(),
            vec![],
            &tz,
        );

        // Zero-copy pointer equality preserved for canonical records!
        assert!(Arc::ptr_eq(&snap.requests[0].raw, &r_canon_1));
        assert!(Arc::ptr_eq(&snap.requests[1].raw, &r_canon_2));
        // Copy-on-write re-resolved unnormalized placeholder without mutating original Arc!
        assert!(!Arc::ptr_eq(&snap.requests[2].raw, &r_unnorm));
        assert_eq!(r_unnorm.requested_model.as_ref(), "Model #1417");
        assert_eq!(
            snap.requests[2].raw.requested_model.as_ref(),
            "Gemini Argon (High)"
        );

        // Memoized family & effort share Arc pointers across requests
        assert!(Arc::ptr_eq(
            &snap.requests[0].model_family,
            &snap.requests[1].model_family
        ));
        assert!(Arc::ptr_eq(
            snap.requests[0].model_effort.as_ref().unwrap(),
            snap.requests[1].model_effort.as_ref().unwrap()
        ));

        // Bit-identical cost & routing parity against direct unmemoized functions
        for req in &snap.requests {
            let direct_cost =
                crate::pricing::estimate_cost(&req.raw.requested_model, &req.raw.tokens);
            assert_eq!(
                req.estimated_cost_usd.map(f64::to_bits),
                direct_cost.map(|c| c.total_cost_usd.to_bits())
            );
            assert_eq!(
                req.estimated_cache_savings_usd.map(f64::to_bits),
                direct_cost.map(|c| c.cache_savings_usd.to_bits())
            );
            assert_eq!(
                req.routing_status,
                classify_routing_with_enum(
                    &req.raw.requested_model,
                    req.raw.model_enum,
                    req.raw.response_model.as_deref()
                )
            );
        }
    }
}
