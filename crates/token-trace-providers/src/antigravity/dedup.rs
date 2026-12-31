use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use token_trace_core::{RawRequestRecord, SessionMetadata, SubSource};

use crate::provider::{ProviderFinalizeResult, SourceParseOutput};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DedupKey<'a> {
    Req(&'a str),
    Resp(&'a str),
    Ev(&'a str),
}

/// Merges per-file parse outputs across all Antigravity roots:
/// 1. Enforces strict fallback-only `transcript.jsonl` isolation (zero `.db` + `.jsonl` double counting).
/// 2. Deduplicates intra-DB and cross-copy records by `provider_request_id` -> `provider_response_id` -> `event_id`
///    using zero-allocation borrowed [`DedupKey`]s and `Arc<RawRequestRecord>` pointer sharing.
/// 3. Suppresses archived parent conversations whose non-empty `provider_response_id` set is a subset of a live fork.
/// 4. Merges session titles across `agyhub_summaries_proto.pb`, `conversation_summaries.db`, `/btw` joins,
///    `annotations/*.pbtxt`, and first `USER_INPUT` title fallbacks.
pub fn finalize_antigravity_outputs(outputs: &[&SourceParseOutput]) -> ProviderFinalizeResult {
    let mut diagnostics: Vec<String> = Vec::new();
    let mut convs_with_db_requests: HashSet<&str> = HashSet::new();
    let total_raw_hint: usize = outputs.iter().map(|o| o.requests.len()).sum();
    let mut all_requests: Vec<&Arc<RawRequestRecord>> = Vec::with_capacity(total_raw_hint);
    let mut sessions: HashMap<Arc<str>, SessionMetadata> = HashMap::new();
    let mut btw_titles: HashMap<&str, &str> = HashMap::new();
    let mut fallback_titles: HashMap<&str, &str> = HashMap::new();

    for out in outputs {
        diagnostics.extend(out.diagnostics.iter().cloned());

        for req in &out.requests {
            if !req.from_fallback {
                convs_with_db_requests.insert(req.conversation_id.as_ref());
            }
            all_requests.push(req);
        }

        for sess in &out.sessions {
            merge_session(&mut sessions, sess);
        }

        for (cid, title) in &out.btw_titles {
            btw_titles.entry(cid.as_str()).or_insert(title.as_str());
        }

        for (cid, title) in &out.fallback_titles {
            fallback_titles
                .entry(cid.as_str())
                .or_insert(title.as_str());
        }

        for link in &out.parent_links {
            let entry =
                if let Some(existing) = sessions.get_mut(link.child_conversation_id.as_str()) {
                    existing
                } else {
                    let cid_arc: Arc<str> = Arc::from(link.child_conversation_id.as_str());
                    sessions
                        .entry(Arc::clone(&cid_arc))
                        .or_insert_with(|| SessionMetadata {
                            conversation_id: cid_arc,
                            ..Default::default()
                        })
                };
            if entry.parent_conversation_id.is_none() {
                entry.parent_conversation_id =
                    Some(Arc::from(link.parent_conversation_id.as_str()));
            }
            if entry.subagent_type.is_none() {
                entry.subagent_type = link.agent_name.as_deref().map(Arc::from);
            }
        }
    }

    // Apply `/btw` side-question titles and `USER_INPUT` fallback titles when no primary summary title exists
    for (cid, title) in btw_titles {
        let entry = if let Some(existing) = sessions.get_mut(cid) {
            existing
        } else {
            let cid_arc: Arc<str> = Arc::from(cid);
            sessions
                .entry(Arc::clone(&cid_arc))
                .or_insert_with(|| SessionMetadata {
                    conversation_id: cid_arc,
                    ..Default::default()
                })
        };
        if entry.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            entry.title = Some(Arc::from(title));
        }
    }
    for (cid, title) in fallback_titles {
        let entry = if let Some(existing) = sessions.get_mut(cid) {
            existing
        } else {
            let cid_arc: Arc<str> = Arc::from(cid);
            sessions
                .entry(Arc::clone(&cid_arc))
                .or_insert_with(|| SessionMetadata {
                    conversation_id: cid_arc,
                    ..Default::default()
                })
        };
        if entry.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            entry.title = Some(Arc::from(title));
        }
    }

    // Step 1: Drop any `from_fallback` requests for conversations that already yielded authoritative `.db` records
    all_requests.retain(|r| {
        !(r.from_fallback && convs_with_db_requests.contains(r.conversation_id.as_ref()))
    });

    // Step 2: Suppress archived parent conversations whose non-empty provider_response_id set
    // is a subset of another live forked conversation
    let suppressed_archived_convs = find_suppressed_archived_parent_convs(&all_requests);
    if !suppressed_archived_convs.is_empty() {
        all_requests.retain(|r| !suppressed_archived_convs.contains(r.conversation_id.as_ref()));
    }

    // Step 3: Intra-DB & cross-copy deduplication by borrowed canonical key (`request_id` -> `response_id` -> `event_id`)
    let mut dedup_map: HashMap<DedupKey<'_>, &Arc<RawRequestRecord>> =
        HashMap::with_capacity(all_requests.len());
    for req in all_requests {
        let key = canonical_dedup_key(req);
        match dedup_map.get_mut(&key) {
            None => {
                dedup_map.insert(key, req);
            }
            Some(existing) => {
                if request_richness_key(req) > request_richness_key(existing) {
                    *existing = req;
                }
            }
        }
    }

    let mut requests: Vec<Arc<RawRequestRecord>> =
        dedup_map.into_values().map(Arc::clone).collect();
    requests.sort_by(|a, b| {
        a.timestamp_ms
            .cmp(&b.timestamp_ms)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.gen_index.cmp(&b.gen_index))
            .then_with(|| a.event_id.cmp(&b.event_id))
    });

    ProviderFinalizeResult {
        requests,
        sessions,
        diagnostics,
    }
}

