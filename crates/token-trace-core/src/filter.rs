use chrono::{DateTime, Duration, TimeZone};
use serde::{Deserialize, Serialize};

use crate::catalog::HarnessId;
use crate::model::{RequestRecord, RequestScope, SubSource};

/// Calendar & rolling time window presets evaluated against local wall-clock midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TimeRangePreset {
    Today,
    Last24h,
    Yesterday,
    #[default]
    Last7d,
    Last30d,
    All,
}

impl TimeRangePreset {
    pub const ALL: [TimeRangePreset; 6] = [
        TimeRangePreset::Today,
        TimeRangePreset::Last24h,
        TimeRangePreset::Yesterday,
        TimeRangePreset::Last7d,
        TimeRangePreset::Last30d,
        TimeRangePreset::All,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            TimeRangePreset::Today => "今日",
            TimeRangePreset::Last24h => "24小时",
            TimeRangePreset::Yesterday => "昨日",
            TimeRangePreset::Last7d => "7天",
            TimeRangePreset::Last30d => "30天",
            TimeRangePreset::All => "全部",
        }
    }

    /// Evaluates whether a request timestamp + precomputed local date falls inside this preset.
    pub fn matches<Tz: TimeZone>(
        self,
        timestamp_ms: i64,
        req_local_date: chrono::NaiveDate,
        now: &DateTime<Tz>,
    ) -> bool {
        let today = now.date_naive();
        match self {
            TimeRangePreset::Today => req_local_date == today,
            TimeRangePreset::Yesterday => today
                .pred_opt()
                .is_some_and(|yesterday| req_local_date == yesterday),
            TimeRangePreset::Last24h => {
                let cutoff_ms = now.timestamp_millis() - 86_400_000;
                timestamp_ms >= cutoff_ms
            }
            TimeRangePreset::Last7d => {
                let start = today - Duration::days(6);
                req_local_date >= start && req_local_date <= today
            }
            TimeRangePreset::Last30d => {
                let start = today - Duration::days(29);
                req_local_date >= start && req_local_date <= today
            }
            TimeRangePreset::All => true,
        }
    }
}

/// Optional drill-down slice created when clicking a bucket in the trend chart or 371-cell heatmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSliceFilter {
    pub start_ms: i64,
    pub end_ms: i64,
    pub label: String,
}

impl TimeSliceFilter {
    pub fn matches(&self, timestamp_ms: i64) -> bool {
        timestamp_ms >= self.start_ms && timestamp_ms < self.end_ms
    }
}

/// Request scope / anomaly filter selector in the global filter bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ScopeFilter {
    #[default]
    All,
    Primary,
    Subagent,
    Compaction,
    ErrorOrRetry,
    CacheAnomaly,
    RoutingChange,
    BufferedTail,
}

impl ScopeFilter {
    pub const ALL: [ScopeFilter; 8] = [
        ScopeFilter::All,
        ScopeFilter::Primary,
        ScopeFilter::Subagent,
        ScopeFilter::Compaction,
        ScopeFilter::ErrorOrRetry,
        ScopeFilter::CacheAnomaly,
        ScopeFilter::RoutingChange,
        ScopeFilter::BufferedTail,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            ScopeFilter::All => "全部",
            ScopeFilter::Primary => "主会话",
            ScopeFilter::Subagent => "子代理",
            ScopeFilter::Compaction => "上下文压缩",
            ScopeFilter::ErrorOrRetry => "错误/重试",
            ScopeFilter::CacheAnomaly => "缓存异常",
            ScopeFilter::RoutingChange => "路由异动",
            ScopeFilter::BufferedTail => "尾部刷出",
        }
    }

    pub fn matches(self, req: &RequestRecord) -> bool {
        match self {
            ScopeFilter::All => true,
            ScopeFilter::Primary => req.raw.scope == RequestScope::Primary,
            ScopeFilter::Subagent => req.raw.scope == RequestScope::Subagent,
            ScopeFilter::Compaction => req.raw.scope == RequestScope::Compaction,
            ScopeFilter::ErrorOrRetry => req.has_error_or_retry(),
            ScopeFilter::CacheAnomaly => req.cache_anomaly.is_some(),
            ScopeFilter::RoutingChange => req.has_routing_change(),
            ScopeFilter::BufferedTail => req.speed.buffered_tail,
        }
    }
}

/// Global synchronized cross-filter state shared across Overview (`数据概览`) and Requests (`请求追踪`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilterState {
    pub harness: Option<HarnessId>,
    pub sub_source: Option<SubSource>,
    pub time_range: TimeRangePreset,
    pub time_slice: Option<TimeSliceFilter>,
    pub scope: ScopeFilter,
    pub model: Option<String>,
    pub response_model: Option<String>,
    pub project: Option<String>,
    pub conversation_id: Option<String>,
    pub search_query: String,
}

