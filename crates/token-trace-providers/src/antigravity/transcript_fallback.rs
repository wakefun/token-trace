use std::ops::ControlFlow;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::Value;
use token_trace_core::{
    HarnessId, NormalizedTokenUsage, RawRequestRecord, RequestScope, RequestStatus, TimingMetrics,
    normalize_model_name,
};

use crate::antigravity::sqlite_parse::is_valid_timestamp_ms;
use crate::antigravity::summary_parse::clean_title;
use crate::jsonl::scan_jsonl_file;
use crate::provider::{DiscoveredSource, SourceParseOutput};

/// Parses `brain/<uuid>/.system_generated/logs/transcript.jsonl` strictly under fallback rules:
///
/// - NEVER reads `transcript_full.jsonl`.
/// - When `db_exists == true`: extracts ONLY the first `USER_INPUT` title (halting immediately)
///   and emits ZERO `RawRequestRecord`s to guarantee zero double-counting with `.db`.
/// - When `db_exists == false`: extracts fallback request usage entries plus the first `USER_INPUT` title.
pub fn parse_transcript_fallback(source: &DiscoveredSource, db_exists: bool) -> SourceParseOutput {
    let mut out = SourceParseOutput::default();
    let Some(conv_id) = source.conversation_id.clone() else {
        return out;
    };

    // Defensive guard: never touch `transcript_full.jsonl` even if passed directly
    if source
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("transcript_full.jsonl"))
    {
        return out;
    }

    let now_ms = Utc::now().timestamp_millis();
    let file_mtime_ms = source.fingerprint.mtime_ns / 1_000_000;
    let mut lines_seen = 0usize;
    let mut found_title = false;
    let mut fallback_idx = 0u32;

    let res = scan_jsonl_file(&source.path, |val| {
        lines_seen += 1;

        if !found_title && let Some(title) = extract_user_input_title(&val) {
            out.fallback_titles.insert(conv_id.clone(), title);
            found_title = true;
            if db_exists {
                return ControlFlow::Break(());
            }
        }

        if db_exists {
            // Do not read large files when DB exists and initial lines had no USER_INPUT
            if lines_seen >= 64 {
                return ControlFlow::Break(());
            }
            return ControlFlow::Continue(());
        }

        // DB is absent/unreadable: extract fallback telemetry record if this JSON line carries token usage
        if let Some(req) =
            extract_fallback_request(&val, &conv_id, source, fallback_idx, file_mtime_ms, now_ms)
        {
            fallback_idx += 1;
            out.requests.push(Arc::new(req));
        }

        ControlFlow::Continue(())
    });

    if let Err(err) = res {
        out.diagnostics.push(format!(
            "Failed reading fallback transcript {}: {err}",
            source.canonical_path
        ));
    }

    out
}

fn extract_user_input_title(val: &Value) -> Option<String> {
    let step_type = val
        .get("type")
        .or_else(|| val.get("stepType"))
        .or_else(|| val.get("step_type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let role = val.get("role").and_then(Value::as_str).unwrap_or("");

    let is_user = step_type.eq_ignore_ascii_case("USER_INPUT")
        || step_type.eq_ignore_ascii_case("CORTEX_STEP_TYPE_USER_INPUT")
        || role.eq_ignore_ascii_case("user");
    if !is_user {
        return None;
    }

    // Try common Antigravity transcript shapes: `userInput.items[].text`, `user_input.text`, `text`, `content`, `message`
    let direct = val
        .get("text")
        .or_else(|| val.get("content"))
        .or_else(|| val.get("message"))
        .or_else(|| val.pointer("/userInput/text"))
        .or_else(|| val.pointer("/user_input/text"))
        .and_then(Value::as_str);

    if let Some(s) = direct {
        let cleaned = clean_title(s);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }

    for items_ptr in ["/userInput/items", "/user_input/items", "/items"] {
        if let Some(arr) = val.pointer(items_ptr).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.get("text").and_then(Value::as_str) {
                    let cleaned = clean_title(s);
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                }
            }
        }
    }

    None
}