fn canonical_dedup_key(req: &RawRequestRecord) -> DedupKey<'_> {
    if let Some(rid) = req
        .provider_request_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return DedupKey::Req(rid);
    }
    if let Some(resp) = req
        .provider_response_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return DedupKey::Resp(resp);
    }
    DedupKey::Ev(req.event_id.as_ref())
}

fn request_richness_key(req: &RawRequestRecord) -> (u8, u8, u8, u64, i64, &str, &str, &str) {
    let auth_score = u8::from(!req.from_fallback);
    let source_priority = match req.sub_source {
        SubSource::Desktop => 5,
        SubSource::Cli => 4,
        SubSource::Ide => 3,
        SubSource::Acp => 2,
        SubSource::Custom => 1,
    };
    let meta_score = u8::from(req.response_model.is_some())
        + u8::from(req.timing.ttft_ms.is_some())
        + u8::from(req.context_window.is_some());
    (
        auth_score,
        source_priority,
        meta_score,
        req.tokens.total_tokens(),
        req.timestamp_ms,
        req.conversation_id.as_ref(),
        req.event_id.as_ref(),
        req.source_path.as_ref(),
    )
}

/// Identifies archived parent conversations whose non-empty `provider_response_id` set is a subset
/// of a live forked conversation.
fn find_suppressed_archived_parent_convs<'a>(
    requests: &[&'a Arc<RawRequestRecord>],
) -> HashSet<&'a str> {
    struct ConvInfo<'a> {
        response_ids: HashSet<&'a str>,
        fork_sources: HashSet<&'a str>,
        max_ts: i64,
        total_reqs: usize,
    }

    let mut convs: HashMap<&'a str, ConvInfo<'a>> = HashMap::new();
    let mut resp_to_convs: HashMap<&'a str, Vec<&'a str>> = HashMap::new();

    for req in requests {
        let conv_id = req.conversation_id.as_ref();
        let info = convs.entry(conv_id).or_insert(ConvInfo {
            response_ids: HashSet::new(),
            fork_sources: HashSet::new(),
            max_ts: i64::MIN,
            total_reqs: 0,
        });
        info.total_reqs += 1;
        info.max_ts = info.max_ts.max(req.timestamp_ms);
        if let Some(fs) = req.fork_source_cascade_id.as_deref()
            && !fs.is_empty()
        {
            info.fork_sources.insert(fs);
        }
        if let Some(resp_id) = req
            .provider_response_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && info.response_ids.insert(resp_id)
        {
            resp_to_convs.entry(resp_id).or_default().push(conv_id);
        }
    }

    let mut suppressed: HashSet<&'a str> = HashSet::new();

    for (&conv_a, info_a) in &convs {
        if info_a.response_ids.is_empty() {
            continue;
        }
        // Only check candidate conversations sharing at least one response_id with `conv_a` (O(shared) instead of O(N^2))
        let Some(&first_resp) = info_a.response_ids.iter().next() else {
            continue;
        };
        let Some(candidates) = resp_to_convs.get(first_resp) else {
            continue;
        };

        for &conv_b in candidates {
            if conv_a == conv_b {
                continue;
            }
            let Some(info_b) = convs.get(conv_b) else {
                continue;
            };
            if info_a.response_ids.len() > info_b.response_ids.len() {
                continue;
            }
            if !info_a.response_ids.is_subset(&info_b.response_ids) {
                continue;
            }

            // `conv_a`'s non-empty response IDs are a subset of `conv_b`'s!
            // Suppress `conv_a` if `conv_b` is strictly larger, explicitly forks `conv_a`, or is newer (tie-break by id).
            let b_strictly_larger = info_b.response_ids.len() > info_a.response_ids.len()
                || info_b.total_reqs > info_a.total_reqs;
            let b_forks_a = info_b.fork_sources.contains(conv_a);
            let b_newer_tie = info_b.response_ids.len() == info_a.response_ids.len()
                && (info_b.max_ts > info_a.max_ts
                    || (info_b.max_ts == info_a.max_ts && conv_b > conv_a));

            if b_strictly_larger || b_forks_a || b_newer_tie {
                suppressed.insert(conv_a);
                break;
            }
        }
    }

    suppressed
}

