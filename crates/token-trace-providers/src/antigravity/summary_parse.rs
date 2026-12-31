use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::Connection;
use token_trace_core::{HarnessId, SessionMetadata};

use crate::proto_wire::{decode_timestamp_ms, iter_fields};
use crate::provider::{DiscoveredSource, ParentLinkRecord, SourceParseOutput};
use crate::safe_fs::{decode_file_uri_to_native_path, read_bytes_bounded};
use crate::safe_sqlite::{
    StagingBudget, bounded_blob_sql, open_and_query, table_columns, table_exists,
};

const MAX_SUMMARY_PROTO_BYTES: usize = 32 * 1024 * 1024;
const MAX_ANNOTATION_BYTES: usize = 1024 * 1024;

/// Parses `agyhub_summaries_proto.pb` (and `jetbox_summaries_proto.pb`) lock-free using shared handles.
///
/// Wire schema:
/// - Root `.1[]` map entry:
///   - `.1` (string): `conversation_id`
///   - `.2` (summary message): `.1` title, `.2` step_count, `.3` last_modified_time,
///     `.7` created_time, `.9` workspace_uri, `.23` nesting_depth
pub fn parse_summaries_proto(source: &DiscoveredSource) -> SourceParseOutput {
    let mut out = SourceParseOutput::default();
    let bytes = match read_bytes_bounded(&source.path, MAX_SUMMARY_PROTO_BYTES) {
        Ok(b) => b,
        Err(err) => {
            out.diagnostics.push(format!(
                "Failed reading summary proto {}: {err}",
                source.canonical_path
            ));
            return out;
        }
    };

    let source_path_arc: Arc<str> = Arc::from(source.canonical_path.as_str());

    for f in iter_fields(&bytes, 0) {
        if f.field_number != 1 {
            continue;
        }
        let Some(entry_bytes) = f.value.as_bytes() else {
            continue;
        };

        let mut conv_id: Option<String> = None;
        let mut summary_bytes: Option<&[u8]> = None;

        for ef in iter_fields(entry_bytes, 1) {
            match ef.field_number {
                1 => conv_id = ef.value.as_str().map(|s| s.trim().to_string()),
                2 => summary_bytes = ef.value.as_bytes(),
                _ => {}
            }
        }

        let (Some(cid), Some(sb)) = (conv_id.filter(|s| !s.is_empty()), summary_bytes) else {
            continue;
        };

        let mut title: Option<String> = None;
        let mut updated_ms: Option<i64> = None;
        let mut created_ms: Option<i64> = None;
        let mut workspace_path: Option<String> = None;

        for sf in iter_fields(sb, 2) {
            match sf.field_number {
                1 => {
                    if let Some(t) = sf.value.as_string_lossy() {
                        let cleaned = clean_title(&t);
                        if !cleaned.is_empty() {
                            title = Some(cleaned);
                        }
                    }
                }
                3 => {
                    if let Some(ts) = sf.value.as_bytes() {
                        updated_ms = decode_timestamp_ms(ts, 3);
                    }
                }
                7 => {
                    if let Some(ts) = sf.value.as_bytes() {
                        created_ms = decode_timestamp_ms(ts, 3);
                    }
                }
                9 => {
                    if let Some(uri) = sf.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        workspace_path = Some(decode_file_uri_to_native_path(uri));
                    }
                }
                _ => {}
            }
        }

        out.sessions.push(SessionMetadata {
            conversation_id: Arc::from(cid),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(source.sub_source),
            title: title.map(Arc::from),
            workspace_path: workspace_path.map(Arc::from),
            created_at_ms: created_ms,
            updated_at_ms: updated_ms,
            source_path: Arc::clone(&source_path_arc),
            ..Default::default()
        });
    }

    out
}