/// Zero-allocation ASCII case-insensitive substring check.
///
/// Sound for arbitrary UTF-8 `haystack` whenever `needle` contains only ASCII bytes (`0x00..=0x7F`),
/// because UTF-8 multi-byte sequences never contain bytes below `0x80`.
#[inline]
pub fn contains_ascii_case_insensitive(haystack: &str, needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hay = haystack.as_bytes();
    if needle.len() > hay.len() {
        return false;
    }
    let first_lower = needle[0].to_ascii_lowercase();
    let first_upper = first_lower.to_ascii_uppercase();
    let end = hay.len() - needle.len();
    let mut i = 0;
    while i <= end {
        let b = hay[i];
        if (b == first_lower || b == first_upper)
            && hay[i..i + needle.len()].eq_ignore_ascii_case(needle)
        {
            return true;
        }
        i += 1;
    }
    false
}

enum PreparedSearch<'a> {
    Empty,
    Ascii(&'a [u8]),
    Unicode(String),
}

impl PreparedSearch<'_> {
    #[inline]
    fn matches_str(&self, hay: &str) -> bool {
        match self {
            PreparedSearch::Empty => true,
            PreparedSearch::Ascii(needle) => contains_ascii_case_insensitive(hay, needle),
            PreparedSearch::Unicode(lower_needle) => hay.to_lowercase().contains(lower_needle),
        }
    }

    #[inline]
    fn matches_record(&self, req: &RequestRecord) -> bool {
        if matches!(self, PreparedSearch::Empty) {
            return true;
        }
        self.matches_str(&req.session_title)
            || self.matches_str(&req.project_label)
            || self.matches_str(&req.raw.requested_model)
            || req
                .raw
                .response_model
                .as_deref()
                .is_some_and(|s| self.matches_str(s))
            || self.matches_str(&req.raw.conversation_id)
            || req
                .raw
                .subagent_type
                .as_deref()
                .is_some_and(|s| self.matches_str(s))
            || req
                .raw
                .error
                .as_deref()
                .is_some_and(|s| self.matches_str(s))
            || req
                .git_branch
                .as_deref()
                .is_some_and(|s| self.matches_str(s))
    }
}

/// Pre-compiled filter matcher avoiding repeated query trimming and Unicode lowercasing across
/// slice scans while running pure-ASCII searches with zero heap allocations.
pub struct PreparedFilter<'a> {
    filter: &'a FilterState,
    search: PreparedSearch<'a>,
}

impl PreparedFilter<'_> {
    /// Evaluates all non-time-window filters against `req`.
    pub fn matches_without_time(&self, req: &RequestRecord) -> bool {
        let f = self.filter;
        if let Some(h) = f.harness
            && req.raw.harness != h
        {
            return false;
        }
        if let Some(sub) = f.sub_source
            && req.raw.sub_source != sub
        {
            return false;
        }
        if !f.scope.matches(req) {
            return false;
        }
        if let Some(model) = &f.model
            && !req.raw.requested_model.eq_ignore_ascii_case(model)
        {
            return false;
        }
        if let Some(resp) = &f.response_model {
            match &req.raw.response_model {
                Some(actual) if actual.eq_ignore_ascii_case(resp) => {}
                _ => return false,
            }
        }
        if let Some(project) = &f.project
            && req.project_label.as_ref() != project.as_str()
        {
            return false;
        }
        if let Some(conv) = &f.conversation_id {
            let matches_conv = req.raw.conversation_id.as_ref() == conv.as_str()
                || req.raw.cascade_id.as_deref() == Some(conv.as_str())
                || req.raw.parent_cascade_id.as_deref() == Some(conv.as_str())
                || req.raw.root_cascade_id.as_deref() == Some(conv.as_str());
            if !matches_conv {
                return false;
            }
        }
        self.search.matches_record(req)
    }

    /// Evaluates only the time-window filter (`time_slice` or `time_range`) against `req`.
    #[inline]
    pub fn matches_time<Tz: TimeZone>(&self, req: &RequestRecord, now: &DateTime<Tz>) -> bool {
        if let Some(slice) = &self.filter.time_slice {
            slice.matches(req.raw.timestamp_ms)
        } else {
            self.filter
                .time_range
                .matches(req.raw.timestamp_ms, req.local_date, now)
        }
    }

    /// Evaluates all active filters including time range & drill-down slice.
    #[inline]
    pub fn matches<Tz: TimeZone>(&self, req: &RequestRecord, now: &DateTime<Tz>) -> bool {
        self.matches_time(req, now) && self.matches_without_time(req)
    }
}

