use std::collections::HashMap;
use std::sync::Arc;

use token_trace_core::{ContextCategoryUsage, ContextWindowUsage, NormalizedTokenUsage};

use crate::proto_wire::{
    WireValue, decode_duration_ms, decode_packed_varints, decode_timestamp_ms, iter_fields,
};
use crate::safe_fs::decode_file_uri_to_native_path;

/// Decoded `ModelUsage` protobuf block (`.1.4` in `gen_metadata`, `.9` or `.28.2` in `steps.metadata`).
#[derive(Debug, Clone, Default)]
pub struct DecodedModelUsage {
    pub model_enum: Option<u32>,
    pub uncached_input: u64,
    pub output_tokens: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub thinking_tokens: u64,
    pub response_tokens: u64,
    pub api_provider: Option<String>,
    pub provider_request_id: Option<String>,
    pub provider_response_id: Option<String>,
    pub service_tier: Option<String>,
    pub has_any_usage_field: bool,
}

impl DecodedModelUsage {
    pub fn to_normalized(&self) -> NormalizedTokenUsage {
        NormalizedTokenUsage::from_raw(
            self.uncached_input,
            self.cache_read,
            self.cache_write,
            self.output_tokens,
            self.thinking_tokens,
            self.response_tokens,
            self.has_any_usage_field,
        )
    }
}

/// Decoded `gen_metadata.data` protobuf record.
#[derive(Debug, Clone, Default)]
pub struct DecodedGenMetadata {
    pub model_enum: Option<u32>,
    pub model_name: Option<String>,
    pub response_model: Option<String>,
    pub response_model_full: Option<String>,
    pub usage: Option<DecodedModelUsage>,
    pub fallback_timestamp_ms: Option<i64>,
    pub context_window: Option<ContextWindowUsage>,
    pub ttft_ms: Option<u64>,
    pub streaming_ms: Option<u64>,
    pub retries: u32,
    pub retry_errors: Vec<String>,
    pub kv: HashMap<String, String>,
    pub step_indices: Vec<u32>,
    pub execution_id: Option<String>,
    pub error: Option<String>,
}

/// Decoded `steps.metadata` (or fallback `step_payload.#5`) timestamps and checkpoint usage.
#[derive(Debug, Clone, Default)]
pub struct DecodedStepMetadata {
    pub created_ms: Option<i64>,
    pub viewable_ms: Option<i64>,
    pub finished_ms: Option<i64>,
    pub completed_ms: Option<i64>,
    pub started_ms: Option<i64>,
    pub checkpoint_usage: Option<DecodedModelUsage>,
    pub checkpoint_request_id: Option<String>,
}

/// Decoded `trajectory_metadata_blob` (`id = 'main'`) provenance.
#[derive(Debug, Clone, Default)]
pub struct DecodedTrajectoryMetadata {
    pub workspace_path: Option<String>,
    pub git_root: Option<String>,
    pub repo_name: Option<String>,
    pub git_branch: Option<String>,
    pub created_ms: Option<i64>,
}