/// Parses `conversation_summaries.db` via zero-intrusion `safe_sqlite` with full dynamic schema probing
/// (handling both newer builds without `conversation_parents` and older builds with `conversation_parents`).
pub fn parse_summaries_db(
    source: &DiscoveredSource,
    staging_budget: Option<&StagingBudget>,
) -> SourceParseOutput {
    let mut out = SourceParseOutput::default();
    let res = open_and_query(&source.path, staging_budget, |conn| {
        extract_summaries_db_rows(conn, source)
    });

    match res {
        Ok(ok) => {
            out = ok.value;
            out.was_staged = ok.was_staged;
        }
        Err(err) => {
            out.diagnostics.push(format!(
                "Failed reading conversation_summaries.db {}: {err}",
                source.canonical_path
            ));
        }
    }

    out
}

fn extract_summaries_db_rows(
    conn: &Connection,
    source: &DiscoveredSource,
) -> Result<SourceParseOutput, rusqlite::Error> {
    let mut out = SourceParseOutput::default();
    let mut parent_raw_summaries: HashMap<String, Vec<u8>> = HashMap::new();
    let source_path_arc: Arc<str> = Arc::from(source.canonical_path.as_str());

    // 1. Optional `conversation_parents` table (present in some Antigravity builds)
    if table_exists(conn, "conversation_parents") {
        let cols = table_columns(conn, "conversation_parents");
        let child_col = if cols.contains("conversation_id") {
            Some("conversation_id")
        } else if cols.contains("child_conversation_id") {
            Some("child_conversation_id")
        } else if cols.contains("child_id") {
            Some("child_id")
        } else {
            None
        };
        let parent_col = if cols.contains("parent_conversation_id") {
            Some("parent_conversation_id")
        } else if cols.contains("parent_id") {
            Some("parent_id")
        } else {
            None
        };
        let agent_expr = if cols.contains("agent_name") {
            "agent_name"
        } else if cols.contains("subagent_type") {
            "subagent_type"
        } else {
            "NULL"
        };

        if let (Some(cc), Some(pc)) = (child_col, parent_col) {
            let sql = format!("SELECT {cc}, {pc}, {agent_expr} FROM conversation_parents");
            if let Ok(mut stmt) = conn.prepare(&sql) {
                let rows = stmt.query_map([], |r| {
                    let child: String = r.get(0)?;
                    let parent: String = r.get(1)?;
                    let agent: Option<String> = r.get(2).ok().flatten();
                    Ok((child, parent, agent))
                })?;
                for (child, parent, agent) in rows.flatten() {
                    let c = child.trim();
                    let p = parent.trim();
                    if !c.is_empty() && !p.is_empty() {
                        out.parent_links.push(ParentLinkRecord {
                            child_conversation_id: c.to_string(),
                            parent_conversation_id: p.to_string(),
                            agent_name: agent.filter(|s| !s.trim().is_empty()),
                        });
                    }
                }
            }
        }
    }

    // 2. `conversation_summaries` table (probing all optional columns dynamically)
    if table_exists(conn, "conversation_summaries") {
        let cols = table_columns(conn, "conversation_summaries");
        let id_col = if cols.contains("conversation_id") {
            Some("conversation_id")
        } else if cols.contains("id") {
            Some("id")
        } else {
            None
        };

        if let Some(ic) = id_col {
            let title_expr = if cols.contains("title") {
                "title"
            } else {
                "NULL"
            };
            let preview_expr = if cols.contains("preview") {
                "preview"
            } else {
                "NULL"
            };
            let ws_expr = if cols.contains("workspace_uris") {
                "workspace_uris"
            } else if cols.contains("workspace_uri") {
                "workspace_uri"
            } else {
                "NULL"
            };
            let parent_expr = if cols.contains("parent_conversation_id") {
                "parent_conversation_id"
            } else {
                "NULL"
            };
            let agent_expr = if cols.contains("agent_name") {
                "agent_name"
            } else {
                "NULL"
            };
            let raw_expr = if cols.contains("raw_summary") {
                bounded_blob_sql("raw_summary")
            } else {
                "NULL".to_string()
            };

            let sql = format!(
                "SELECT {ic}, {title_expr}, {preview_expr}, {ws_expr}, {parent_expr}, {agent_expr}, {raw_expr} FROM conversation_summaries"
            );
            if let Ok(mut stmt) = conn.prepare(&sql) {
                let rows = stmt.query_map([], |r| {
                    let cid: String = r.get(0)?;
                    let title: Option<String> = r.get(1).ok().flatten();
                    let preview: Option<String> = r.get(2).ok().flatten();
                    let ws_raw: Option<String> = r.get(3).ok().flatten();
                    let parent_id: Option<String> = r.get(4).ok().flatten();
                    let agent_name: Option<String> = r.get(5).ok().flatten();
                    let raw_summary: Option<Vec<u8>> = r.get(6).ok().flatten();
                    Ok((
                        cid,
                        title,
                        preview,
                        ws_raw,
                        parent_id,
                        agent_name,
                        raw_summary,
                    ))
                })?;

                for (cid, title, preview, ws_raw, parent_id, agent_name, raw_summary) in
                    rows.flatten()
                {
                    let cid = cid.trim().to_string();
                    if cid.is_empty() {
                        continue;
                    }

                    let resolved_title = title
                        .as_deref()
                        .map(clean_title)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            preview
                                .as_deref()
                                .map(clean_title)
                                .filter(|s| !s.is_empty())
                        });

                    let workspace_path = ws_raw.as_deref().and_then(parse_first_workspace_uri);
                    let parent_clean = parent_id
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let agent_clean = agent_name
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());

                    if let Some(ref pid) = parent_clean {
                        out.parent_links.push(ParentLinkRecord {
                            child_conversation_id: cid.clone(),
                            parent_conversation_id: pid.clone(),
                            agent_name: agent_clean.clone(),
                        });
                    }

                    if let Some(blob) = raw_summary
                        && !blob.is_empty()
                    {
                        // Extract any direct `/btw` child->title entries from `raw_summary.#15.#18`
                        extract_btw_from_raw_summary(&cid, &blob, &mut out.btw_titles);
                        parent_raw_summaries.insert(cid.clone(), blob);
                    }

                    out.sessions.push(SessionMetadata {
                        conversation_id: Arc::from(cid),
                        harness: Some(HarnessId::GoogleAntigravity),
                        sub_source: Some(source.sub_source),
                        title: resolved_title.map(Arc::from),
                        workspace_path: workspace_path.map(Arc::from),
                        parent_conversation_id: parent_clean.map(Arc::from),
                        subagent_type: agent_clean.map(Arc::from),
                        source_path: Arc::clone(&source_path_arc),
                        ..Default::default()
                    });
                }
            }
        }
    }

    // 3. Join `parent_links` against `parent_raw_summaries` for `/btw` side-question titles
    for link in &out.parent_links {
        if out.btw_titles.contains_key(&link.child_conversation_id) {
            continue;
        }
        if let Some(parent_blob) = parent_raw_summaries.get(&link.parent_conversation_id)
            && let Some(q) = find_btw_title_for_child(parent_blob, &link.child_conversation_id)
        {
            out.btw_titles.insert(link.child_conversation_id.clone(), q);
        }
    }

    Ok(out)
}

