use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::model::RequestRecord;

/// Serializable flat export structure for JSON exports preserving exact raw values.
#[derive(Debug, Serialize)]
pub struct ExportedRequestRow<'a> {
    pub event_id: &'a str,
    pub timestamp_ms: i64,
    pub timestamp_iso: String,
    pub harness: &'a str,
    pub sub_source: &'a str,
    pub conversation_id: &'a str,
    pub session_title: &'a str,
    pub scope: &'a str,
    pub subagent_type: Option<&'a str>,
    pub parent_cascade_id: Option<&'a str>,
    pub requested_model: &'a str,
    pub response_model: Option<&'a str>,
    pub routing_status: &'a str,
    pub model_switched: bool,
    pub status: &'a str,
    pub retries: u32,
    pub uncached_input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub total_input_tokens: u64,
    pub thinking_tokens: u64,
    pub visible_output_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_rate: Option<f64>,
    pub cache_anomaly: Option<&'a str>,
    pub ttft_ms: Option<u64>,
    pub streaming_ms: Option<u64>,
    pub total_duration_ms: Option<u64>,
    pub stream_tps: Option<f64>,
    pub whole_tps: Option<f64>,
    pub display_tps: Option<f64>,
    pub buffered_tail: bool,
    pub estimated_cost_usd: Option<f64>,
    pub estimated_cache_savings_usd: Option<f64>,
    pub project_label: &'a str,
    pub workspace_path: Option<&'a str>,
    pub git_branch: Option<&'a str>,
    pub source_path: &'a str,
    pub error: Option<&'a str>,
}

fn to_export_row(r: &RequestRecord) -> ExportedRequestRow<'_> {
    let timestamp_iso = DateTime::<Utc>::from_timestamp_millis(r.raw.timestamp_ms)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default();
    ExportedRequestRow {
        event_id: &r.raw.event_id,
        timestamp_ms: r.raw.timestamp_ms,
        timestamp_iso,
        harness: r.raw.harness.display_name(),
        sub_source: r.raw.sub_source.display_name(),
        conversation_id: &r.raw.conversation_id,
        session_title: &r.session_title,
        scope: r.raw.scope.display_name_zh(),
        subagent_type: r.raw.subagent_type.as_deref(),
        parent_cascade_id: r.raw.parent_cascade_id.as_deref(),
        requested_model: &r.raw.requested_model,
        response_model: r.raw.response_model.as_deref(),
        routing_status: r.routing_status.display_name_zh(),
        model_switched: r.model_switched,
        status: r.raw.status.display_name_zh(),
        retries: r.raw.retries,
        uncached_input_tokens: r.raw.tokens.uncached_input,
        cache_read_tokens: r.raw.tokens.cache_read,
        cache_write_tokens: r.raw.tokens.cache_write,
        total_input_tokens: r.raw.tokens.total_input(),
        thinking_tokens: r.raw.tokens.thinking_tokens,
        visible_output_tokens: r.raw.tokens.visible_output_tokens,
        output_tokens: r.raw.tokens.output_tokens,
        total_tokens: r.raw.tokens.total_tokens(),
        cache_hit_rate: r.cache_hit_rate,
        cache_anomaly: r.cache_anomaly.as_ref().map(|a| a.kind.display_name_zh()),
        ttft_ms: r.raw.timing.ttft_ms,
        streaming_ms: r.raw.timing.streaming_ms,
        total_duration_ms: r.raw.timing.effective_duration_ms(),
        stream_tps: r.speed.stream_tps,
        whole_tps: r.speed.whole_tps,
        display_tps: r.speed.display_tps,
        buffered_tail: r.speed.buffered_tail,
        estimated_cost_usd: r.estimated_cost_usd,
        estimated_cache_savings_usd: r.estimated_cache_savings_usd,
        project_label: &r.project_label,
        workspace_path: r.workspace_path.as_deref(),
        git_branch: r.git_branch.as_deref(),
        source_path: &r.raw.source_path,
        error: r.raw.error.as_deref(),
    }
}

