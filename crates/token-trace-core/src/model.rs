use std::sync::Arc;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::catalog::HarnessId;

/// Originating installation sub-source within a harness (e.g., Antigravity Desktop vs CLI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SubSource {
    Desktop,
    Cli,
    Ide,
    Acp,
    Custom,
}

impl SubSource {
    pub fn short_badge(self) -> &'static str {
        match self {
            SubSource::Desktop => "App",
            SubSource::Cli => "CLI",
            SubSource::Ide => "IDE",
            SubSource::Acp => "ACP",
            SubSource::Custom => "自定义",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            SubSource::Desktop => "Desktop",
            SubSource::Cli => "CLI",
            SubSource::Ide => "IDE",
            SubSource::Acp => "ACP",
            SubSource::Custom => "Custom",
        }
    }
}

/// Execution scope of an LLM request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequestScope {
    Primary,
    Subagent,
    Compaction,
}

impl RequestScope {
    pub fn display_name_zh(self) -> &'static str {
        match self {
            RequestScope::Primary => "主会话",
            RequestScope::Subagent => "子代理",
            RequestScope::Compaction => "上下文压缩",
        }
    }
}

/// Terminal execution status of an LLM request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequestStatus {
    Success,
    Error,
    Canceled,
}

impl RequestStatus {
    pub fn display_name_zh(self) -> &'static str {
        match self {
            RequestStatus::Success => "成功",
            RequestStatus::Error => "错误",
            RequestStatus::Canceled => "取消",
        }
    }
}

/// Canonical, non-double-counted token usage breakdown for a single LLM request.
///
/// Invariants:
/// - `total_input() = uncached_input + cache_read + cache_write`
/// - `output_tokens` ALREADY includes `thinking_tokens` (`output_tokens >= thinking_tokens + visible_output_tokens`)
/// - `total_tokens() = total_input() + output_tokens`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NormalizedTokenUsage {
    pub uncached_input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub visible_output_tokens: u64,
    pub cache_metrics_known: bool,
}

impl NormalizedTokenUsage {
    /// Constructs a canonical token breakdown reconciling reported output vs thinking + visible response tokens.
    ///
    /// `effective_output = max(reported_output, thinking + visible)`
    pub fn from_raw(
        uncached_input: u64,
        cache_read: u64,
        cache_write: u64,
        reported_output: u64,
        thinking_tokens: u64,
        reported_visible_output: u64,
        cache_metrics_known: bool,
    ) -> Self {
        let sum_split = thinking_tokens.saturating_add(reported_visible_output);
        let output_tokens = reported_output.max(sum_split);
        let visible_output_tokens = if reported_visible_output > 0 {
            reported_visible_output
        } else {
            output_tokens.saturating_sub(thinking_tokens)
        };
        Self {
            uncached_input,
            cache_read,
            cache_write,
            output_tokens,
            thinking_tokens,
            visible_output_tokens,
            cache_metrics_known,
        }
    }

    #[inline]
    pub fn total_input(&self) -> u64 {
        self.uncached_input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    #[inline]
    pub fn total_tokens(&self) -> u64 {
        self.total_input().saturating_add(self.output_tokens)
    }

    /// Visible output share used for proportional stacked bars so `thinking + bar_visible_output == output_tokens`.
    #[inline]
    pub fn bar_visible_output(&self) -> u64 {
        self.output_tokens.saturating_sub(self.thinking_tokens)
    }

    /// Uncached input plus cache-write tokens for 4-segment stacked composition bars.
    #[inline]
    pub fn bar_uncached_input(&self) -> u64 {
        self.uncached_input.saturating_add(self.cache_write)
    }
}

/// Request timing measurements in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TimingMetrics {
    pub ttft_ms: Option<u64>,
    pub streaming_ms: Option<u64>,
    pub total_duration_ms: Option<u64>,
}

impl TimingMetrics {
    /// Returns the total request duration in milliseconds, deriving `ttft_ms + streaming_ms` when explicit duration is absent.
    pub fn effective_duration_ms(&self) -> Option<u64> {
        if let Some(d) = self.total_duration_ms
            && d > 0
        {
            return Some(d);
        }
        match (self.ttft_ms, self.streaming_ms) {
            (Some(t), Some(s)) if t.saturating_add(s) > 0 => Some(t.saturating_add(s)),
            (None, Some(s)) if s > 0 => Some(s),
            (Some(t), None) if t > 0 => Some(t),
            _ => None,
        }
    }
}

