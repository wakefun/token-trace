use std::collections::HashMap;
use std::sync::Arc;

use crate::model::{
    CacheAnomaly, CacheAnomalyKind, NormalizedTokenUsage, RequestRecord, RequestScope,
    RequestSpeedMetrics, RequestStatus, SpeedMode, TimingMetrics,
};

/// Aggregate throughput metrics with Tukey IQR outlier fencing and sustained-sample peak preference.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ThroughputSummary {
    pub avg_tps: Option<f64>,
    pub p50_tps: Option<f64>,
    pub peak_tps: Option<f64>,
    pub sample_count: usize,
    pub fenced_outlier_count: usize,
}

/// Aggregate TTFT latency statistics in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct TtftSummary {
    pub avg_ms: Option<f64>,
    pub p50_ms: Option<f64>,
    pub p90_ms: Option<f64>,
    pub sample_count: usize,
}

/// Computes gated per-request cache hit rate (`cache_read / total_input`).
///
/// Returns `None` when cache metrics are unreported or `total_input == 0`.
pub fn compute_cache_hit_rate(tokens: &NormalizedTokenUsage) -> Option<f64> {
    if !tokens.cache_metrics_known {
        return None;
    }
    let total_input = tokens.total_input();
    if total_input == 0 {
        return None;
    }
    Some((tokens.cache_read as f64 / total_input as f64).clamp(0.0, 1.0))
}

/// Computes aggregate cache hit rate strictly over cache-eligible requests (`cache_metrics_known && total_input > 0`).
pub fn compute_aggregate_cache_hit_rate<'a>(
    items: impl IntoIterator<Item = &'a NormalizedTokenUsage>,
) -> Option<f64> {
    let mut cache_read_sum: u128 = 0;
    let mut total_input_sum: u128 = 0;
    for t in items {
        if !t.cache_metrics_known {
            continue;
        }
        let ti = t.total_input();
        if ti == 0 {
            continue;
        }
        cache_read_sum += t.cache_read as u128;
        total_input_sum += ti as u128;
    }
    if total_input_sum == 0 {
        None
    } else {
        Some((cache_read_sum as f64 / total_input_sum as f64).clamp(0.0, 1.0))
    }
}

/// Computes per-request generation speed (`Tokens/s`) with buffered-tail flush protection.
///
/// Buffered-tail flush guard:
/// `duration_ms > 0 && streaming_ms < 1500 && (streaming_ms / duration_ms) < 0.06 && output_tokens >= 500`
///
/// Mode selection:
/// - `Stream` when `streaming_ms >= 500 && output_tokens >= 20 && !buffered_tail`
/// - Otherwise `Whole` when `duration_ms > 0 && output_tokens > 0`
pub fn compute_request_speed(
    tokens: &NormalizedTokenUsage,
    timing: &TimingMetrics,
) -> RequestSpeedMetrics {
    let output = tokens.output_tokens;
    let streaming_ms = timing.streaming_ms.unwrap_or(0);
    let duration_ms = timing.effective_duration_ms().unwrap_or(0);

    let buffered_tail = timing.streaming_ms.is_some()
        && duration_ms > 0
        && streaming_ms < 1500
        && ((streaming_ms as f64) / (duration_ms as f64)) < 0.06
        && output >= 500;

    let stream_tps = if streaming_ms > 0 && output > 0 {
        Some((output as f64) * 1000.0 / (streaming_ms as f64))
    } else {
        None
    };

    let whole_tps = if duration_ms > 0 && output > 0 {
        Some((output as f64) * 1000.0 / (duration_ms as f64))
    } else {
        None
    };

    if streaming_ms >= 500 && output >= 20 && !buffered_tail {
        let is_sustained = streaming_ms >= 3000 && output >= 100;
        RequestSpeedMetrics {
            stream_tps,
            whole_tps,
            display_tps: stream_tps,
            mode: SpeedMode::Stream,
            buffered_tail,
            denom_ms: streaming_ms,
            is_sustained,
        }
    } else if duration_ms > 0 && output > 0 {
        RequestSpeedMetrics {
            stream_tps,
            whole_tps,
            display_tps: whole_tps,
            mode: SpeedMode::Whole,
            buffered_tail,
            denom_ms: duration_ms,
            is_sustained: false,
        }
    } else {
        RequestSpeedMetrics {
            stream_tps,
            whole_tps,
            display_tps: None,
            mode: SpeedMode::None,
            buffered_tail,
            denom_ms: 0,
            is_sustained: false,
        }
    }
}