/// Serializes the provided filtered & sorted request records to UTF-8 RFC 4180 CSV.
pub fn export_requests_csv(records: &[&RequestRecord]) -> String {
    let mut out = String::with_capacity(records.len() * 256 + 512);
    out.push_str(
        "event_id,timestamp_ms,timestamp_iso,harness,sub_source,conversation_id,session_title,scope,\
subagent_type,parent_cascade_id,requested_model,response_model,routing_status,model_switched,\
status,retries,uncached_input_tokens,cache_read_tokens,cache_write_tokens,total_input_tokens,\
thinking_tokens,visible_output_tokens,output_tokens,total_tokens,cache_hit_rate,cache_anomaly,\
ttft_ms,streaming_ms,total_duration_ms,stream_tps,whole_tps,display_tps,buffered_tail,\
estimated_cost_usd,estimated_cache_savings_usd,project_label,workspace_path,git_branch,source_path,error\n",
    );

    for &r in records {
        let row = to_export_row(r);
        let fields: [String; 40] = [
            csv_escape(row.event_id),
            row.timestamp_ms.to_string(),
            csv_escape(&row.timestamp_iso),
            csv_escape(row.harness),
            csv_escape(row.sub_source),
            csv_escape(row.conversation_id),
            csv_escape(row.session_title),
            csv_escape(row.scope),
            csv_escape(row.subagent_type.unwrap_or("")),
            csv_escape(row.parent_cascade_id.unwrap_or("")),
            csv_escape(row.requested_model),
            csv_escape(row.response_model.unwrap_or("")),
            csv_escape(row.routing_status),
            row.model_switched.to_string(),
            csv_escape(row.status),
            row.retries.to_string(),
            row.uncached_input_tokens.to_string(),
            row.cache_read_tokens.to_string(),
            row.cache_write_tokens.to_string(),
            row.total_input_tokens.to_string(),
            row.thinking_tokens.to_string(),
            row.visible_output_tokens.to_string(),
            row.output_tokens.to_string(),
            row.total_tokens.to_string(),
            opt_f64(row.cache_hit_rate),
            csv_escape(row.cache_anomaly.unwrap_or("")),
            opt_u64(row.ttft_ms),
            opt_u64(row.streaming_ms),
            opt_u64(row.total_duration_ms),
            opt_f64(row.stream_tps),
            opt_f64(row.whole_tps),
            opt_f64(row.display_tps),
            row.buffered_tail.to_string(),
            opt_f64(row.estimated_cost_usd),
            opt_f64(row.estimated_cache_savings_usd),
            csv_escape(row.project_label),
            csv_escape(row.workspace_path.unwrap_or("")),
            csv_escape(row.git_branch.unwrap_or("")),
            csv_escape(row.source_path),
            csv_escape(row.error.unwrap_or("")),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }

    out
}

/// Serializes the provided filtered & sorted request records to pretty UTF-8 JSON.
pub fn export_requests_json(records: &[&RequestRecord]) -> Result<String, serde_json::Error> {
    let rows: Vec<ExportedRequestRow<'_>> = records.iter().map(|r| to_export_row(r)).collect();
    serde_json::to_string_pretty(&rows)
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for ch in s.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        s.to_string()
    }
}

fn opt_u64(v: Option<u64>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

fn opt_f64(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite())
        .map(|x| format!("{x:.6}"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::HarnessId;
    use crate::model::{
        NormalizedTokenUsage, RawRequestRecord, RequestScope, RequestStatus, SubSource,
        TimingMetrics,
    };
    use crate::snapshot::{ScanStats, build_snapshot};
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    #[test]
    fn csv_and_json_export_escape_quotes_and_preserve_raw_numbers() {
        let raw = Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-csv-1"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-1"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 0,
            timestamp_ms: 1_778_400_000_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: None,
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: None,
            response_model: Some(Arc::from("gemini-4-neon-control")),
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1234, 5678, 0, 900, 500, 400, true),
            timing: TimingMetrics {
                ttft_ms: Some(450),
                streaming_ms: Some(3200),
                total_duration_ms: Some(3650),
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: Some(Box::from("err, with \"quotes\"")),
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from(r"C:\data\a.db"),
            from_fallback: false,
        });
        let snap = build_snapshot(
            vec![raw],
            HashMap::new(),
            &HashSet::new(),
            ScanStats::default(),
            vec![],
        );
        let refs: Vec<&RequestRecord> = snap.requests.iter().collect();

        let csv = export_requests_csv(&refs);
        assert!(csv.contains("event_id,timestamp_ms,timestamp_iso"));
        assert!(csv.contains("1234,5678,0,6912,500,400,900,7812"));
        assert!(csv.contains("\"err, with \"\"quotes\"\"\""));

        let json = export_requests_json(&refs).expect("json");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        assert_eq!(parsed[0]["total_tokens"], 7812);
    }
}
