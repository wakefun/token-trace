//! Core canonical multi-harness domain types, analytics engine, filtering, and export serializers.

pub mod analytics;
pub mod catalog;
pub mod export;
pub mod filter;
pub mod format;
pub mod model;
pub mod models_norm;
pub mod pricing;
pub mod snapshot;

pub use analytics::{
    ThroughputSummary, TtftSummary, annotate_conversation_sequences,
    compute_aggregate_cache_hit_rate, compute_aggregate_throughput, compute_aggregate_ttft,
    compute_cache_hit_rate, compute_request_speed,
};
pub use catalog::{
    HARNESS_CATALOG, HarnessCategory, HarnessDescriptor, HarnessId, ImplementationStatus,
    ProviderCapabilities, active_harnesses, harness_catalog, harnesses_by_category,
};
pub use export::{ExportedRequestRow, export_requests_csv, export_requests_json};
pub use filter::{
    FilterState, ScopeFilter, SortColumn, SortDirection, SortState, TimeRangePreset,
    TimeSliceFilter,
};
pub use format::{
    UnitMode, format_cache_hit_rate, format_comma_u64, format_compact_count, format_duration_ms,
    format_tps, format_usd,
};
pub use model::{
    CacheAnomaly, CacheAnomalyKind, ContextCategoryUsage, ContextWindowUsage, NormalizedTokenUsage,
    RawRequestRecord, RequestRecord, RequestScope, RequestSpeedMetrics, RequestStatus,
    RoutingStatus, SessionMetadata, SpeedMode, SubSource, TimingMetrics,
};
pub use models_norm::{
    ModelIdentity, RoutingModelIdentity, canonical_model_token, canonicalize_model_string,
    classify_routing, classify_routing_with_enum, normalize_model_name, parse_model_identity,
    resolve_model_enum, routing_model_identity,
};
pub use pricing::{CostEstimate, ModelPricingRate, estimate_cost, lookup_pricing};
pub use snapshot::{
    AnalyticsSnapshot, HarnessStatsSummary, HealthSliceStatus, HeatmapCell, KpiSparklines,
    ModelBreakdownRow, ModelHealthRow, ModelHealthSlice, ModelShareRow, ModelVariantRow,
    OverviewAggregates, ProjectUsageRow, ScanStats, TokenComposition, TrendBucket, ViewSlice,
    build_snapshot, build_snapshot_with_tz, evaluate_view_slice, evaluate_view_slice_with_tz,
    slice_time_bounds,
};