/// Computes linear-interpolated percentile `p` (`0.0..=1.0`) on an already ascending-sorted slice.
pub fn percentile_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    if sorted.len() == 1 {
        return Some(sorted[0]);
    }
    let idx = p.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    let frac = idx - lo as f64;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * frac)
}

#[derive(Debug, Clone, Copy)]
struct SpeedSample {
    tps: f64,
    whole_tps: Option<f64>,
    output_tokens: u64,
    denom_ms: u64,
    is_sustained: bool,
}

/// Computes duration-weighted aggregate throughput (`Avg TPS`, `P50 TPS`, `Peak TPS`) with Tukey IQR fencing.
///
/// Rules:
/// - Excludes compaction/checkpoint rows and untimed rows.
/// - Applies Tukey IQR upper fence `max(Q3 + 1.5 * (Q3 - Q1), Q3 * 1.25)` when `n >= 5`,
///   filtering out outliers unless `whole_tps >= tps * 0.5`.
/// - `Avg TPS = sum(output_tokens) * 1000 / sum(denom_ms)` over retained samples.
/// - `Peak TPS` prefers sustained (`streaming_ms >= 3000 && output_tokens >= 100`) samples when present.
pub fn compute_aggregate_throughput<'a>(
    requests: impl IntoIterator<Item = &'a RequestRecord>,
) -> ThroughputSummary {
    let mut samples: Vec<SpeedSample> = Vec::new();
    for req in requests {
        if req.raw.scope == RequestScope::Compaction {
            continue;
        }
        let Some(tps) = req.speed.display_tps else {
            continue;
        };
        if !tps.is_finite()
            || tps <= 0.0
            || req.speed.denom_ms == 0
            || req.raw.tokens.output_tokens == 0
        {
            continue;
        }
        samples.push(SpeedSample {
            tps,
            whole_tps: req.speed.whole_tps,
            output_tokens: req.raw.tokens.output_tokens,
            denom_ms: req.speed.denom_ms,
            is_sustained: req.speed.is_sustained,
        });
    }

    if samples.is_empty() {
        return ThroughputSummary::default();
    }

    let original_len = samples.len();
    let fenced: Vec<SpeedSample> = if samples.len() >= 5 {
        let mut sorted_tps: Vec<f64> = samples.iter().map(|s| s.tps).collect();
        sorted_tps.sort_by(f64::total_cmp);
        let q1 = percentile_sorted(&sorted_tps, 0.25).unwrap_or(0.0);
        let q3 = percentile_sorted(&sorted_tps, 0.75).unwrap_or(0.0);
        let iqr = (q3 - q1).max(0.0);
        let upper_fence = (q3 + 1.5 * iqr).max(q3 * 1.25);

        let kept: Vec<SpeedSample> = samples
            .into_iter()
            .filter(|s| {
                if s.tps <= upper_fence {
                    true
                } else {
                    s.whole_tps.is_some_and(|w| w >= s.tps * 0.5)
                }
            })
            .collect();
        if kept.is_empty() {
            // Defensive fallback if all values were somehow filtered
            return ThroughputSummary::default();
        }
        kept
    } else {
        samples
    };

    let fenced_outlier_count = original_len.saturating_sub(fenced.len());
    let total_output: u128 = fenced.iter().map(|s| s.output_tokens as u128).sum();
    let total_ms: u128 = fenced.iter().map(|s| s.denom_ms as u128).sum();
    let avg_tps = if total_ms > 0 {
        Some((total_output as f64) * 1000.0 / (total_ms as f64))
    } else {
        None
    };

    let mut tps_vals: Vec<f64> = fenced.iter().map(|s| s.tps).collect();
    tps_vals.sort_by(f64::total_cmp);
    let p50_tps = percentile_sorted(&tps_vals, 0.50);

    let sustained_peak = fenced
        .iter()
        .filter(|s| s.is_sustained)
        .map(|s| s.tps)
        .max_by(f64::total_cmp);
    let peak_tps = sustained_peak.or_else(|| tps_vals.last().copied());

    ThroughputSummary {
        avg_tps,
        p50_tps,
        peak_tps,
        sample_count: fenced.len(),
        fenced_outlier_count,
    }
}