impl FilterState {
    /// Pre-compiles search query state once prior to scanning a slice of requests.
    pub fn prepare(&self) -> PreparedFilter<'_> {
        let trimmed = self.search_query.trim();
        let search = if trimmed.is_empty() {
            PreparedSearch::Empty
        } else if trimmed.is_ascii() {
            PreparedSearch::Ascii(trimmed.as_bytes())
        } else {
            PreparedSearch::Unicode(trimmed.to_lowercase())
        };
        PreparedFilter {
            filter: self,
            search,
        }
    }

    pub fn has_non_time_filters(&self) -> bool {
        self.harness.is_some()
            || self.sub_source.is_some()
            || self.time_slice.is_some()
            || self.scope != ScopeFilter::All
            || self.model.is_some()
            || self.response_model.is_some()
            || self.project.is_some()
            || self.conversation_id.is_some()
            || !self.search_query.trim().is_empty()
    }

    pub fn reset_non_time_filters(&mut self) {
        self.harness = None;
        self.sub_source = None;
        self.time_slice = None;
        self.scope = ScopeFilter::All;
        self.model = None;
        self.response_model = None;
        self.project = None;
        self.conversation_id = None;
        self.search_query.clear();
    }

    pub fn reset_all(&mut self) {
        self.reset_non_time_filters();
        self.time_range = TimeRangePreset::All;
    }

    /// Evaluates whether a request matches all non-time-window filters (used to distinguish empty-time-range vs no-filter-matches).
    pub fn matches_without_time<Tz: TimeZone>(
        &self,
        req: &RequestRecord,
        _now: &DateTime<Tz>,
    ) -> bool {
        self.prepare().matches_without_time(req)
    }

    /// Evaluates whether a request matches all active filters including time range & drill-down slice.
    pub fn matches<Tz: TimeZone>(&self, req: &RequestRecord, now: &DateTime<Tz>) -> bool {
        self.prepare().matches(req, now)
    }
}

/// Sortable columns for Tab 2 (`请求追踪`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortColumn {
    #[default]
    Timestamp,
    SessionProject,
    Model,
    Status,
    SpeedTtft,
    UncachedInput,
    CacheRead,
    CacheHitRate,
    OutputTokens,
    EstimatedCost,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

impl SortDirection {
    pub fn flipped(self) -> Self {
        match self {
            SortDirection::Asc => SortDirection::Desc,
            SortDirection::Desc => SortDirection::Asc,
        }
    }
}

/// Active sort state for the virtualized trace list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SortState {
    pub column: SortColumn,
    pub direction: SortDirection,
}