/// Extracts `/btw` side-question titles from a parent conversation's `raw_summary` protobuf blob (`#15.#18`).
fn extract_btw_from_raw_summary(
    _parent_id: &str,
    blob: &[u8],
    btw_titles: &mut HashMap<String, String>,
) {
    for f in iter_fields(blob, 0) {
        if f.field_number != 15 {
            continue;
        }
        let Some(sub_bytes) = f.value.as_bytes() else {
            continue;
        };
        let mut child_id: Option<String> = None;
        let mut question: Option<String> = None;

        for sf in iter_fields(sub_bytes, 1) {
            match sf.field_number {
                1 | 2 => {
                    if child_id.is_none()
                        && let Some(s) = sf.value.as_str().map(str::trim)
                        && looks_like_conv_id(s)
                    {
                        child_id = Some(s.to_string());
                    }
                }
                18 => {
                    if let Some(s) = sf.value.as_string_lossy() {
                        let cleaned = clean_title(&s);
                        if !cleaned.is_empty() {
                            question = Some(cleaned);
                        }
                    }
                }
                _ => {
                    // Check nested submessage inside #15 that may hold #18
                    if question.is_none()
                        && let Some(inner) = sf.value.as_bytes()
                    {
                        for inf in iter_fields(inner, 2) {
                            if inf.field_number == 18
                                && let Some(s) = inf.value.as_string_lossy()
                            {
                                let cleaned = clean_title(&s);
                                if !cleaned.is_empty() {
                                    question = Some(cleaned);
                                }
                            }
                        }
                    }
                }
            }
        }

        if let (Some(cid), Some(q)) = (child_id, question) {
            btw_titles.entry(cid).or_insert(q);
        }
    }
}