/// Decodes a `gen_metadata.data` protobuf blob per the Antigravity wire layout.
pub fn decode_gen_metadata(bytes: &[u8]) -> DecodedGenMetadata {
    let mut out = DecodedGenMetadata::default();

    for f in iter_fields(bytes, 0) {
        match f.field_number {
            1 => {
                if let Some(chat_bytes) = f.value.as_bytes() {
                    decode_chat_model(chat_bytes, 1, &mut out);
                }
            }
            2 => match f.value {
                // Unpacked repeated varint
                WireValue::Varint(v) => {
                    if let Ok(idx) = u32::try_from(v) {
                        out.step_indices.push(idx);
                    }
                }
                // Packed varint buffer
                WireValue::Bytes(packed) => {
                    for v in decode_packed_varints(packed) {
                        if let Ok(idx) = u32::try_from(v) {
                            out.step_indices.push(idx);
                        }
                    }
                }
                _ => {}
            },
            4 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.execution_id = Some(s.to_string());
                }
            }
            5 => {
                if let Some(s) = f.value.as_string_lossy() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.error = Some(trimmed.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    out
}

fn decode_chat_model(bytes: &[u8], depth: usize, out: &mut DecodedGenMetadata) {
    for f in iter_fields(bytes, depth) {
        match f.field_number {
            3 => {
                if let Some(v) = f.value.as_u64()
                    && v > 0
                {
                    out.model_enum = u32::try_from(v).ok();
                }
            }
            4 => {
                if let Some(u_bytes) = f.value.as_bytes() {
                    let usage = decode_model_usage(u_bytes, depth + 1);
                    if out.model_enum.is_none() {
                        out.model_enum = usage.model_enum;
                    }
                    out.usage = Some(usage);
                }
            }
            9 => {
                if let Some(meta_bytes) = f.value.as_bytes() {
                    decode_chat_model_meta9(meta_bytes, depth + 1, out);
                }
            }
            11 => {
                if let Some(dur) = f.value.as_bytes() {
                    out.ttft_ms = decode_duration_ms(dur, depth + 1);
                }
            }
            12 => {
                if let Some(dur) = f.value.as_bytes() {
                    out.streaming_ms = decode_duration_ms(dur, depth + 1);
                }
            }
            14 => {
                if let Some(r) = f.value.as_u64() {
                    out.retries = r.min(u32::MAX as u64) as u32;
                }
            }
            17 => {
                if let Some(err_msg_bytes) = f.value.as_bytes() {
                    for ef in iter_fields(err_msg_bytes, depth + 1) {
                        if ef.field_number == 3
                            && let Some(err_str) = ef.value.as_string_lossy()
                        {
                            let t = err_str.trim();
                            if !t.is_empty() {
                                out.retry_errors.push(t.to_string());
                            }
                        }
                    }
                }
            }
            19 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.response_model = Some(s.to_string());
                }
            }
            20 => {
                if let Some(kv_bytes) = f.value.as_bytes() {
                    let mut key: Option<String> = None;
                    let mut val: Option<String> = None;
                    for kvf in iter_fields(kv_bytes, depth + 1) {
                        match kvf.field_number {
                            1 => key = kvf.value.as_string_lossy(),
                            2 => val = kvf.value.as_string_lossy(),
                            _ => {}
                        }
                    }
                    if let (Some(k), Some(v)) = (key, val) {
                        let k = k.trim();
                        let v = v.trim();
                        if !k.is_empty() && !v.is_empty() {
                            out.kv.insert(k.to_string(), v.to_string());
                        }
                    }
                }
            }
            21 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.model_name = Some(s.to_string());
                }
            }
            22 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.response_model_full = Some(s.to_string());
                }
            }
            _ => {}
        }
    }
}

fn decode_chat_model_meta9(bytes: &[u8], depth: usize, out: &mut DecodedGenMetadata) {
    for f in iter_fields(bytes, depth) {
        match f.field_number {
            4 => {
                if let Some(ts_bytes) = f.value.as_bytes()
                    && let Some(ms) = decode_timestamp_ms(ts_bytes, depth + 1)
                {
                    out.fallback_timestamp_ms = Some(ms);
                }
            }
            10 => {
                if let Some(cw_bytes) = f.value.as_bytes()
                    && let Some(cw) = decode_context_window(cw_bytes, depth + 1)
                {
                    out.context_window = Some(cw);
                }
            }
            _ => {}
        }
    }
}

fn decode_context_window(bytes: &[u8], depth: usize) -> Option<ContextWindowUsage> {
    let mut used_tokens: u64 = 0;
    let mut max_tokens: u64 = 0;
    let mut categories: Vec<ContextCategoryUsage> = Vec::new();
    let mut saw_any = false;

    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => {
                if let Some(v) = f.value.as_u64() {
                    used_tokens = v;
                    saw_any = true;
                }
            }
            3 => {
                if let Some(cat_container) = f.value.as_bytes() {
                    for cf in iter_fields(cat_container, depth + 1) {
                        if cf.field_number == 1
                            && let Some(cat_bytes) = cf.value.as_bytes()
                            && let Some(cat) = decode_context_category(cat_bytes, depth + 2)
                        {
                            categories.push(cat);
                            saw_any = true;
                        }
                    }
                }
            }
            4 => {
                if let Some(v) = f.value.as_u64() {
                    max_tokens = v;
                    saw_any = true;
                }
            }
            _ => {}
        }
    }

    saw_any.then_some(ContextWindowUsage {
        used_tokens,
        max_tokens,
        categories,
    })
}