impl SortState {
    pub fn compare(&self, a: &RequestRecord, b: &RequestRecord) -> std::cmp::Ordering {
        let ord = match self.column {
            SortColumn::Timestamp => a.raw.timestamp_ms.cmp(&b.raw.timestamp_ms),
            SortColumn::SessionProject => a
                .session_title
                .cmp(&b.session_title)
                .then_with(|| a.project_label.cmp(&b.project_label)),
            SortColumn::Model => a.raw.requested_model.cmp(&b.raw.requested_model),
            SortColumn::Status => {
                (a.raw.status as u8, a.raw.retries).cmp(&(b.raw.status as u8, b.raw.retries))
            }
            SortColumn::SpeedTtft => a
                .speed
                .display_tps
                .unwrap_or(-1.0)
                .total_cmp(&b.speed.display_tps.unwrap_or(-1.0)),
            SortColumn::UncachedInput => a
                .raw
                .tokens
                .uncached_input
                .cmp(&b.raw.tokens.uncached_input),
            SortColumn::CacheRead => a.raw.tokens.cache_read.cmp(&b.raw.tokens.cache_read),
            SortColumn::CacheHitRate => a
                .cache_hit_rate
                .unwrap_or(-1.0)
                .total_cmp(&b.cache_hit_rate.unwrap_or(-1.0)),
            SortColumn::OutputTokens => a.raw.tokens.output_tokens.cmp(&b.raw.tokens.output_tokens),
            SortColumn::EstimatedCost => a
                .estimated_cost_usd
                .unwrap_or(-1.0)
                .total_cmp(&b.estimated_cost_usd.unwrap_or(-1.0)),
        };

        let ord = ord
            .then_with(|| a.raw.timestamp_ms.cmp(&b.raw.timestamp_ms))
            .then_with(|| a.raw.event_id.cmp(&b.raw.event_id));

        match self.direction {
            SortDirection::Asc => ord,
            SortDirection::Desc => ord.reverse(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn local_wall_clock_midnight_places_late_evening_utc_into_local_today() {
        // Host timezone UTC+08:00
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        // Now is 2026-05-10 12:00:00 +08:00
        let now = tz.with_ymd_and_hms(2026, 5, 10, 12, 0, 0).unwrap();
        // Request at 2026-05-10 01:30:00 +08:00 (which is 2026-05-09 17:30:00Z!)
        let req_dt = tz.with_ymd_and_hms(2026, 5, 10, 1, 30, 0).unwrap();
        let ts_ms = req_dt.timestamp_millis();
        let local_date = req_dt.date_naive();

        assert!(TimeRangePreset::Today.matches(ts_ms, local_date, &now));
        assert!(!TimeRangePreset::Yesterday.matches(ts_ms, local_date, &now));
        assert!(TimeRangePreset::Last24h.matches(ts_ms, local_date, &now));
        assert!(TimeRangePreset::Last7d.matches(ts_ms, local_date, &now));
        assert!(TimeRangePreset::Last30d.matches(ts_ms, local_date, &now));
        assert!(TimeRangePreset::All.matches(ts_ms, local_date, &now));
    }

    #[test]
    fn ascii_and_unicode_search_matching_handle_case_and_cjk_equivalently() {
        assert!(contains_ascii_case_insensitive(
            "Gemini Neon (XHigh)",
            b"neon"
        ));
        assert!(contains_ascii_case_insensitive(
            "中文前缀-Gemini-4",
            b"GEMINI"
        ));
        assert!(!contains_ascii_case_insensitive("Gemini Carbon", b"neon"));
        assert!(contains_ascii_case_insensitive("anything", b""));
        assert!(!contains_ascii_case_insensitive("ab", b"abc"));

        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 5, 10, 12, 0, 0).unwrap();
        let req = crate::model::RequestRecord {
            id: 0,
            raw: std::sync::Arc::new(crate::model::RawRequestRecord {
                event_id: std::sync::Arc::from("ev-1"),
                harness: HarnessId::GoogleAntigravity,
                sub_source: SubSource::Desktop,
                conversation_id: std::sync::Arc::from("conv-alpha"),
                execution_id: None,
                provider_request_id: None,
                provider_response_id: None,
                gen_index: 0,
                timestamp_ms: now.timestamp_millis(),
                scope: RequestScope::Primary,
                subagent_type: Some(std::sync::Arc::from("ResearchAgent")),
                cascade_id: None,
                parent_cascade_id: None,
                root_cascade_id: None,
                fork_source_cascade_id: None,
                requested_model: std::sync::Arc::from("Gemini Neon (XHigh)"),
                model_enum: None,
                response_model: Some(std::sync::Arc::from("gemini-4-neon-control")),
                response_model_full: None,
                api_provider: None,
                service_tier: None,
                tokens: crate::model::NormalizedTokenUsage::default(),
                timing: crate::model::TimingMetrics::default(),
                context_window: None,
                status: crate::model::RequestStatus::Error,
                retries: 0,
                error: Some(Box::from("HTTP 429 RateLimit Café")),
                retry_errors: vec![],
                step_indices: vec![],
                source_path: std::sync::Arc::from("conv.db"),
                from_fallback: false,
            }),
            session_title: std::sync::Arc::from("优化 Token 内存占用"),
            workspace_path: None,
            project_label: std::sync::Arc::from("work/token-trace"),
            git_branch: Some(std::sync::Arc::from("feat/MemOpt")),
            model_family: std::sync::Arc::from("Gemini Neon"),
            model_effort: Some(std::sync::Arc::from("XHigh")),
            local_date: now.date_naive(),
            local_hour: 12,
            cache_hit_rate: None,
            cache_anomaly: None,
            speed: crate::model::RequestSpeedMetrics::default(),
            routing_status: crate::model::RoutingStatus::Matched,
            model_switched: false,
            previous_model: None,
            estimated_cost_usd: None,
            estimated_cache_savings_usd: None,
        };

        // Pure ASCII matches across title, project, model, response_model, conv_id, subagent, error, git_branch
        for q in [
            "TOKEN",
            "token-trace",
            "NEON (xhigh)",
            "neon-control",
            "CONV-ALPHA",
            "researchagent",
            "ratelimit",
            "FEAT/memopt",
        ] {
            let f = FilterState {
                time_range: TimeRangePreset::All,
                search_query: q.to_string(),
                ..Default::default()
            };
            assert!(f.matches(&req, &now), "expected ASCII query {q:?} to match");
        }

        // Non-ASCII CJK and Unicode case-folding fallback
        for q in ["内存占用", "优化 token", "café", "CAFÉ"] {
            let f = FilterState {
                time_range: TimeRangePreset::All,
                search_query: q.to_string(),
                ..Default::default()
            };
            assert!(
                f.matches(&req, &now),
                "expected Unicode query {q:?} to match"
            );
        }

        let miss = FilterState {
            time_range: TimeRangePreset::All,
            search_query: "不存在的关键词".to_string(),
            ..Default::default()
        };
        assert!(!miss.matches(&req, &now));
    }
}