/// Context window category usage node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContextCategoryUsage {
    pub label: Arc<str>,
    pub tokens: u64,
    pub children: Vec<ContextCategoryUsage>,
}

/// Context window occupancy snapshot reported for a generation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContextWindowUsage {
    pub used_tokens: u64,
    pub max_tokens: u64,
    pub categories: Vec<ContextCategoryUsage>,
}

impl ContextWindowUsage {
    pub fn utilization_ratio(&self) -> Option<f64> {
        if self.max_tokens == 0 {
            None
        } else {
            Some(self.used_tokens as f64 / self.max_tokens as f64)
        }
    }
}

/// Canonical session/conversation provenance metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionMetadata {
    pub conversation_id: Arc<str>,
    pub harness: Option<HarnessId>,
    pub sub_source: Option<SubSource>,
    pub title: Option<Arc<str>>,
    pub workspace_path: Option<Arc<str>>,
    pub git_root: Option<Arc<str>>,
    pub repo_name: Option<Arc<str>>,
    pub project_label: Option<Arc<str>>,
    pub git_branch: Option<Arc<str>>,
    pub parent_conversation_id: Option<Arc<str>>,
    pub root_conversation_id: Option<Arc<str>>,
    pub fork_source_conversation_id: Option<Arc<str>>,
    pub subagent_type: Option<Arc<str>>,
    pub created_at_ms: Option<i64>,
    pub updated_at_ms: Option<i64>,
    pub source_path: Arc<str>,
}

/// Raw canonical request emitted by a `HarnessProvider` and persisted in the incremental disk cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawRequestRecord {
    pub event_id: Arc<str>,
    pub harness: HarnessId,
    pub sub_source: SubSource,
    pub conversation_id: Arc<str>,
    pub execution_id: Option<Arc<str>>,
    pub provider_request_id: Option<Arc<str>>,
    pub provider_response_id: Option<Box<str>>,
    pub gen_index: u32,
    pub timestamp_ms: i64,
    pub scope: RequestScope,
    pub subagent_type: Option<Arc<str>>,
    pub cascade_id: Option<Arc<str>>,
    pub parent_cascade_id: Option<Arc<str>>,
    pub root_cascade_id: Option<Arc<str>>,
    pub fork_source_cascade_id: Option<Arc<str>>,
    pub requested_model: Arc<str>,
    pub model_enum: Option<u32>,
    pub response_model: Option<Arc<str>>,
    pub response_model_full: Option<Arc<str>>,
    pub api_provider: Option<Arc<str>>,
    pub service_tier: Option<Arc<str>>,
    pub tokens: NormalizedTokenUsage,
    pub timing: TimingMetrics,
    pub context_window: Option<ContextWindowUsage>,
    pub status: RequestStatus,
    pub retries: u32,
    pub error: Option<Box<str>>,
    pub retry_errors: Vec<Box<str>>,
    pub step_indices: Vec<u32>,
    pub source_path: Arc<str>,
    pub from_fallback: bool,
}

/// Kind of chronological prompt-cache anomaly detected between consecutive turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CacheAnomalyKind {
    /// Warm prompt cache suddenly dropped to zero (`缓存清空`).
    Cleared,
    /// Prompt cache hit rate dropped sharply below baseline (`缓存骤降`).
    Dropped,
    /// Consecutive large prompt turns on the same model missed prompt cache entirely (`缓存未命中`).
    Missed,
}

impl CacheAnomalyKind {
    pub fn display_name_zh(self) -> &'static str {
        match self {
            CacheAnomalyKind::Cleared => "缓存清空",
            CacheAnomalyKind::Dropped => "缓存骤降",
            CacheAnomalyKind::Missed => "缓存未命中",
        }
    }
}

/// Diagnostic details for a detected prompt-cache anomaly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheAnomaly {
    pub kind: CacheAnomalyKind,
    pub prev_hit_rate: f64,
    pub curr_hit_rate: f64,
    pub prev_input: u64,
    pub curr_input: u64,
    pub delta_secs: f64,
    pub explanation: String,
}