/// Searches a parent's `raw_summary.#15.#18` for a `/btw` title matching `child_id` (or the sole `#15.#18` question).
fn find_btw_title_for_child(parent_blob: &[u8], child_id: &str) -> Option<String> {
    let mut fallback_questions: Vec<String> = Vec::new();
    for f in iter_fields(parent_blob, 0) {
        if f.field_number != 15 {
            continue;
        }
        let Some(sub_bytes) = f.value.as_bytes() else {
            continue;
        };
        let mut mentions_child = false;
        let mut question: Option<String> = None;

        for sf in iter_fields(sub_bytes, 1) {
            if sf.field_number == 18 {
                if let Some(s) = sf.value.as_string_lossy() {
                    let c = clean_title(&s);
                    if !c.is_empty() {
                        question = Some(c);
                    }
                }
            } else if let Some(s) = sf.value.as_str()
                && s.trim() == child_id
            {
                mentions_child = true;
            }
        }

        if let Some(q) = question {
            if mentions_child {
                return Some(q);
            }
            fallback_questions.push(q);
        }
    }

    if fallback_questions.len() == 1 {
        fallback_questions.into_iter().next()
    } else {
        None
    }
}

fn looks_like_conv_id(s: &str) -> bool {
    s.len() >= 8
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !s.contains(' ')
}