fn merge_session(map: &mut HashMap<Arc<str>, SessionMetadata>, incoming: &SessionMetadata) {
    let entry = map
        .entry(Arc::clone(&incoming.conversation_id))
        .or_insert_with(|| incoming.clone());

    if entry.harness.is_none() {
        entry.harness = incoming.harness;
    }
    if entry.sub_source.is_none() {
        entry.sub_source = incoming.sub_source;
    }
    // Prefer a richer/authoritative title (summaries proto/db over annotations)
    if let Some(new_title) = incoming.title.as_ref().filter(|t| !t.trim().is_empty()) {
        let should_replace = match entry.title.as_deref() {
            None => true,
            Some(old) if old.trim().is_empty() => true,
            _ => {
                // Summaries proto/db take precedence over pbtxt annotations
                (incoming.source_path.ends_with(".pb")
                    || incoming.source_path.ends_with("conversation_summaries.db"))
                    && entry.source_path.ends_with(".pbtxt")
            }
        };
        if should_replace {
            entry.title = Some(Arc::clone(new_title));
        }
    }
    if entry.workspace_path.is_none() {
        entry.workspace_path = incoming.workspace_path.clone();
    }
    if entry.git_root.is_none() {
        entry.git_root = incoming.git_root.clone();
    }
    if entry.repo_name.is_none() {
        entry.repo_name = incoming.repo_name.clone();
    }
    if entry.git_branch.is_none() {
        entry.git_branch = incoming.git_branch.clone();
    }
    if entry.parent_conversation_id.is_none() {
        entry.parent_conversation_id = incoming.parent_conversation_id.clone();
    }
    if entry.root_conversation_id.is_none() {
        entry.root_conversation_id = incoming.root_conversation_id.clone();
    }
    if entry.fork_source_conversation_id.is_none() {
        entry.fork_source_conversation_id = incoming.fork_source_conversation_id.clone();
    }
    if entry.subagent_type.is_none() {
        entry.subagent_type = incoming.subagent_type.clone();
    }
    if let Some(c) = incoming.created_at_ms {
        entry.created_at_ms = Some(entry.created_at_ms.map_or(c, |e| e.min(c)));
    }
    if let Some(u) = incoming.updated_at_ms {
        entry.updated_at_ms = Some(entry.updated_at_ms.map_or(u, |e| e.max(u)));
    }
    if entry.source_path.is_empty() && !incoming.source_path.is_empty() {
        entry.source_path = Arc::clone(&incoming.source_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_trace_core::{
        HarnessId, NormalizedTokenUsage, RequestScope, RequestStatus, TimingMetrics,
    };

    fn make_req(
        conv: &str,
        event_id: &str,
        resp_id: Option<&str>,
        ts_ms: i64,
        from_fallback: bool,
    ) -> Arc<RawRequestRecord> {
        let conv_arc: Arc<str> = Arc::from(conv);
        Arc::new(RawRequestRecord {
            event_id: Arc::from(event_id),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::clone(&conv_arc),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: resp_id.map(Box::from),
            gen_index: 0,
            timestamp_ms: ts_ms,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(conv_arc),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: None,
            response_model: None,
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(1000, 2000, 0, 500, 0, 500, true),
            timing: TimingMetrics::default(),
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![],
            source_path: Arc::from("conv.db"),
            from_fallback,
        })
    }

    #[test]
    fn suppresses_fallback_jsonl_when_db_present_and_archived_parent_fork_subset() {
        let live_0 = make_req("fork-live", "fork-live:e:0", Some("resp-1"), 1000, false);
        let out_db = SourceParseOutput {
            requests: vec![
                // Archived parent has resp-1 and resp-2 (plus an unkeyed error)
                make_req(
                    "parent-arch",
                    "parent-arch:e:0",
                    Some("resp-1"),
                    1000,
                    false,
                ),
                make_req(
                    "parent-arch",
                    "parent-arch:e:1",
                    Some("resp-2"),
                    2000,
                    false,
                ),
                make_req("parent-arch", "parent-arch:e:2", None, 2500, false),
                // Live fork inherited resp-1 and resp-2 and added resp-3
                Arc::clone(&live_0),
                make_req("fork-live", "fork-live:e:1", Some("resp-2"), 2000, false),
                make_req("fork-live", "fork-live:e:2", Some("resp-3"), 3000, false),
            ],
            ..Default::default()
        };

        // Fallback jsonl emitted for fork-live (must be suppressed!) AND for db-less conv (must be kept!)
        let out_jsonl = SourceParseOutput {
            requests: vec![
                make_req("fork-live", "fork-live:jsonl:0", None, 1000, true),
                make_req("dbless-conv", "dbless-conv:jsonl:0", None, 4000, true),
            ],
            fallback_titles: HashMap::from([(
                "dbless-conv".to_string(),
                "User asked a question".to_string(),
            )]),
            ..Default::default()
        };

        let merged = finalize_antigravity_outputs(&[&out_db, &out_jsonl]);
        // Expected: fork-live (3 requests) + dbless-conv (1 request) = 4 total!
        // Archived parent (including its unkeyed turn) and fork-live's jsonl fallback are both suppressed.
        assert_eq!(merged.requests.len(), 4);
        assert!(
            merged
                .requests
                .iter()
                .all(|r| r.conversation_id.as_ref() != "parent-arch")
        );
        // Zero-copy Arc sharing preserved through deduplication
        assert!(Arc::ptr_eq(&merged.requests[0], &live_0));
        assert_eq!(
            merged
                .sessions
                .get("dbless-conv")
                .and_then(|s| s.title.as_deref()),
            Some("User asked a question")
        );
    }
}