/// Computes `Avg`, `P50`, and `P90` TTFT latency in milliseconds across non-compaction requests with `ttft_ms > 0`.
pub fn compute_aggregate_ttft<'a>(
    requests: impl IntoIterator<Item = &'a RequestRecord>,
) -> TtftSummary {
    let mut vals: Vec<f64> = Vec::new();
    for req in requests {
        if req.raw.scope == RequestScope::Compaction {
            continue;
        }
        if let Some(ttft) = req.raw.timing.ttft_ms
            && ttft > 0
        {
            vals.push(ttft as f64);
        }
    }

    if vals.is_empty() {
        return TtftSummary::default();
    }

    vals.sort_by(f64::total_cmp);
    let sum: f64 = vals.iter().sum();
    let avg_ms = Some(sum / vals.len() as f64);
    let p50_ms = percentile_sorted(&vals, 0.50);
    let p90_ms = percentile_sorted(&vals, 0.90);

    TtftSummary {
        avg_ms,
        p50_ms,
        p90_ms,
        sample_count: vals.len(),
    }
}

#[derive(Debug, Clone)]
struct CacheBaseline {
    timestamp_ms: i64,
    model_family: Arc<str>,
    model_effort: Option<Arc<str>>,
    total_input: u64,
    cache_read: u64,
    hit_rate: f64,
}

#[derive(Debug, Default)]
struct ConvSeqState {
    cache_baseline: Option<CacheBaseline>,
    last_model: Option<Arc<str>>,
}

#[inline]
fn annotate_single_record(rec: &mut RequestRecord, states: &mut HashMap<Arc<str>, ConvSeqState>) {
    rec.cache_anomaly = None;
    rec.model_switched = false;
    rec.previous_model = None;

    let state = if let Some(existing) = states.get_mut(rec.raw.conversation_id.as_ref()) {
        existing
    } else {
        states
            .entry(Arc::clone(&rec.raw.conversation_id))
            .or_default()
    };

    // Reset cache baseline on Compaction and skip flagging checkpoints
    if rec.raw.scope == RequestScope::Compaction {
        state.cache_baseline = None;
        return;
    }

    // Consecutive model switch detection (`⇄`) within the same conversation
    if let Some(prev_model) = &state.last_model
        && !prev_model.eq_ignore_ascii_case(&rec.raw.requested_model)
    {
        rec.model_switched = true;
        rec.previous_model = Some(Arc::clone(prev_model));
    }
    if !rec.raw.requested_model.is_empty() && rec.raw.requested_model.as_ref() != "Unknown Model" {
        state.last_model = Some(Arc::clone(&rec.raw.requested_model));
    }

    // Skip cache-anomaly evaluation on records with unknown cache metrics or empty failed requests
    let curr_input = rec.raw.tokens.total_input();
    if !rec.raw.tokens.cache_metrics_known || curr_input == 0 {
        if rec.raw.status != RequestStatus::Error {
            // Unreported non-error turn breaks baseline continuity
            state.cache_baseline = None;
        }
        return;
    }

    let curr_cache = rec.raw.tokens.cache_read;
    let curr_hit = (curr_cache as f64 / curr_input as f64).clamp(0.0, 1.0);

    if let Some(prev) = &state.cache_baseline {
        let same_model_bucket = prev.model_family.eq_ignore_ascii_case(&rec.model_family)
            && match (&prev.model_effort, &rec.model_effort) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            };
        let dt_ms = rec.raw.timestamp_ms - prev.timestamp_ms;
        let within_window = (0..=180_000).contains(&dt_ms);
        let large_enough =
            curr_input >= 4_000 && (curr_input as f64) >= 0.6 * (prev.total_input as f64);

        if same_model_bucket && within_window && large_enough {
            let delta_secs = dt_ms as f64 / 1000.0;
            if prev.cache_read > 0 && prev.hit_rate >= 0.20 && curr_cache == 0 {
                rec.cache_anomaly = Some(Box::new(CacheAnomaly {
                    kind: CacheAnomalyKind::Cleared,
                    prev_hit_rate: prev.hit_rate,
                    curr_hit_rate: curr_hit,
                    prev_input: prev.total_input,
                    curr_input,
                    delta_secs,
                    explanation: format!(
                        "热缓存清空：同模型连续请求间隔 {:.0}s，缓存命中率由 {:.1}% 骤降至 0.0%（输入 {} -> {}）",
                        delta_secs,
                        prev.hit_rate * 100.0,
                        prev.total_input,
                        curr_input
                    ),
                }));
            } else if prev.cache_read > 0
                && prev.hit_rate >= 0.30
                && curr_hit < prev.hit_rate * 0.5
                && (prev.hit_rate - curr_hit) >= 0.25
            {
                rec.cache_anomaly = Some(Box::new(CacheAnomaly {
                    kind: CacheAnomalyKind::Dropped,
                    prev_hit_rate: prev.hit_rate,
                    curr_hit_rate: curr_hit,
                    prev_input: prev.total_input,
                    curr_input,
                    delta_secs,
                    explanation: format!(
                        "缓存命中率骤降：同模型连续请求间隔 {:.0}s，命中率由 {:.1}% 降至 {:.1}%",
                        delta_secs,
                        prev.hit_rate * 100.0,
                        curr_hit * 100.0
                    ),
                }));
            } else if prev.cache_read == 0 && prev.total_input >= 4_000 && curr_cache == 0 {
                rec.cache_anomaly = Some(Box::new(CacheAnomaly {
                    kind: CacheAnomalyKind::Missed,
                    prev_hit_rate: prev.hit_rate,
                    curr_hit_rate: curr_hit,
                    prev_input: prev.total_input,
                    curr_input,
                    delta_secs,
                    explanation: format!(
                        "连续大上下文缓存未命中：同模型连续请求间隔 {:.0}s（输入 {} -> {}），均未命中提示词缓存",
                        delta_secs, prev.total_input, curr_input
                    ),
                }));
            }
        }
    }

    state.cache_baseline = Some(CacheBaseline {
        timestamp_ms: rec.raw.timestamp_ms,
        model_family: Arc::clone(&rec.model_family),
        model_effort: rec.model_effort.clone(),
        total_input: curr_input,
        cache_read: curr_cache,
        hit_rate: curr_hit,
    });
}