fn decode_context_category(bytes: &[u8], depth: usize) -> Option<ContextCategoryUsage> {
    let mut label = String::new();
    let mut tokens: u64 = 0;
    let mut children: Vec<ContextCategoryUsage> = Vec::new();

    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => {
                if let Some(s) = f.value.as_string_lossy() {
                    label = s.trim().to_string();
                }
            }
            4 => {
                if let Some(v) = f.value.as_u64() {
                    tokens = v;
                }
            }
            5 => {
                if let Some(child_bytes) = f.value.as_bytes()
                    && let Some(child) = decode_context_category(child_bytes, depth + 1)
                {
                    children.push(child);
                }
            }
            _ => {}
        }
    }

    if tokens == 0 && children.is_empty() {
        None
    } else {
        Some(ContextCategoryUsage {
            label: Arc::from(label),
            tokens,
            children,
        })
    }
}

/// Decodes a `ModelUsage` protobuf message.
pub fn decode_model_usage(bytes: &[u8], depth: usize) -> DecodedModelUsage {
    let mut u = DecodedModelUsage::default();

    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => {
                if let Some(v) = f.value.as_u64()
                    && v > 0
                {
                    u.model_enum = u32::try_from(v).ok();
                }
            }
            2 => {
                if let Some(v) = f.value.as_u64() {
                    u.uncached_input = v;
                    u.has_any_usage_field = true;
                }
            }
            3 => {
                if let Some(v) = f.value.as_u64() {
                    u.output_tokens = v;
                    u.has_any_usage_field = true;
                }
            }
            4 => {
                if let Some(v) = f.value.as_u64() {
                    u.cache_write = v;
                    u.has_any_usage_field = true;
                }
            }
            5 => {
                if let Some(v) = f.value.as_u64() {
                    u.cache_read = v;
                    u.has_any_usage_field = true;
                }
            }
            6 => match f.value {
                WireValue::Bytes(b) => {
                    let s = String::from_utf8_lossy(b);
                    let t = s.trim();
                    if !t.is_empty() {
                        u.api_provider = Some(t.to_string());
                    }
                }
                WireValue::Varint(v) if v > 0 => {
                    u.api_provider = Some(format_api_provider_enum(v));
                }
                _ => {}
            },
            7 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    u.provider_response_id.get_or_insert_with(|| s.to_string());
                }
            }
            9 => {
                if let Some(v) = f.value.as_u64() {
                    u.thinking_tokens = v;
                    u.has_any_usage_field = true;
                }
            }
            10 => {
                if let Some(v) = f.value.as_u64() {
                    u.response_tokens = v;
                    u.has_any_usage_field = true;
                }
            }
            11 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    u.provider_response_id = Some(s.to_string());
                }
            }
            12 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    u.provider_request_id = Some(s.to_string());
                }
            }
            13 => match f.value {
                WireValue::Bytes(b) => {
                    let s = String::from_utf8_lossy(b);
                    let t = s.trim();
                    if !t.is_empty() {
                        u.service_tier = Some(t.to_string());
                    }
                }
                WireValue::Varint(v) if v > 0 => {
                    u.service_tier = Some(format!("tier#{v}"));
                }
                _ => {}
            },
            _ => {}
        }
    }

    u
}

fn format_api_provider_enum(v: u64) -> String {
    match v {
        1 => "google".to_string(),
        2 => "anthropic".to_string(),
        3 => "openai".to_string(),
        4 => "vertex".to_string(),
        other => format!("provider#{other}"),
    }
}

/// Decodes `steps.metadata` (or fallback `step_payload.#5`) for timestamps and checkpoint usage.
pub fn decode_step_metadata(bytes: &[u8], depth: usize) -> DecodedStepMetadata {
    let mut out = DecodedStepMetadata::default();
    let mut usage_fallback_28: Option<DecodedModelUsage> = None;

    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => {
                if let Some(b) = f.value.as_bytes() {
                    out.created_ms = decode_timestamp_ms(b, depth + 1);
                }
            }
            6 => {
                if let Some(b) = f.value.as_bytes() {
                    out.viewable_ms = decode_timestamp_ms(b, depth + 1);
                }
            }
            7 => {
                if let Some(b) = f.value.as_bytes() {
                    out.finished_ms = decode_timestamp_ms(b, depth + 1);
                }
            }
            8 => {
                if let Some(b) = f.value.as_bytes() {
                    out.completed_ms = decode_timestamp_ms(b, depth + 1);
                }
            }
            9 => {
                if let Some(b) = f.value.as_bytes() {
                    let u = decode_model_usage(b, depth + 1);
                    if u.has_any_usage_field {
                        out.checkpoint_usage = Some(u);
                    }
                }
            }
            28 => {
                if let Some(b) = f.value.as_bytes() {
                    for sub in iter_fields(b, depth + 1) {
                        if sub.field_number == 2
                            && let Some(u_bytes) = sub.value.as_bytes()
                        {
                            let u = decode_model_usage(u_bytes, depth + 2);
                            if u.has_any_usage_field {
                                usage_fallback_28 = Some(u);
                            }
                        }
                    }
                }
            }
            32 => {
                if let Some(b) = f.value.as_bytes() {
                    out.started_ms = decode_timestamp_ms(b, depth + 1);
                }
            }
            35 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.checkpoint_request_id = Some(s.to_string());
                }
            }
            _ => {}
        }
    }

    if out.checkpoint_usage.is_none() {
        out.checkpoint_usage = usage_fallback_28;
    }

    out
}

