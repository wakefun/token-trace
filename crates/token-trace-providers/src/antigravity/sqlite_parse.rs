use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rusqlite::Connection;
use token_trace_core::{
    HarnessId, NormalizedTokenUsage, RawRequestRecord, RequestScope, RequestStatus,
    SessionMetadata, TimingMetrics, normalize_model_name,
};

use crate::antigravity::proto_parse::{
    DecodedGenMetadata, DecodedStepMetadata, DecodedTrajectoryMetadata, decode_gen_metadata,
    decode_step_metadata, decode_trajectory_metadata_blob, inspect_step_payload,
};
use crate::provider::{DiscoveredSource, SourceParseOutput};
use crate::safe_sqlite::{
    StagingBudget, bounded_blob_sql, open_and_query, table_columns, table_exists,
};

/// Earliest valid timestamp (`2020-01-01T00:00:00Z`) for sentinel filtering.
pub const MIN_VALID_TIMESTAMP_MS: i64 = 1_577_836_800_000;

/// Checks whether an epoch-millisecond timestamp falls in `[2020-01-01, now + 24h]`.
pub fn is_valid_timestamp_ms(ts_ms: i64, now_ms: i64) -> bool {
    ts_ms >= MIN_VALID_TIMESTAMP_MS && ts_ms <= now_ms.saturating_add(86_400_000)
}

#[derive(Debug, Default)]
struct RawDbExtraction {
    gen_blobs: Vec<(u32, Vec<u8>)>,
    steps: Vec<RawStepRow>,
    trajectory_blob: Option<Vec<u8>>,
}

#[derive(Debug)]
struct RawStepRow {
    step_index: u32,
    step_type: Option<i64>,
    status: Option<i64>,
    metadata_blob: Option<Vec<u8>>,
    payload_blob: Option<Vec<u8>>,
}

