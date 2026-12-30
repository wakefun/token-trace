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

impl FilterState {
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
        if let Some(h) = self.harness
            && req.raw.harness != h
        {
            return false;
        }
        if let Some(sub) = self.sub_source
            && req.raw.sub_source != sub
        {
            return false;
        }
        if !self.scope.matches(req) {
            return false;
        }
        if let Some(model) = &self.model
            && !req.raw.requested_model.eq_ignore_ascii_case(model)
        {
            return false;
        }
        if let Some(resp) = &self.response_model {
            match &req.raw.response_model {
                Some(actual) if actual.eq_ignore_ascii_case(resp) => {}
                _ => return false,
            }
        }
        if let Some(project) = &self.project
            && req.project_label != *project
        {
            return false;
        }
        if let Some(conv) = &self.conversation_id {
            let matches_conv = req.raw.conversation_id == *conv
                || req.raw.cascade_id.as_deref() == Some(conv.as_str())
                || req.raw.parent_cascade_id.as_deref() == Some(conv.as_str())
                || req.raw.root_cascade_id.as_deref() == Some(conv.as_str());
            if !matches_conv {
                return false;
            }
        }
        let query = self.search_query.trim();
        if !query.is_empty() {
            let q = query.to_ascii_lowercase();
            let hay_match = req.session_title.to_ascii_lowercase().contains(&q)
                || req.project_label.to_ascii_lowercase().contains(&q)
                || req.raw.requested_model.to_ascii_lowercase().contains(&q)
                || req
                    .raw
                    .response_model
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                || req.raw.conversation_id.to_ascii_lowercase().contains(&q)
                || req
                    .raw
                    .subagent_type
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                || req
                    .raw
                    .error
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                || req
                    .git_branch
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q));
            if !hay_match {
                return false;
            }
        }
        true
    }

    /// Evaluates whether a request matches all active filters including time range & drill-down slice.
    pub fn matches<Tz: TimeZone>(&self, req: &RequestRecord, now: &DateTime<Tz>) -> bool {
        if let Some(slice) = &self.time_slice {
            if !slice.matches(req.raw.timestamp_ms) {
                return false;
            }
        } else if !self
            .time_range
            .matches(req.raw.timestamp_ms, req.local_date, now)
        {
            return false;
        }
        self.matches_without_time(req, now)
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
}