/// Detects chronological per-conversation cache anomalies (`Cleared`, `Dropped`, `Missed`)
/// and consecutive model switches (`Switched` `⇄`).
///
/// Rules for cache anomaly detection:
/// - Evaluated per conversation in chronological order.
/// - Resets baseline state on `Compaction` and skips checkpoint/compaction steps.
/// - Compares consecutive same-`(model_family, model_effort)` turns within `<= 180s`
///   where `total_input >= 4000` and `total_input >= 0.6 * prev_input`.
pub fn annotate_conversation_sequences(records: &mut [RequestRecord]) {
    if records.is_empty() {
        return;
    }

    // Fast path: when input is already chronologically ordered (as guaranteed by `build_snapshot_with_tz`),
    // run a single O(N) pass over `records` with zero per-conversation index vectors.
    let sorted_for_single_pass = records.windows(2).all(|w| {
        let a = &w[0].raw;
        let b = &w[1].raw;
        (
            a.timestamp_ms,
            a.conversation_id.as_ref(),
            a.gen_index,
            a.event_id.as_ref(),
        ) <= (
            b.timestamp_ms,
            b.conversation_id.as_ref(),
            b.gen_index,
            b.event_id.as_ref(),
        )
    }) || records.windows(2).all(|w| {
        let a = &w[0].raw;
        let b = &w[1].raw;
        (a.timestamp_ms, a.gen_index, a.event_id.as_ref())
            <= (b.timestamp_ms, b.gen_index, b.event_id.as_ref())
    });

    let mut states: HashMap<Arc<str>, ConvSeqState> = HashMap::new();
    if sorted_for_single_pass {
        for rec in records.iter_mut() {
            annotate_single_record(rec, &mut states);
        }
    } else {
        // Fallback for unsorted direct callers / unit tests: sort a single index vector once.
        let mut order: Vec<usize> = (0..records.len()).collect();
        order.sort_by(|&a, &b| {
            let ra = &records[a].raw;
            let rb = &records[b].raw;
            ra.timestamp_ms
                .cmp(&rb.timestamp_ms)
                .then_with(|| ra.conversation_id.cmp(&rb.conversation_id))
                .then_with(|| ra.gen_index.cmp(&rb.gen_index))
                .then_with(|| ra.event_id.cmp(&rb.event_id))
        });
        for idx in order {
            annotate_single_record(&mut records[idx], &mut states);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::HarnessId;
    use crate::format::format_cache_hit_rate;
    use crate::model::{RawRequestRecord, RoutingStatus, SubSource};
    use crate::models_norm::parse_model_identity;
    use chrono::NaiveDate;

    fn make_record(
        id: u32,
        conv: &str,
        ts_ms: i64,
        model: &str,
        scope: RequestScope,
        tokens: NormalizedTokenUsage,
        timing: TimingMetrics,
    ) -> RequestRecord {
        let mid = parse_model_identity(model);
        let speed = compute_request_speed(&tokens, &timing);
        let cache_hit_rate = compute_cache_hit_rate(&tokens);
        RequestRecord {
            id,
            raw: Arc::new(RawRequestRecord {
                event_id: Arc::from(format!("ev-{id}")),
                harness: HarnessId::GoogleAntigravity,
                sub_source: SubSource::Desktop,
                conversation_id: Arc::from(conv),
                execution_id: None,
                provider_request_id: None,
                provider_response_id: None,
                gen_index: id,
                timestamp_ms: ts_ms,
                scope,
                subagent_type: None,
                cascade_id: None,
                parent_cascade_id: None,
                root_cascade_id: None,
                fork_source_cascade_id: None,
                requested_model: Arc::from(mid.canonical_name),
                model_enum: None,
                response_model: None,
                response_model_full: None,
                api_provider: None,
                service_tier: None,
                tokens,
                timing,
                context_window: None,
                status: RequestStatus::Success,
                retries: 0,
                error: None,
                retry_errors: Vec::new(),
                step_indices: Vec::new(),
                source_path: Arc::from("test.db"),
                from_fallback: false,
            }),
            session_title: Arc::from("Test"),
            workspace_path: None,
            project_label: Arc::from("test"),
            git_branch: None,
            model_family: Arc::from(mid.family),
            model_effort: mid.effort.map(Arc::from),
            local_date: NaiveDate::from_ymd_opt(2026, 5, 10).unwrap(),
            local_hour: 10,
            cache_hit_rate,
            cache_anomaly: None,
            speed,
            routing_status: RoutingStatus::Matched,
            model_switched: false,
            previous_model: None,
            estimated_cost_usd: None,
            estimated_cache_savings_usd: None,
        }
    }

    #[test]
    fn gated_cache_hit_rate_handles_zero_subpercent_and_unreported() {
        let req_a = NormalizedTokenUsage::from_raw(2000, 0, 0, 100, 0, 100, true);
        let req_b = NormalizedTokenUsage::from_raw(4990, 10, 0, 100, 0, 100, true);
        let req_c = NormalizedTokenUsage::from_raw(5000, 0, 0, 100, 0, 100, false);

        assert_eq!(
            format_cache_hit_rate(compute_cache_hit_rate(&req_a)),
            "0.0%"
        );
        assert_eq!(format_cache_hit_rate(compute_cache_hit_rate(&req_b)), "<1%");
        assert_eq!(format_cache_hit_rate(compute_cache_hit_rate(&req_c)), "—");

        let agg = compute_aggregate_cache_hit_rate([&req_a, &req_b, &req_c]).unwrap();
        assert!((agg - (10.0 / 7000.0)).abs() < 1e-12);
    }

    #[test]
    fn cache_anomaly_detects_cleared_dropped_missed_and_resets_on_compaction() {
        let base_ts = 1_778_400_000_000_i64;
        // 1) Cleared
        let mut cleared_seq = vec![
            make_record(
                1,
                "c1",
                base_ts,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c1",
                base_ts + 45_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(21500, 0, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
        ];
        annotate_conversation_sequences(&mut cleared_seq);
        assert!(cleared_seq[0].cache_anomaly.is_none());
        assert_eq!(
            cleared_seq[1].cache_anomaly.as_ref().map(|a| a.kind),
            Some(CacheAnomalyKind::Cleared)
        );

        // 2) Dropped (80% -> 20%)
        let mut dropped_seq = vec![
            make_record(
                1,
                "c2",
                base_ts,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c2",
                base_ts + 30_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(16000, 4000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
        ];
        annotate_conversation_sequences(&mut dropped_seq);
        assert_eq!(
            dropped_seq[1].cache_anomaly.as_ref().map(|a| a.kind),
            Some(CacheAnomalyKind::Dropped)
        );

        // 3) Missed (consecutive 0% on large input)
        let mut missed_seq = vec![
            make_record(
                1,
                "c3",
                base_ts,
                "Gemini Carbon (High)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(10000, 0, 0, 300, 0, 300, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c3",
                base_ts + 60_000,
                "Gemini Carbon (High)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(12000, 0, 0, 300, 0, 300, true),
                TimingMetrics::default(),
            ),
        ];
        annotate_conversation_sequences(&mut missed_seq);
        assert_eq!(
            missed_seq[1].cache_anomaly.as_ref().map(|a| a.kind),
            Some(CacheAnomalyKind::Missed)
        );

        // 4) Compaction resets baseline without false anomaly
        let mut compacted_seq = vec![
            make_record(
                1,
                "c4",
                base_ts,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c4",
                base_ts + 20_000,
                "Gemini Neon (XHigh)",
                RequestScope::Compaction,
                NormalizedTokenUsage::from_raw(20000, 0, 0, 400, 0, 400, true),
                TimingMetrics::default(),
            ),
            make_record(
                3,
                "c4",
                base_ts + 40_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(15000, 0, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
        ];
        annotate_conversation_sequences(&mut compacted_seq);
        assert!(compacted_seq[1].cache_anomaly.is_none());
        assert!(compacted_seq[2].cache_anomaly.is_none());

        // 5) Beyond 180s or model switch does NOT trigger cache anomaly, and model switch sets flag
        let mut switched_seq = vec![
            make_record(
                1,
                "c5",
                base_ts,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c5",
                base_ts + 30_000,
                "Gemini Carbon (High)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(21000, 0, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
        ];
        annotate_conversation_sequences(&mut switched_seq);
        assert!(switched_seq[1].cache_anomaly.is_none());
        assert!(switched_seq[1].model_switched);
        assert_eq!(
            switched_seq[1].previous_model.as_deref(),
            Some("Gemini Neon (XHigh)")
        );

        // 6) Unsorted input fallback produces identical results to sorted input fast path
        let mut sorted_multi = vec![
            make_record(
                1,
                "c-a",
                base_ts,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                2,
                "c-b",
                base_ts + 10_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(4000, 16000, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                3,
                "c-a",
                base_ts + 30_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(20000, 0, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
            make_record(
                4,
                "c-b",
                base_ts + 40_000,
                "Gemini Carbon (High)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(20000, 0, 0, 500, 0, 500, true),
                TimingMetrics::default(),
            ),
        ];
        let mut unsorted_multi = vec![
            sorted_multi[3].clone(),
            sorted_multi[2].clone(),
            sorted_multi[1].clone(),
            sorted_multi[0].clone(),
        ];
        annotate_conversation_sequences(&mut sorted_multi);
        annotate_conversation_sequences(&mut unsorted_multi);

        // Compare by event_id
        for s in &sorted_multi {
            let u = unsorted_multi
                .iter()
                .find(|r| r.event_id() == s.event_id())
                .unwrap();
            assert_eq!(s.cache_anomaly, u.cache_anomaly);
            assert_eq!(s.model_switched, u.model_switched);
            assert_eq!(s.previous_model, u.previous_model);
        }
        assert_eq!(
            sorted_multi[2].cache_anomaly.as_ref().map(|a| a.kind),
            Some(CacheAnomalyKind::Cleared)
        );
        assert!(sorted_multi[3].model_switched);
    }

    #[test]
    fn buffered_tail_guard_falls_back_to_whole_duration() {
        let tokens = NormalizedTokenUsage::from_raw(1000, 5000, 0, 1200, 800, 400, true);
        let timing = TimingMetrics {
            ttft_ms: Some(14_800),
            streaming_ms: Some(200),
            total_duration_ms: Some(15_000),
        };
        let speed = compute_request_speed(&tokens, &timing);
        assert!(speed.buffered_tail);
        assert_eq!(speed.mode, SpeedMode::Whole);
        assert!((speed.display_tps.unwrap() - 80.0).abs() < 1e-6);
        assert!((speed.stream_tps.unwrap() - 6000.0).abs() < 1e-6);
    }

    #[test]
    fn aggregate_throughput_is_duration_weighted_and_tukey_fenced() {
        let base_ts = 1_778_400_000_000_i64;
        // Scenario 1: duration-weighted avg = (100 + 900) * 1000 / (1000 + 3000) = 250.0 tok/s
        let r1 = make_record(
            1,
            "c1",
            base_ts,
            "Gemini Neon (XHigh)",
            RequestScope::Primary,
            NormalizedTokenUsage::from_raw(1000, 0, 0, 100, 0, 100, true),
            TimingMetrics {
                ttft_ms: Some(400),
                streaming_ms: Some(1000),
                total_duration_ms: Some(1400),
            },
        );
        let r2 = make_record(
            2,
            "c1",
            base_ts + 5000,
            "Gemini Neon (XHigh)",
            RequestScope::Primary,
            NormalizedTokenUsage::from_raw(1000, 0, 0, 900, 0, 900, true),
            TimingMetrics {
                ttft_ms: Some(500),
                streaming_ms: Some(3000),
                total_duration_ms: Some(3500),
            },
        );
        let agg = compute_aggregate_throughput([&r1, &r2]);
        assert!((agg.avg_tps.unwrap() - 250.0).abs() < 1e-6);
        assert!((agg.peak_tps.unwrap() - 300.0).abs() < 1e-6);

        // Scenario 2: Tukey IQR upper fence removes 950 tok/s outlier whose whole_tps is 70 tok/s
        let mut runs = Vec::new();
        for (i, tps) in [90u64, 95, 100, 105, 110].into_iter().enumerate() {
            runs.push(make_record(
                i as u32 + 1,
                "c2",
                base_ts + (i as i64) * 10_000,
                "Gemini Neon (XHigh)",
                RequestScope::Primary,
                NormalizedTokenUsage::from_raw(1000, 0, 0, tps * 4, 0, tps * 4, true),
                TimingMetrics {
                    ttft_ms: Some(1000),
                    streaming_ms: Some(4000),
                    total_duration_ms: Some(5000),
                },
            ));
        }
        // Anomalous burst: 950 tokens in 1000ms streaming (950 tok/s) but 13571ms total (~70 tok/s whole)
        // streaming_ms / duration_ms = 1000 / 13571 = 0.0737 (>= 0.06, so passes buffered_tail, caught by Tukey IQR!)
        runs.push(make_record(
            99,
            "c2",
            base_ts + 60_000,
            "Gemini Neon (XHigh)",
            RequestScope::Primary,
            NormalizedTokenUsage::from_raw(1000, 0, 0, 950, 0, 950, true),
            TimingMetrics {
                ttft_ms: Some(12_571),
                streaming_ms: Some(1000),
                total_duration_ms: Some(13_571),
            },
        ));
        let fenced = compute_aggregate_throughput(runs.iter());
        assert_eq!(fenced.fenced_outlier_count, 1);
        assert_eq!(fenced.sample_count, 5);
        assert!((fenced.peak_tps.unwrap() - 110.0).abs() < 1e-6);
        assert!((fenced.avg_tps.unwrap() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn ttft_quantiles_exclude_compactions_and_zeroes() {
        let base_ts = 1_778_400_000_000_i64;
        let recs: Vec<RequestRecord> = [100u64, 200, 300, 400, 1000]
            .into_iter()
            .enumerate()
            .map(|(i, ttft)| {
                make_record(
                    i as u32,
                    "c",
                    base_ts + i as i64 * 1000,
                    "Gemini Neon (XHigh)",
                    RequestScope::Primary,
                    NormalizedTokenUsage::from_raw(100, 0, 0, 100, 0, 100, true),
                    TimingMetrics {
                        ttft_ms: Some(ttft),
                        streaming_ms: Some(1000),
                        total_duration_ms: Some(ttft + 1000),
                    },
                )
            })
            .chain(std::iter::once(make_record(
                99,
                "c",
                base_ts + 9000,
                "Gemini Neon (XHigh)",
                RequestScope::Compaction,
                NormalizedTokenUsage::from_raw(100, 0, 0, 100, 0, 100, true),
                TimingMetrics {
                    ttft_ms: Some(99_999),
                    streaming_ms: Some(1000),
                    total_duration_ms: Some(100_999),
                },
            )))
            .collect();

        let ttft = compute_aggregate_ttft(recs.iter());
        assert_eq!(ttft.sample_count, 5);
        assert!((ttft.avg_ms.unwrap() - 400.0).abs() < 1e-6);
        assert!((ttft.p50_ms.unwrap() - 300.0).abs() < 1e-6);
        assert!((ttft.p90_ms.unwrap() - 760.0).abs() < 1e-6);
    }
}