/// Parses one authoritative `conversations/<uuid>.db` file via zero-intrusion `safe_sqlite`.
pub fn parse_conversation_db(
    source: &DiscoveredSource,
    staging_budget: Option<&StagingBudget>,
) -> SourceParseOutput {
    let mut output = SourceParseOutput::default();
    let conv_id = source
        .conversation_id
        .clone()
        .unwrap_or_else(|| "unknown".to_string());

    let query_result = open_and_query(&source.path, staging_budget, extract_db_rows);
    let extracted = match query_result {
        Ok(res) => {
            output.was_staged = res.was_staged;
            res.value
        }
        Err(err) => {
            output.failed_db_conversations.push(conv_id.clone());
            output.diagnostics.push(format!(
                "Failed reading Antigravity DB {}: {err}",
                source.canonical_path
            ));
            // Fallback immediately to `<root>/brain/<uuid>/.system_generated/logs/transcript.jsonl`
            // when an existing `.db` fails SQLite query execution or exceeds active-WAL caps.
            let fallback_path = source
                .root_path
                .join("brain")
                .join(&conv_id)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            if fallback_path.is_file() {
                let (size, mtime_ns) =
                    crate::safe_fs::file_size_and_mtime_ns(&fallback_path).unwrap_or((0, 0));
                let fb_source = DiscoveredSource {
                    harness: source.harness,
                    sub_source: source.sub_source,
                    kind: crate::provider::SourceKind::FallbackTranscript { db_exists: false },
                    conversation_id: Some(conv_id),
                    canonical_path: fallback_path.to_string_lossy().into_owned(),
                    path: fallback_path,
                    root_path: source.root_path.clone(),
                    fingerprint: crate::provider::SourceFingerprint {
                        size,
                        mtime_ns,
                        ..Default::default()
                    },
                };
                let fb_out = crate::antigravity::transcript_fallback::parse_transcript_fallback(
                    &fb_source, false,
                );
                output.requests.extend(fb_out.requests);
                output.fallback_titles.extend(fb_out.fallback_titles);
                output.diagnostics.extend(fb_out.diagnostics);
            }
            return output;
        }
    };

    let now_ms = Utc::now().timestamp_millis();
    let file_mtime_ms = source.fingerprint.mtime_ns / 1_000_000;

    // 1. Trajectory metadata (workspace, git root, repo name, git branch, fallback created_ms)
    let traj: DecodedTrajectoryMetadata = extracted
        .trajectory_blob
        .as_deref()
        .map(decode_trajectory_metadata_blob)
        .unwrap_or_default();

    // 2. Decode step metadata for timestamp lookup and collect `step_type == 23` checkpoints
    let mut step_created_ms: HashMap<u32, i64> = HashMap::new();
    let mut checkpoint_candidates: Vec<(u32, Option<i64>, DecodedStepMetadata, bool)> = Vec::new();

    for row in &extracted.steps {
        let mut step_meta = row
            .metadata_blob
            .as_deref()
            .filter(|b| !b.is_empty())
            .map(|b| decode_step_metadata(b, 0));

        let (payload_meta, compaction_marker_30_5) = row
            .payload_blob
            .as_deref()
            .filter(|b| !b.is_empty())
            .map(inspect_step_payload)
            .unwrap_or((None, false));

        if step_meta.is_none() {
            step_meta = payload_meta;
        } else if let (Some(primary), Some(fallback)) = (step_meta.as_mut(), payload_meta) {
            if primary.created_ms.is_none() {
                primary.created_ms = fallback.created_ms;
            }
            if primary.started_ms.is_none() {
                primary.started_ms = fallback.started_ms;
            }
            if primary.finished_ms.is_none() {
                primary.finished_ms = fallback.finished_ms;
            }
            if primary.completed_ms.is_none() {
                primary.completed_ms = fallback.completed_ms;
            }
            if primary.checkpoint_usage.is_none() {
                primary.checkpoint_usage = fallback.checkpoint_usage;
            }
            if primary.checkpoint_request_id.is_none() {
                primary.checkpoint_request_id = fallback.checkpoint_request_id;
            }
        }

        if let Some(meta) = step_meta {
            if let Some(created) = meta.created_ms
                && is_valid_timestamp_ms(created, now_ms)
            {
                step_created_ms.insert(row.step_index, created);
            }
            if row.step_type == Some(23) {
                checkpoint_candidates.push((
                    row.step_index,
                    row.status,
                    meta,
                    compaction_marker_30_5,
                ));
            }
        }
    }

    // 3. Decode `gen_metadata` records (authoritative LLM generations)
    let mut covered_step_indices: HashSet<u32> = HashSet::new();
    let mut covered_request_ids: HashSet<String> = HashSet::new();
    let mut step_to_model: Vec<(u32, String)> = Vec::new();
    let mut session_parent_id: Option<String> = None;
    let mut session_root_id: Option<String> = None;
    let mut session_fork_source: Option<String> = None;
    let mut session_subagent_type: Option<String> = None;
    let mut min_req_ts: Option<i64> = None;
    let mut max_req_ts: Option<i64> = None;

    for (gen_idx, blob) in &extracted.gen_blobs {
        let dec: DecodedGenMetadata = decode_gen_metadata(blob);

        // Skip rows with neither usage nor error nor model metadata
        let has_tokens = dec
            .usage
            .as_ref()
            .is_some_and(|u| u.to_normalized().total_tokens() > 0);
        let has_error = dec.error.is_some() || !dec.retry_errors.is_empty();
        if !has_tokens && !has_error && dec.model_name.is_none() && dec.model_enum.is_none() {
            continue;
        }

        for &si in &dec.step_indices {
            covered_step_indices.insert(si);
        }

        let timestamp_ms = resolve_request_timestamp(
            &dec.step_indices,
            &step_created_ms,
            dec.fallback_timestamp_ms,
            traj.created_ms,
            file_mtime_ms,
            now_ms,
        );

        let requested_model = normalize_model_name(
            dec.model_name.as_deref(),
            dec.model_enum,
            dec.response_model.as_deref(),
        );

        if let Some(max_step) = dec.step_indices.iter().copied().max() {
            step_to_model.push((max_step, requested_model.clone()));
        }

        let kv_request_id = dec.kv.get("request_id").cloned();
        let cascade_id = dec.kv.get("cascade_id").cloned();
        let parent_cascade_id = dec.kv.get("parent_cascade_id").cloned();
        let root_cascade_id = dec.kv.get("root_cascade_id").cloned();
        let fork_source_cascade_id = dec.kv.get("fork_source_cascade_id").cloned();
        let subagent_type = dec.kv.get("subagent_type").cloned();

        if session_parent_id.is_none() {
            session_parent_id = parent_cascade_id.clone();
        }
        if session_root_id.is_none() {
            session_root_id = root_cascade_id.clone();
        }
        if session_fork_source.is_none() {
            session_fork_source = fork_source_cascade_id.clone();
        }
        if session_subagent_type.is_none() {
            session_subagent_type = subagent_type.clone();
        }

        let provider_request_id = kv_request_id.or_else(|| {
            dec.usage
                .as_ref()
                .and_then(|u| u.provider_request_id.clone())
        });
        let provider_response_id = dec
            .usage
            .as_ref()
            .and_then(|u| u.provider_response_id.clone());

        if let Some(ref rid) = provider_request_id {
            covered_request_ids.insert(rid.clone());
        }
        if let Some(ref resp_id) = provider_response_id {
            covered_request_ids.insert(resp_id.clone());
        }

        let scope = if subagent_type.is_some()
            || parent_cascade_id
                .as_deref()
                .is_some_and(|p| p != conv_id.as_str())
        {
            RequestScope::Subagent
        } else {
            RequestScope::Primary
        };

        let status = if dec.error.is_some() {
            RequestStatus::Error
        } else {
            RequestStatus::Success
        };

        let tokens = dec
            .usage
            .as_ref()
            .map(super::proto_parse::DecodedModelUsage::to_normalized)
            .unwrap_or(NormalizedTokenUsage {
                cache_metrics_known: false,
                ..Default::default()
            });

        let total_duration_ms = match (dec.ttft_ms, dec.streaming_ms) {
            (Some(t), Some(s)) if t.saturating_add(s) > 0 => Some(t.saturating_add(s)),
            (None, Some(s)) if s > 0 => Some(s),
            (Some(t), None) if t > 0 => Some(t),
            _ => None,
        };

        let event_id = provider_request_id
            .clone()
            .or_else(|| provider_response_id.clone())
            .unwrap_or_else(|| {
                let exec = dec.execution_id.as_deref().unwrap_or("noexec");
                format!("{conv_id}:{exec}:{gen_idx}")
            });

        min_req_ts = Some(min_req_ts.map_or(timestamp_ms, |m| m.min(timestamp_ms)));
        max_req_ts = Some(max_req_ts.map_or(timestamp_ms, |m| m.max(timestamp_ms)));

        output.requests.push(RawRequestRecord {
            event_id,
            harness: HarnessId::GoogleAntigravity,
            sub_source: source.sub_source,
            conversation_id: conv_id.clone(),
            execution_id: dec.execution_id,
            provider_request_id,
            provider_response_id,
            gen_index: *gen_idx,
            timestamp_ms,
            scope,
            subagent_type,
            cascade_id,
            parent_cascade_id,
            root_cascade_id,
            fork_source_cascade_id,
            requested_model,
            model_enum: dec.model_enum,
            response_model: dec.response_model,
            response_model_full: dec.response_model_full,
            api_provider: dec.usage.as_ref().and_then(|u| u.api_provider.clone()),
            service_tier: dec.usage.as_ref().and_then(|u| u.service_tier.clone()),
            tokens,
            timing: TimingMetrics {
                ttft_ms: dec.ttft_ms,
                streaming_ms: dec.streaming_ms,
                total_duration_ms,
            },
            context_window: dec.context_window,
            status,
            retries: dec.retries,
            error: dec.error,
            retry_errors: dec.retry_errors,
            step_indices: dec.step_indices,
            source_path: source.canonical_path.clone(),
            from_fallback: false,
        });
    }

    // 4. Ingest standalone `step_type == 23` (CHECKPOINT / Compaction) calls not covered by `gen_metadata`
    step_to_model.sort_by_key(|(step, _)| *step);
    for (step_idx, step_status, meta, has_compaction_marker) in checkpoint_candidates {
        if covered_step_indices.contains(&step_idx) {
            continue;
        }
        let Some(usage) = meta.checkpoint_usage else {
            continue;
        };
        let tokens = usage.to_normalized();
        if tokens.total_tokens() == 0 {
            continue;
        }
        let confirmed_compaction = has_compaction_marker || step_status == Some(5);
        if !confirmed_compaction {
            continue;
        }

        let cp_req_id = meta
            .checkpoint_request_id
            .or_else(|| usage.provider_request_id.clone())
            .or_else(|| usage.provider_response_id.clone());
        if let Some(ref id) = cp_req_id
            && covered_request_ids.contains(id)
        {
            continue;
        }
        if let Some(ref id) = cp_req_id {
            covered_request_ids.insert(id.clone());
        }

        let timestamp_ms = meta
            .created_ms
            .filter(|&t| is_valid_timestamp_ms(t, now_ms))
            .or_else(|| {
                meta.started_ms
                    .filter(|&t| is_valid_timestamp_ms(t, now_ms))
            })
            .or_else(|| {
                traj.created_ms
                    .filter(|&t| is_valid_timestamp_ms(t, now_ms))
            })
            .or_else(|| is_valid_timestamp_ms(file_mtime_ms, now_ms).then_some(file_mtime_ms))
            .unwrap_or(0);

        let preceding_model = step_to_model
            .iter()
            .rev()
            .find(|(s, _)| *s <= step_idx)
            .map(|(_, m)| m.as_str())
            .or_else(|| step_to_model.first().map(|(_, m)| m.as_str()));

        let requested_model = if usage.model_enum.is_some() {
            normalize_model_name(None, usage.model_enum, preceding_model)
        } else if let Some(prev) = preceding_model {
            prev.to_string()
        } else {
            "Unknown Model".to_string()
        };

        let event_id = cp_req_id
            .clone()
            .unwrap_or_else(|| format!("{conv_id}:checkpoint:{step_idx}"));

        min_req_ts = Some(min_req_ts.map_or(timestamp_ms, |m| m.min(timestamp_ms)));
        max_req_ts = Some(max_req_ts.map_or(timestamp_ms, |m| m.max(timestamp_ms)));

        let comp_start_ms = meta.started_ms.or(meta.created_ms);
        let comp_end_ms = meta.finished_ms.or(meta.completed_ms);
        let comp_duration_ms = match (comp_start_ms, comp_end_ms) {
            (Some(s), Some(e)) if e > s && (e - s) <= 3_600_000 => Some((e - s) as u64),
            _ => None,
        };

        output.requests.push(RawRequestRecord {
            event_id,
            harness: HarnessId::GoogleAntigravity,
            sub_source: source.sub_source,
            conversation_id: conv_id.clone(),
            execution_id: Some(format!("checkpoint-{step_idx}")),
            provider_request_id: cp_req_id,
            provider_response_id: usage.provider_response_id,
            gen_index: step_idx,
            timestamp_ms,
            scope: RequestScope::Compaction,
            subagent_type: None,
            cascade_id: Some(conv_id.clone()),
            parent_cascade_id: session_parent_id.clone(),
            root_cascade_id: session_root_id.clone(),
            fork_source_cascade_id: session_fork_source.clone(),
            requested_model,
            model_enum: usage.model_enum,
            response_model: None,
            response_model_full: None,
            api_provider: usage.api_provider,
            service_tier: usage.service_tier,
            tokens,
            timing: TimingMetrics {
                ttft_ms: None,
                streaming_ms: None,
                total_duration_ms: comp_duration_ms,
            },
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: Vec::new(),
            step_indices: vec![step_idx],
            source_path: source.canonical_path.clone(),
            from_fallback: false,
        });
    }

    // 5. Emit session provenance record
    output.sessions.push(SessionMetadata {
        conversation_id: conv_id,
        harness: Some(HarnessId::GoogleAntigravity),
        sub_source: Some(source.sub_source),
        title: None,
        workspace_path: traj.workspace_path,
        git_root: traj.git_root,
        repo_name: traj.repo_name,
        project_label: None,
        git_branch: traj.git_branch,
        parent_conversation_id: session_parent_id,
        root_conversation_id: session_root_id,
        fork_source_conversation_id: session_fork_source,
        subagent_type: session_subagent_type,
        created_at_ms: traj
            .created_ms
            .filter(|&t| is_valid_timestamp_ms(t, now_ms))
            .or(min_req_ts),
        updated_at_ms: max_req_ts
            .or_else(|| is_valid_timestamp_ms(file_mtime_ms, now_ms).then_some(file_mtime_ms)),
        source_path: source.canonical_path.clone(),
    });

    output
}