/// Throughput calculation mode for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpeedMode {
    Stream,
    Whole,
    #[default]
    None,
}

/// Per-request generation speed metrics and buffered-tail guard flag.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RequestSpeedMetrics {
    pub stream_tps: Option<f64>,
    pub whole_tps: Option<f64>,
    pub display_tps: Option<f64>,
    pub mode: SpeedMode,
    pub buffered_tail: bool,
    pub denom_ms: u64,
    pub is_sustained: bool,
}

/// Model routing comparison result between requested model and actual `responseModel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoutingStatus {
    Matched,
    Variant,
    Mismatch,
}

impl RoutingStatus {
    pub fn display_name_zh(self) -> &'static str {
        match self {
            RoutingStatus::Matched => "一致",
            RoutingStatus::Variant => "路由变体",
            RoutingStatus::Mismatch => "异族返回",
        }
    }
}

/// Enriched canonical request record with pre-computed analytics stored in `AnalyticsSnapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestRecord {
    pub id: u32,
    pub raw: Arc<RawRequestRecord>,
    pub session_title: Arc<str>,
    pub workspace_path: Option<Arc<str>>,
    pub project_label: Arc<str>,
    pub git_branch: Option<Arc<str>>,
    pub model_family: Arc<str>,
    pub model_effort: Option<Arc<str>>,
    pub local_date: NaiveDate,
    pub local_hour: u8,
    pub cache_hit_rate: Option<f64>,
    pub cache_anomaly: Option<Box<CacheAnomaly>>,
    pub speed: RequestSpeedMetrics,
    pub routing_status: RoutingStatus,
    pub model_switched: bool,
    pub previous_model: Option<Arc<str>>,
    pub estimated_cost_usd: Option<f64>,
    pub estimated_cache_savings_usd: Option<f64>,
}

impl RequestRecord {
    #[inline]
    pub fn event_id(&self) -> &str {
        &self.raw.event_id
    }

    #[inline]
    pub fn timestamp_ms(&self) -> i64 {
        self.raw.timestamp_ms
    }

    #[inline]
    pub fn has_routing_change(&self) -> bool {
        self.routing_status != RoutingStatus::Matched || self.model_switched
    }