/// Extracts fallback metadata submessage `.5` from `step_payload` and checks compaction marker `.30.5`.
pub fn inspect_step_payload(bytes: &[u8]) -> (Option<DecodedStepMetadata>, bool) {
    let mut fallback_meta = None;
    let mut compaction_marker_30_5 = false;

    for f in iter_fields(bytes, 0) {
        match f.field_number {
            5 => {
                if let Some(m_bytes) = f.value.as_bytes() {
                    fallback_meta = Some(decode_step_metadata(m_bytes, 1));
                }
            }
            30 => {
                if let Some(cp_bytes) = f.value.as_bytes() {
                    for cf in iter_fields(cp_bytes, 1) {
                        if cf.field_number == 5 {
                            match cf.value {
                                WireValue::Bytes(b) if !b.is_empty() => {
                                    compaction_marker_30_5 = true;
                                }
                                WireValue::Varint(v) if v != 0 => {
                                    compaction_marker_30_5 = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    (fallback_meta, compaction_marker_30_5)
}

/// Decodes `trajectory_metadata_blob` (`id = 'main'`) for workspace URI, git root, repo name, git branch, and created timestamp.
pub fn decode_trajectory_metadata_blob(bytes: &[u8]) -> DecodedTrajectoryMetadata {
    let mut out = DecodedTrajectoryMetadata::default();
    let mut fallback_uris: Vec<String> = Vec::new();

    for f in iter_fields(bytes, 0) {
        match f.field_number {
            1 => {
                if let Some(ws_bytes) = f.value.as_bytes() {
                    let mut folder_uri = None;
                    let mut git_root_uri = None;
                    let mut repo_name = None;
                    let mut git_branch = None;

                    for wf in iter_fields(ws_bytes, 1) {
                        match wf.field_number {
                            1 => {
                                if let Some(s) =
                                    wf.value.as_str().map(str::trim).filter(|s| !s.is_empty())
                                {
                                    folder_uri = Some(decode_file_uri_to_native_path(s));
                                }
                            }
                            2 => {
                                if let Some(s) =
                                    wf.value.as_str().map(str::trim).filter(|s| !s.is_empty())
                                {
                                    git_root_uri = Some(decode_file_uri_to_native_path(s));
                                }
                            }
                            3 => {
                                if let Some(repo_bytes) = wf.value.as_bytes() {
                                    for rf in iter_fields(repo_bytes, 2) {
                                        if rf.field_number == 1
                                            && let Some(s) = rf
                                                .value
                                                .as_str()
                                                .map(str::trim)
                                                .filter(|s| !s.is_empty())
                                        {
                                            repo_name = Some(s.to_string());
                                        }
                                    }
                                }
                            }
                            4 => {
                                if let Some(s) =
                                    wf.value.as_str().map(str::trim).filter(|s| !s.is_empty())
                                {
                                    git_branch = Some(s.to_string());
                                }
                            }
                            _ => {}
                        }
                    }

                    if out.workspace_path.is_none() {
                        out.workspace_path = folder_uri.or_else(|| git_root_uri.clone());
                    }
                    if out.git_root.is_none() {
                        out.git_root = git_root_uri;
                    }
                    if out.repo_name.is_none() {
                        out.repo_name = repo_name;
                    }
                    if out.git_branch.is_none() {
                        out.git_branch = git_branch;
                    }
                }
            }
            2 => {
                if let Some(ts_bytes) = f.value.as_bytes() {
                    out.created_ms = decode_timestamp_ms(ts_bytes, 1);
                }
            }
            7 => {
                if let Some(s) = f.value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    fallback_uris.push(decode_file_uri_to_native_path(s));
                }
            }
            _ => {}
        }
    }

    if out.workspace_path.is_none() {
        out.workspace_path = fallback_uris.into_iter().next();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto_wire::encode;

    #[test]
    fn decodes_full_gen_metadata_with_packed_steps_usage_timing_context_and_kv() {
        // Build ModelUsage (.1.4)
        let mut usage = Vec::new();
        encode::push_varint_field(&mut usage, 1, 1535);
        encode::push_varint_field(&mut usage, 2, 1_500);
        encode::push_varint_field(&mut usage, 3, 900);
        encode::push_varint_field(&mut usage, 4, 200);
        encode::push_varint_field(&mut usage, 5, 12_000);
        encode::push_varint_field(&mut usage, 6, 1);
        encode::push_string_field(&mut usage, 11, "resp-abc");
        encode::push_string_field(&mut usage, 12, "req-xyz");
        encode::push_varint_field(&mut usage, 9, 600);
        encode::push_varint_field(&mut usage, 10, 350); // 600 + 350 = 950 > 900 -> effective_output = 950

        // Context window (.1.9.10)
        let mut cat = Vec::new();
        encode::push_string_field(&mut cat, 1, "System Prompt");
        encode::push_varint_field(&mut cat, 4, 4200);
        let mut cat_wrap = Vec::new();
        encode::push_bytes_field(&mut cat_wrap, 1, &cat);
        let mut cw = Vec::new();
        encode::push_varint_field(&mut cw, 1, 13_700);
        encode::push_bytes_field(&mut cw, 3, &cat_wrap);
        encode::push_varint_field(&mut cw, 4, 1_000_000);

        let mut meta9 = Vec::new();
        let ts = encode::encode_timestamp(1_778_400_000, 500_000_000);
        encode::push_bytes_field(&mut meta9, 4, &ts);
        encode::push_bytes_field(&mut meta9, 10, &cw);

        let mut retry_err = Vec::new();
        encode::push_string_field(&mut retry_err, 3, "429 rate limit");

        let mut kv_sub = Vec::new();
        encode::push_string_field(&mut kv_sub, 1, "subagent_type");
        encode::push_string_field(&mut kv_sub, 2, "research");

        let mut kv_parent = Vec::new();
        encode::push_string_field(&mut kv_parent, 1, "parent_cascade_id");
        encode::push_string_field(&mut kv_parent, 2, "parent-conv-1");

        let mut chat = Vec::new();
        encode::push_varint_field(&mut chat, 3, 1535);
        encode::push_bytes_field(&mut chat, 4, &usage);
        encode::push_bytes_field(&mut chat, 9, &meta9);
        encode::push_bytes_field(&mut chat, 11, &encode::encode_duration(1, 250_000_000));
        encode::push_bytes_field(&mut chat, 12, &encode::encode_duration(4, 500_000_000));
        encode::push_varint_field(&mut chat, 14, 1);
        encode::push_bytes_field(&mut chat, 17, &retry_err);
        encode::push_string_field(&mut chat, 19, "gemini-4-neon-control");
        encode::push_bytes_field(&mut chat, 20, &kv_sub);
        encode::push_bytes_field(&mut chat, 20, &kv_parent);
        encode::push_string_field(&mut chat, 21, "Gemini 4 Neon (XHigh)");
        encode::push_string_field(&mut chat, 22, "models/gemini-4-neon-control");

        let mut gen_blob = Vec::new();
        encode::push_bytes_field(&mut gen_blob, 1, &chat);
        encode::push_packed_varints_field(&mut gen_blob, 2, &[4, 5, 6]);
        encode::push_string_field(&mut gen_blob, 4, "exec-001");

        let dec = decode_gen_metadata(&gen_blob);
        assert_eq!(dec.model_enum, Some(1535));
        assert_eq!(dec.model_name.as_deref(), Some("Gemini 4 Neon (XHigh)"));
        assert_eq!(dec.response_model.as_deref(), Some("gemini-4-neon-control"));
        assert_eq!(dec.ttft_ms, Some(1_250));
        assert_eq!(dec.streaming_ms, Some(4_500));
        assert_eq!(dec.retries, 1);
        assert_eq!(dec.retry_errors, vec!["429 rate limit"]);
        assert_eq!(dec.step_indices, vec![4, 5, 6]);
        assert_eq!(dec.execution_id.as_deref(), Some("exec-001"));
        assert_eq!(
            dec.kv.get("subagent_type").map(String::as_str),
            Some("research")
        );
        assert_eq!(
            dec.kv.get("parent_cascade_id").map(String::as_str),
            Some("parent-conv-1")
        );

        let norm = dec.usage.unwrap().to_normalized();
        assert_eq!(norm.uncached_input, 1_500);
        assert_eq!(norm.cache_read, 12_000);
        assert_eq!(norm.cache_write, 200);
        assert_eq!(norm.output_tokens, 950);
        assert_eq!(norm.thinking_tokens, 600);
        assert_eq!(norm.visible_output_tokens, 350);
        assert_eq!(norm.total_tokens(), 14_650);

        let cw_out = dec.context_window.unwrap();
        assert_eq!(cw_out.used_tokens, 13_700);
        assert_eq!(cw_out.max_tokens, 1_000_000);
        assert_eq!(cw_out.categories[0].label.as_ref(), "System Prompt");
    }

    #[test]
    fn context_window_prunes_zero_token_empty_leaves_while_preserving_positive_descendants() {
        // 1. Direct zero-token leaf -> pruned
        let mut zero_leaf = Vec::new();
        encode::push_string_field(&mut zero_leaf, 1, "Unused MCP Tools");
        encode::push_varint_field(&mut zero_leaf, 4, 0);

        // 2. Zero-token parent with ONLY zero-token children -> pruned bottom-up
        let mut zero_grandchild = Vec::new();
        encode::push_string_field(&mut zero_grandchild, 1, "Empty Sub");
        encode::push_varint_field(&mut zero_grandchild, 4, 0);
        let mut zero_parent_all_empty = Vec::new();
        encode::push_string_field(&mut zero_parent_all_empty, 1, "Empty Container");
        encode::push_varint_field(&mut zero_parent_all_empty, 4, 0);
        encode::push_bytes_field(&mut zero_parent_all_empty, 5, &zero_grandchild);

        // 3. Zero-token parent with one zero child + one positive child -> parent preserved with only positive child
        let mut pos_child = Vec::new();
        encode::push_string_field(&mut pos_child, 1, "Active File");
        encode::push_varint_field(&mut pos_child, 4, 3_200);
        let mut parent_with_pos = Vec::new();
        encode::push_string_field(&mut parent_with_pos, 1, "Workspace Context");
        encode::push_varint_field(&mut parent_with_pos, 4, 0);
        encode::push_bytes_field(&mut parent_with_pos, 5, &zero_grandchild);
        encode::push_bytes_field(&mut parent_with_pos, 5, &pos_child);

        // 4. Positive top-level category -> preserved in order
        let mut pos_top = Vec::new();
        encode::push_string_field(&mut pos_top, 1, "System Prompt");
        encode::push_varint_field(&mut pos_top, 4, 1_500);

        let mut cat_wrap = Vec::new();
        encode::push_bytes_field(&mut cat_wrap, 1, &zero_leaf);
        encode::push_bytes_field(&mut cat_wrap, 1, &zero_parent_all_empty);
        encode::push_bytes_field(&mut cat_wrap, 1, &parent_with_pos);
        encode::push_bytes_field(&mut cat_wrap, 1, &pos_top);

        let mut cw = Vec::new();
        encode::push_varint_field(&mut cw, 1, 4_700);
        encode::push_bytes_field(&mut cw, 3, &cat_wrap);
        encode::push_varint_field(&mut cw, 4, 200_000);

        let decoded = decode_context_window(&cw, 0).expect("context window");
        assert_eq!(decoded.used_tokens, 4_700);
        assert_eq!(decoded.max_tokens, 200_000);
        assert_eq!(decoded.categories.len(), 2);
        assert_eq!(decoded.categories[0].label.as_ref(), "Workspace Context");
        assert_eq!(decoded.categories[0].tokens, 0);
        assert_eq!(decoded.categories[0].children.len(), 1);
        assert_eq!(
            decoded.categories[0].children[0].label.as_ref(),
            "Active File"
        );
        assert_eq!(decoded.categories[0].children[0].tokens, 3_200);
        assert_eq!(decoded.categories[1].label.as_ref(), "System Prompt");
        assert_eq!(decoded.categories[1].tokens, 1_500);
    }
}