fn resolve_request_timestamp(
    step_indices: &[u32],
    step_created_ms: &HashMap<u32, i64>,
    gen_fallback_ms: Option<i64>,
    traj_created_ms: Option<i64>,
    file_mtime_ms: i64,
    now_ms: i64,
) -> i64 {
    // 1. Earliest valid `steps.metadata.1` (`createdMs`) referenced by `stepIndices`
    let earliest_step = step_indices
        .iter()
        .filter_map(|idx| step_created_ms.get(idx).copied())
        .filter(|&ts| is_valid_timestamp_ms(ts, now_ms))
        .min();
    if let Some(ts) = earliest_step {
        return ts;
    }
    // 2. Fallback: `gen_metadata.1.9.4`
    if let Some(ts) = gen_fallback_ms
        && is_valid_timestamp_ms(ts, now_ms)
    {
        return ts;
    }
    // 3. Fallback: `trajectory_metadata_blob.2`
    if let Some(ts) = traj_created_ms
        && is_valid_timestamp_ms(ts, now_ms)
    {
        return ts;
    }
    // 4. Fallback: file `mtime`
    if is_valid_timestamp_ms(file_mtime_ms, now_ms) {
        return file_mtime_ms;
    }
    0
}

fn extract_db_rows(conn: &Connection) -> Result<RawDbExtraction, rusqlite::Error> {
    let mut out = RawDbExtraction::default();

    // Probe schema page readability so corrupt interior pages propagate SQLITE_CORRUPT
    // and trigger fallback transcript ingestion rather than silently returning 0 rows.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })?;

    // 1. `gen_metadata` (dynamic column probing + 16 MiB blob guard)
    if table_exists(conn, "gen_metadata") {
        let cols = table_columns(conn, "gen_metadata");
        let data_col = if cols.contains("data") {
            Some("data")
        } else if cols.contains("blob") {
            Some("blob")
        } else {
            None
        };
        if let Some(col) = data_col {
            let idx_expr = if cols.contains("idx") {
                "idx"
            } else if cols.contains("gen_idx") {
                "gen_idx"
            } else if cols.contains("id") {
                "id"
            } else {
                "rowid"
            };
            let sql = format!(
                "SELECT {idx_expr}, {} FROM gen_metadata ORDER BY {idx_expr} ASC",
                bounded_blob_sql(col)
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([], |r| {
                let idx: i64 = r.get(0).unwrap_or(0);
                let blob: Option<Vec<u8>> = r.get(1)?;
                Ok((idx.max(0) as u32, blob))
            })?;
            for row in rows {
                let (idx, blob) = row?;
                if let Some(blob) = blob
                    && !blob.is_empty()
                {
                    out.gen_blobs.push((idx, blob));
                }
            }
        }
    }

    // 2. `steps` (dynamic column probing + 16 MiB blob guard)
    if table_exists(conn, "steps") {
        let cols = table_columns(conn, "steps");
        let idx_expr = if cols.contains("step_index") {
            "step_index"
        } else if cols.contains("idx") {
            "idx"
        } else if cols.contains("id") {
            "id"
        } else {
            "rowid"
        };
        let type_expr = if cols.contains("step_type") {
            "step_type"
        } else if cols.contains("type") {
            "type"
        } else {
            "NULL"
        };
        let status_expr = if cols.contains("status") {
            "status"
        } else {
            "NULL"
        };
        let meta_expr = if cols.contains("metadata") {
            bounded_blob_sql("metadata")
        } else {
            "NULL".to_string()
        };
        let payload_col = if cols.contains("step_payload") {
            Some("step_payload")
        } else if cols.contains("data") {
            Some("data")
        } else if cols.contains("payload") {
            Some("payload")
        } else {
            None
        };
        let payload_expr = payload_col
            .map(bounded_blob_sql)
            .unwrap_or_else(|| "NULL".to_string());

        let sql = format!(
            "SELECT {idx_expr}, {type_expr}, {status_expr}, {meta_expr}, {payload_expr} FROM steps ORDER BY {idx_expr} ASC"
        );
        if let Ok(mut stmt) = conn.prepare(&sql) {
            let rows = stmt.query_map([], |r| {
                let step_index: i64 = r.get(0).unwrap_or(0);
                let step_type: Option<i64> = r.get(1).ok().flatten();
                let status: Option<i64> = r.get(2).ok().flatten();
                let metadata_blob: Option<Vec<u8>> = r.get(3).ok().flatten();
                let payload_blob: Option<Vec<u8>> = r.get(4).ok().flatten();
                Ok(RawStepRow {
                    step_index: step_index.max(0) as u32,
                    step_type,
                    status,
                    metadata_blob,
                    payload_blob,
                })
            })?;
            for row in rows.flatten() {
                if row.metadata_blob.is_some()
                    || row.payload_blob.is_some()
                    || row.step_type == Some(23)
                {
                    out.steps.push(row);
                }
            }
        }
    }

    // 3. `trajectory_metadata_blob` (`id = 'main'`)
    if table_exists(conn, "trajectory_metadata_blob") {
        let cols = table_columns(conn, "trajectory_metadata_blob");
        let data_col = if cols.contains("data") {
            Some("data")
        } else if cols.contains("blob") {
            Some("blob")
        } else if cols.contains("metadata") {
            Some("metadata")
        } else {
            None
        };
        if let Some(col) = data_col {
            let sql = if cols.contains("id") {
                format!(
                    "SELECT {} FROM trajectory_metadata_blob WHERE id = 'main' LIMIT 1",
                    bounded_blob_sql(col)
                )
            } else {
                format!(
                    "SELECT {} FROM trajectory_metadata_blob LIMIT 1",
                    bounded_blob_sql(col)
                )
            };
            if let Ok(Some(blob)) = conn.query_row(&sql, [], |r| r.get::<_, Option<Vec<u8>>>(0))
                && !blob.is_empty()
            {
                out.trajectory_blob = Some(blob);
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto_wire::encode;
    use crate::provider::{SourceFingerprint, SourceKind};
    use token_trace_core::SubSource;

    #[test]
    fn parses_conversation_db_timestamps_sentinel_fallback_compaction_and_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("conv-001.db");

        // Build test SQLite database matching Antigravity schema
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
                 CREATE TABLE steps (step_index INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER, metadata BLOB, data BLOB);
                 CREATE TABLE trajectory_metadata_blob (id TEXT PRIMARY KEY, data BLOB);",
            )
            .unwrap();

            // Trajectory blob: workspace URI, git root, repo name, branch, created_ms
            let mut repo_msg = Vec::new();
            encode::push_string_field(&mut repo_msg, 1, "token-trace");
            let mut ws_msg = Vec::new();
            encode::push_string_field(&mut ws_msg, 1, "file:///c%3A/workspace/token-trace");
            encode::push_string_field(&mut ws_msg, 2, "file:///c%3A/workspace/token-trace");
            encode::push_bytes_field(&mut ws_msg, 3, &repo_msg);
            encode::push_string_field(&mut ws_msg, 4, "main");
            let mut traj = Vec::new();
            encode::push_bytes_field(&mut traj, 1, &ws_msg);
            encode::push_bytes_field(&mut traj, 2, &encode::encode_timestamp(1_750_000_000, 0));
            conn.execute(
                "INSERT INTO trajectory_metadata_blob (id, data) VALUES ('main', ?1)",
                [&traj],
            )
            .unwrap();

            // Step 1: valid timestamp 1_760_000_100_000
            let mut step1_meta = Vec::new();
            encode::push_bytes_field(
                &mut step1_meta,
                1,
                &encode::encode_timestamp(1_760_000_100, 0),
            );
            conn.execute(
                "INSERT INTO steps VALUES (1, 1, 1, ?1, NULL)",
                [&step1_meta],
            )
            .unwrap();

            // Step 2: sentinel pre-2020 timestamp (1970) -> must be rejected!
            let mut step2_meta = Vec::new();
            encode::push_bytes_field(&mut step2_meta, 1, &encode::encode_timestamp(100, 0));
            conn.execute(
                "INSERT INTO steps VALUES (2, 1, 1, ?1, NULL)",
                [&step2_meta],
            )
            .unwrap();

            // Step 3: standalone compaction step_type == 23, status == 5, usage in metadata.9 + timing (created -> finished)
            let mut cp_usage = Vec::new();
            encode::push_varint_field(&mut cp_usage, 1, 1427); // Gemini Carbon (High)
            encode::push_varint_field(&mut cp_usage, 2, 15_000);
            encode::push_varint_field(&mut cp_usage, 3, 400);
            encode::push_string_field(&mut cp_usage, 11, "cp-resp-1");
            let mut step3_meta = Vec::new();
            encode::push_bytes_field(
                &mut step3_meta,
                1,
                &encode::encode_timestamp(1_760_000_200, 0),
            );
            encode::push_bytes_field(
                &mut step3_meta,
                7,
                &encode::encode_timestamp(1_760_000_204, 500_000_000),
            );
            encode::push_bytes_field(&mut step3_meta, 9, &cp_usage);
            conn.execute(
                "INSERT INTO steps VALUES (3, 23, 5, ?1, NULL)",
                [&step3_meta],
            )
            .unwrap();

            // Gen 0 referencing step 1 (valid step timestamp wins!)
            let mut u0 = Vec::new();
            encode::push_varint_field(&mut u0, 2, 2000);
            encode::push_varint_field(&mut u0, 3, 500);
            encode::push_varint_field(&mut u0, 5, 8000);
            encode::push_string_field(&mut u0, 11, "resp-0");
            let mut chat0 = Vec::new();
            encode::push_bytes_field(&mut chat0, 4, &u0);
            encode::push_string_field(&mut chat0, 21, "Gemini Neon (XHigh)");
            let mut g0 = Vec::new();
            encode::push_bytes_field(&mut g0, 1, &chat0);
            encode::push_varint_field(&mut g0, 2, 1); // unpacked stepIndex 1
            conn.execute("INSERT INTO gen_metadata VALUES (0, ?1)", [&g0])
                .unwrap();

            // Gen 1 referencing step 2 (sentinel 1970!) -> falls back to gen_metadata.1.9.4
            let mut u1 = Vec::new();
            encode::push_varint_field(&mut u1, 2, 3000);
            encode::push_varint_field(&mut u1, 3, 600);
            encode::push_string_field(&mut u1, 11, "resp-1");
            let mut m9 = Vec::new();
            encode::push_bytes_field(&mut m9, 4, &encode::encode_timestamp(1_760_000_150, 0));
            let mut chat1 = Vec::new();
            encode::push_bytes_field(&mut chat1, 4, &u1);
            encode::push_bytes_field(&mut chat1, 9, &m9);
            encode::push_string_field(&mut chat1, 21, "Gemini 4 Neon (XHigh)");
            let mut g1 = Vec::new();
            encode::push_bytes_field(&mut g1, 1, &chat1);
            encode::push_packed_varints_field(&mut g1, 2, &[2]); // packed stepIndex 2
            conn.execute("INSERT INTO gen_metadata VALUES (1, ?1)", [&g1])
                .unwrap();
        }

        let src = DiscoveredSource {
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            kind: SourceKind::ConversationDb,
            conversation_id: Some("conv-001".to_string()),
            path: db_path.clone(),
            canonical_path: db_path.to_string_lossy().into_owned(),
            root_path: dir.path().to_path_buf(),
            fingerprint: SourceFingerprint::default(),
        };

        let parsed = parse_conversation_db(&src, None);
        assert_eq!(parsed.requests.len(), 3);
        assert_eq!(parsed.requests[0].timestamp_ms, 1_760_000_100_000);
        assert_eq!(parsed.requests[1].timestamp_ms, 1_760_000_150_000);
        assert_eq!(parsed.requests[1].requested_model, "Gemini Neon (XHigh)");
        // Compaction step captured with scope = Compaction, enum 1427 -> Gemini Carbon (High), and duration_ms = 4500ms
        assert_eq!(parsed.requests[2].scope, RequestScope::Compaction);
        assert_eq!(parsed.requests[2].requested_model, "Gemini Carbon (High)");
        assert_eq!(parsed.requests[2].timestamp_ms, 1_760_000_200_000);
        assert_eq!(parsed.requests[2].timing.total_duration_ms, Some(4_500));

        assert_eq!(parsed.sessions.len(), 1);
        assert_eq!(parsed.sessions[0].git_branch.as_deref(), Some("main"));
        assert_eq!(parsed.sessions[0].repo_name.as_deref(), Some("token-trace"));
        assert!(
            parsed.sessions[0]
                .workspace_path
                .as_deref()
                .unwrap()
                .contains("token-trace")
        );
    }

    #[test]
    fn corrupt_interior_db_with_valid_sqlite_header_falls_back_to_transcript_jsonl() {
        use crate::antigravity::GoogleAntigravityProvider;
        use crate::provider::{DiscoveredRoot, HarnessProvider};
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("conversations")).unwrap();
        std::fs::create_dir_all(root.join("brain/conv-corrupt/.system_generated/logs")).unwrap();

        // Create a real SQLite DB first so it has a valid 100-byte SQLite header magic,
        // then corrupt interior pages past byte 100 so `discover_sources` sets `db_exists = true`
        // while SQLite query execution fails with SQLITE_CORRUPT!
        let db_path = root.join("conversations/conv-corrupt.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
                 INSERT INTO gen_metadata VALUES (0, X'01020304');",
            )
            .unwrap();
        }
        let mut db_bytes = std::fs::read(&db_path).unwrap();
        assert!(db_bytes.len() >= 4096);
        assert!(db_bytes.starts_with(b"SQLite format 3\0"));
        for b in &mut db_bytes[100..] {
            *b = 0xFF;
        }
        std::fs::write(&db_path, &db_bytes).unwrap();

        // Write a valid companion `transcript.jsonl` that must be ingested as fallback
        {
            let mut f = std::fs::File::create(
                root.join("brain/conv-corrupt/.system_generated/logs/transcript.jsonl"),
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"USER_INPUT","text":"Recovered from corrupt DB"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"LLM","model":"Gemini Helium (High)","usage":{{"inputTokens":1200,"outputTokens":350}}}}"#
            )
            .unwrap();
        }

        let provider = GoogleAntigravityProvider::new();
        let roots = vec![DiscoveredRoot {
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Custom,
            root_path: root.to_path_buf(),
        }];
        let sources = provider.discover_sources(&roots);
        let outputs: Vec<_> = sources
            .iter()
            .map(|s| provider.parse_source(s, None))
            .collect();
        let refs: Vec<&_> = outputs.iter().collect();
        let finalized = provider.finalize_and_deduplicate(&refs);

        assert_eq!(finalized.requests.len(), 1);
        assert_eq!(finalized.requests[0].conversation_id, "conv-corrupt");
        assert!(finalized.requests[0].from_fallback);
        assert_eq!(finalized.requests[0].tokens.total_tokens(), 1550);
        assert_eq!(
            finalized
                .sessions
                .get("conv-corrupt")
                .and_then(|s| s.title.as_deref()),
            Some("Recovered from corrupt DB")
        );
    }
}