    #[inline]
    pub fn has_error_or_retry(&self) -> bool {
        self.raw.status == RequestStatus::Error
            || self.raw.retries > 0
            || self.raw.error.is_some()
            || !self.raw.retry_errors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_usage_never_double_counts_thinking() {
        let u = NormalizedTokenUsage::from_raw(1000, 4000, 0, 800, 500, 300, true);
        assert_eq!(u.total_input(), 5000);
        assert_eq!(u.output_tokens, 800);
        assert_eq!(u.thinking_tokens, 500);
        assert_eq!(u.visible_output_tokens, 300);
        assert_eq!(u.total_tokens(), 5800);
        assert_eq!(
            u.cache_read + u.bar_uncached_input() + u.thinking_tokens + u.bar_visible_output(),
            u.total_tokens()
        );
    }

    #[test]
    fn token_usage_reconciles_effective_output_max() {
        // When thinking + visible exceeds reported output, effective_output = thinking + visible
        let u = NormalizedTokenUsage::from_raw(200, 300, 50, 400, 350, 250, true);
        assert_eq!(u.total_input(), 550);
        assert_eq!(u.output_tokens, 600);
        assert_eq!(u.total_tokens(), 1150);

        // When reported_visible_output is 0, visible_output_tokens derives from output - thinking
        let u2 = NormalizedTokenUsage::from_raw(100, 0, 0, 900, 600, 0, true);
        assert_eq!(u2.output_tokens, 900);
        assert_eq!(u2.visible_output_tokens, 300);
        assert_eq!(u2.total_tokens(), 1000);
    }

    #[test]
    fn request_record_footprint_is_compact_at_or_below_256_bytes() {
        let req_size = std::mem::size_of::<RequestRecord>();
        let raw_size = std::mem::size_of::<RawRequestRecord>();
        assert!(
            req_size <= 256,
            "RequestRecord size {req_size} exceeds 256-byte budget (RawRequestRecord = {raw_size} B)"
        );
        assert!(
            raw_size < 600,
            "RawRequestRecord size {raw_size} should be compacted below 600 bytes"
        );
    }

    #[test]
    fn compact_raw_request_and_session_round_trip_serde_from_legacy_string_schema() {
        #[derive(Serialize)]
        struct LegacyContextCategoryUsage {
            label: String,
            tokens: u64,
            children: Vec<LegacyContextCategoryUsage>,
        }
        #[derive(Serialize)]
        struct LegacyContextWindowUsage {
            used_tokens: u64,
            max_tokens: u64,
            categories: Vec<LegacyContextCategoryUsage>,
        }
        #[derive(Serialize)]
        struct LegacyRawRequestRecord {
            event_id: String,
            harness: HarnessId,
            sub_source: SubSource,
            conversation_id: String,
            execution_id: Option<String>,
            provider_request_id: Option<String>,
            provider_response_id: Option<String>,
            gen_index: u32,
            timestamp_ms: i64,
            scope: RequestScope,
            subagent_type: Option<String>,
            cascade_id: Option<String>,
            parent_cascade_id: Option<String>,
            root_cascade_id: Option<String>,
            fork_source_cascade_id: Option<String>,
            requested_model: String,
            model_enum: Option<u32>,
            response_model: Option<String>,
            response_model_full: Option<String>,
            api_provider: Option<String>,
            service_tier: Option<String>,
            tokens: NormalizedTokenUsage,
            timing: TimingMetrics,
            context_window: Option<LegacyContextWindowUsage>,
            status: RequestStatus,
            retries: u32,
            error: Option<String>,
            retry_errors: Vec<String>,
            step_indices: Vec<u32>,
            source_path: String,
            from_fallback: bool,
        }

        let legacy = LegacyRawRequestRecord {
            event_id: "ev-legacy-1".to_string(),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: "conv-legacy".to_string(),
            execution_id: Some("exec-legacy".to_string()),
            provider_request_id: Some("ev-legacy-1".to_string()),
            provider_response_id: Some("resp-legacy-1".to_string()),
            gen_index: 2,
            timestamp_ms: 1_760_000_000_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some("conv-legacy".to_string()),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: "Gemini Neon (XHigh)".to_string(),
            model_enum: Some(1535),
            response_model: Some("gemini-4-neon-control".to_string()),
            response_model_full: Some("models/gemini-4-neon-control".to_string()),
            api_provider: Some("google".to_string()),
            service_tier: Some("priority".to_string()),
            tokens: NormalizedTokenUsage::from_raw(500, 1500, 0, 300, 100, 200, true),
            timing: TimingMetrics {
                ttft_ms: Some(400),
                streaming_ms: Some(1200),
                total_duration_ms: Some(1600),
            },
            context_window: Some(LegacyContextWindowUsage {
                used_tokens: 2000,
                max_tokens: 1_000_000,
                categories: vec![LegacyContextCategoryUsage {
                    label: "System Prompt".to_string(),
                    tokens: 2000,
                    children: vec![],
                }],
            }),
            status: RequestStatus::Success,
            retries: 1,
            error: Some("transient".to_string()),
            retry_errors: vec!["429".to_string()],
            step_indices: vec![1, 2],
            source_path: "conv-legacy.db".to_string(),
            from_fallback: false,
        };

        let encoded = serde_json::to_string(&legacy).expect("serialize legacy");
        let decoded: Arc<RawRequestRecord> =
            serde_json::from_str(&encoded).expect("deserialize into Arc<RawRequestRecord>");
        assert_eq!(decoded.event_id.as_ref(), "ev-legacy-1");
        assert_eq!(
            decoded.provider_response_id.as_deref(),
            Some("resp-legacy-1")
        );
        assert_eq!(decoded.error.as_deref(), Some("transient"));
        assert_eq!(decoded.retry_errors.len(), 1);
        assert_eq!(decoded.retry_errors[0].as_ref(), "429");
        assert_eq!(
            decoded.context_window.as_ref().unwrap().categories[0]
                .label
                .as_ref(),
            "System Prompt"
        );
    }
}