fn extract_fallback_request(
    val: &Value,
    conv_id: &str,
    source: &DiscoveredSource,
    gen_index: u32,
    file_mtime_ms: i64,
    now_ms: i64,
) -> Option<RawRequestRecord> {
    let usage = val
        .get("usage")
        .or_else(|| val.get("modelUsage"))
        .or_else(|| val.get("tokenUsage"))
        .or_else(|| val.pointer("/metadata/usage"))?;

    let uncached_input = get_u64(
        usage,
        &[
            "inputTokens",
            "input_tokens",
            "promptTokens",
            "prompt_tokens",
        ],
    )
    .unwrap_or(0);
    let output_tokens = get_u64(
        usage,
        &[
            "outputTokens",
            "output_tokens",
            "completionTokens",
            "completion_tokens",
        ],
    )
    .unwrap_or(0);
    let thinking_tokens = get_u64(
        usage,
        &["thinkingTokens", "thinking_tokens", "reasoningTokens"],
    )
    .unwrap_or(0);
    let response_tokens = get_u64(usage, &["responseTokens", "response_tokens"]).unwrap_or(0);
    let cache_read_opt = get_u64(
        usage,
        &["cacheReadTokens", "cache_read_tokens", "cachedInputTokens"],
    );
    let cache_write = get_u64(usage, &["cacheWriteTokens", "cache_write_tokens"]).unwrap_or(0);

    let cache_metrics_known = cache_read_opt.is_some();
    let tokens = NormalizedTokenUsage::from_raw(
        uncached_input,
        cache_read_opt.unwrap_or(0),
        cache_write,
        output_tokens,
        thinking_tokens,
        response_tokens,
        cache_metrics_known,
    );
    if tokens.total_tokens() == 0 {
        return None;
    }

    let raw_model = val
        .get("model")
        .or_else(|| val.get("modelName"))
        .or_else(|| usage.get("model"))
        .and_then(Value::as_str);
    let response_model = val
        .get("responseModel")
        .or_else(|| val.get("response_model"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let requested_model = normalize_model_name(raw_model, None, response_model.as_deref());

    let timestamp_ms = parse_json_timestamp_ms(val)
        .filter(|&t| is_valid_timestamp_ms(t, now_ms))
        .or_else(|| is_valid_timestamp_ms(file_mtime_ms, now_ms).then_some(file_mtime_ms))
        .unwrap_or(0);

    let request_id: Option<Arc<str>> = val
        .get("requestId")
        .or_else(|| val.get("request_id"))
        .and_then(Value::as_str)
        .map(Arc::from);
    let response_id: Option<Box<str>> = val
        .get("responseId")
        .or_else(|| val.get("response_id"))
        .and_then(Value::as_str)
        .map(Box::from);

    let event_id: Arc<str> = if let Some(ref rid) = request_id {
        Arc::clone(rid)
    } else if let Some(ref resp) = response_id {
        Arc::from(resp.as_ref())
    } else {
        Arc::from(format!("{conv_id}:jsonl:{gen_index}"))
    };

    let ttft_ms = get_u64(val, &["ttftMs", "ttft_ms"]);
    let streaming_ms = get_u64(val, &["streamingMs", "streaming_ms"]);
    let total_duration_ms = get_u64(val, &["durationMs", "duration_ms"]);

    let error: Option<Box<str>> = val
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Box::from);
    let status = if error.is_some() {
        RequestStatus::Error
    } else {
        RequestStatus::Success
    };

    let conv_id_arc: Arc<str> = Arc::from(conv_id);
    Some(RawRequestRecord {
        event_id,
        harness: HarnessId::GoogleAntigravity,
        sub_source: source.sub_source,
        conversation_id: Arc::clone(&conv_id_arc),
        execution_id: Some(Arc::from("transcript-fallback")),
        provider_request_id: request_id,
        provider_response_id: response_id,
        gen_index,
        timestamp_ms,
        scope: RequestScope::Primary,
        subagent_type: None,
        cascade_id: Some(conv_id_arc),
        parent_cascade_id: None,
        root_cascade_id: None,
        fork_source_cascade_id: None,
        requested_model: Arc::from(requested_model),
        model_enum: None,
        response_model: response_model.map(Arc::from),
        response_model_full: None,
        api_provider: None,
        service_tier: None,
        tokens,
        timing: TimingMetrics {
            ttft_ms,
            streaming_ms,
            total_duration_ms,
        },
        context_window: None,
        status,
        retries: 0,
        error,
        retry_errors: Vec::new(),
        step_indices: Vec::new(),
        source_path: Arc::from(source.canonical_path.as_str()),
        from_fallback: true,
    })
}

fn get_u64(obj: &Value, keys: &[&str]) -> Option<u64> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(s) = v.as_str()
                && let Ok(n) = s.parse::<u64>()
            {
                return Some(n);
            }
        }
    }
    None
}

fn parse_json_timestamp_ms(val: &Value) -> Option<i64> {
    for k in [
        "timestampMs",
        "timestamp_ms",
        "createdAtMs",
        "created_at_ms",
    ] {
        if let Some(n) = val.get(k).and_then(Value::as_i64) {
            return Some(n);
        }
    }
    for k in ["timestamp", "createdAt", "created_at"] {
        if let Some(s) = val.get(k).and_then(Value::as_str)
            && let Ok(dt) = DateTime::parse_from_rfc3339(s)
        {
            return Some(dt.timestamp_millis());
        }
    }
    None
}