fn parse_first_workspace_uri(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('[')
        && let Ok(arr) = serde_json::from_str::<Vec<String>>(trimmed)
    {
        return arr
            .into_iter()
            .map(|s| s.trim().to_string())
            .find(|s| !s.is_empty())
            .map(|u| decode_file_uri_to_native_path(&u));
    }
    trimmed
        .split([',', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(decode_file_uri_to_native_path)
}

/// Parses `annotations/<uuid>.pbtxt` for session title metadata.
pub fn parse_annotation_pbtxt(source: &DiscoveredSource) -> SourceParseOutput {
    let mut out = SourceParseOutput::default();
    let Some(conv_id) = source.conversation_id.clone() else {
        return out;
    };
    let bytes = match read_bytes_bounded(&source.path, MAX_ANNOTATION_BYTES) {
        Ok(b) => b,
        Err(_) => return out,
    };
    let text = String::from_utf8_lossy(&bytes);

    let mut title = None;
    for line in text.lines() {
        let trimmed = line.trim();
        for key in ["title:", "summary:", "name:"] {
            if let Some(rest) = trimmed.strip_prefix(key)
                && let Some(parsed) = parse_pbtxt_quoted_string(rest.trim())
            {
                let cleaned = clean_title(&parsed);
                if !cleaned.is_empty() {
                    title = Some(cleaned);
                    break;
                }
            }
        }
        if title.is_some() {
            break;
        }
    }

    if title.is_some() {
        out.sessions.push(SessionMetadata {
            conversation_id: Arc::from(conv_id),
            harness: Some(HarnessId::GoogleAntigravity),
            sub_source: Some(source.sub_source),
            title: title.map(Arc::from),
            source_path: Arc::from(source.canonical_path.as_str()),
            ..Default::default()
        });
    }

    out
}

fn parse_pbtxt_quoted_string(s: &str) -> Option<String> {
    let inner = s.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push(' '),
                Some('t') => out.push(' '),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

pub(crate) fn clean_title(raw: &str) -> String {
    let single_line: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = single_line.trim();
    if trimmed.chars().count() > 120 {
        let truncated: String = trimmed.chars().take(120).collect();
        format!("{truncated}…")
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto_wire::encode;
    use crate::provider::{SourceFingerprint, SourceKind};
    use token_trace_core::SubSource;

    #[test]
    fn parses_agyhub_summaries_proto_and_btw_parent_title_joins() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Test `agyhub_summaries_proto.pb`
        let proto_path = dir.path().join("agyhub_summaries_proto.pb");
        let mut summary = Vec::new();
        encode::push_string_field(&mut summary, 1, "Refactor Token Engine");
        encode::push_varint_field(&mut summary, 2, 42);
        encode::push_bytes_field(&mut summary, 3, &encode::encode_timestamp(1_760_000_500, 0));
        encode::push_bytes_field(&mut summary, 7, &encode::encode_timestamp(1_760_000_000, 0));
        encode::push_string_field(&mut summary, 9, "file:///c%3A/workspace/token-trace");

        let mut map_entry = Vec::new();
        encode::push_string_field(&mut map_entry, 1, "conv-main-1");
        encode::push_bytes_field(&mut map_entry, 2, &summary);

        let mut root = Vec::new();
        encode::push_bytes_field(&mut root, 1, &map_entry);
        std::fs::write(&proto_path, &root).unwrap();

        let src_proto = DiscoveredSource {
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            kind: SourceKind::SummariesProto,
            conversation_id: None,
            path: proto_path.clone(),
            canonical_path: proto_path.to_string_lossy().into_owned(),
            root_path: dir.path().to_path_buf(),
            fingerprint: SourceFingerprint::default(),
        };
        let res_proto = parse_summaries_proto(&src_proto);
        assert_eq!(res_proto.sessions.len(), 1);
        assert_eq!(
            res_proto.sessions[0].title.as_deref(),
            Some("Refactor Token Engine")
        );

        // 2. Test `conversation_summaries.db` with `conversation_parents` + `/btw` `raw_summary.#15.#18`
        let db_path = dir.path().join("conversation_summaries.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT, raw_summary BLOB);
                 CREATE TABLE conversation_parents (conversation_id TEXT PRIMARY KEY, parent_conversation_id TEXT, agent_name TEXT);",
            )
            .unwrap();

            let mut btw_entry = Vec::new();
            encode::push_string_field(&mut btw_entry, 1, "child-btw-99");
            encode::push_string_field(&mut btw_entry, 18, "What is Tukey IQR fencing?");
            let mut raw_summary = Vec::new();
            encode::push_bytes_field(&mut raw_summary, 15, &btw_entry);

            conn.execute(
                "INSERT INTO conversation_summaries VALUES ('parent-1', 'Parent Conv', ?1)",
                [&raw_summary],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO conversation_parents VALUES ('child-btw-99', 'parent-1', 'btw')",
                [],
            )
            .unwrap();
        }

        let src_db = DiscoveredSource {
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            kind: SourceKind::SummariesDb,
            conversation_id: None,
            path: db_path.clone(),
            canonical_path: db_path.to_string_lossy().into_owned(),
            root_path: dir.path().to_path_buf(),
            fingerprint: SourceFingerprint::default(),
        };
        let res_db = parse_summaries_db(&src_db, None);
        assert_eq!(res_db.parent_links.len(), 1);
        assert_eq!(
            res_db.btw_titles.get("child-btw-99").map(String::as_str),
            Some("What is Tukey IQR fencing?")
        );
    }
}
