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
    pub label: String,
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
    pub conversation_id: String,
    pub harness: Option<HarnessId>,
    pub sub_source: Option<SubSource>,
    pub title: Option<String>,
    pub workspace_path: Option<String>,
    pub git_root: Option<String>,
    pub repo_name: Option<String>,
    pub project_label: Option<String>,
    pub git_branch: Option<String>,
    pub parent_conversation_id: Option<String>,
    pub root_conversation_id: Option<String>,
    pub fork_source_conversation_id: Option<String>,
    pub subagent_type: Option<String>,
    pub created_at_ms: Option<i64>,
    pub updated_at_ms: Option<i64>,
    pub source_path: String,
}

/// Raw canonical request emitted by a `HarnessProvider` and persisted in the incremental disk cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawRequestRecord {
    pub event_id: String,
    pub harness: HarnessId,
    pub sub_source: SubSource,
    pub conversation_id: String,
    pub execution_id: Option<String>,
    pub provider_request_id: Option<String>,
    pub provider_response_id: Option<String>,
    pub gen_index: u32,
    pub timestamp_ms: i64,
    pub scope: RequestScope,
    pub subagent_type: Option<String>,
    pub cascade_id: Option<String>,
    pub parent_cascade_id: Option<String>,
    pub root_cascade_id: Option<String>,
    pub fork_source_cascade_id: Option<String>,
    pub requested_model: String,
    pub model_enum: Option<u32>,
    pub response_model: Option<String>,
    pub response_model_full: Option<String>,
    pub api_provider: Option<String>,
    pub service_tier: Option<String>,
    pub tokens: NormalizedTokenUsage,
    pub timing: TimingMetrics,
    pub context_window: Option<ContextWindowUsage>,
    pub status: RequestStatus,
    pub retries: u32,
    pub error: Option<String>,
    pub retry_errors: Vec<String>,
    pub step_indices: Vec<u32>,
    pub source_path: String,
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
    pub raw: RawRequestRecord,
    pub session_title: String,
    pub workspace_path: Option<String>,
    pub project_label: String,
    pub git_branch: Option<String>,
    pub model_family: String,
    pub model_effort: Option<String>,
    pub local_date: NaiveDate,
    pub local_hour: u8,
    pub cache_hit_rate: Option<f64>,
    pub cache_anomaly: Option<CacheAnomaly>,
    pub speed: RequestSpeedMetrics,
    pub routing_status: RoutingStatus,
    pub model_switched: bool,
    pub previous_model: Option<String>,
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
}
