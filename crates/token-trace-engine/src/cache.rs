use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bincode::Options;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use token_trace_core::{
    HarnessId, StringPool, compact_raw_request_in_place, intern_session_metadata_in_place,
};
use token_trace_providers::{SourceFingerprint, SourceParseOutput};

use crate::settings::atomic_replace_file;

pub const CACHE_MAGIC: &[u8; 4] = b"TTRC";
pub const CACHE_SCHEMA_VERSION: u32 = 1;
pub const INDEX_CACHE_FILENAME: &str = "index-v1.bin";

/// Cached parse result for one canonical local telemetry artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedSourceEntry {
    pub harness: HarnessId,
    pub fingerprint: SourceFingerprint,
    pub output: SourceParseOutput,
}

/// Compacts every `RawRequestRecord` and `SessionMetadata` inside a `CachedSourceEntry` against
/// `pool`: interns Layer A strings, coalesces Layer B `event_id == provider_request_id`, prunes
/// legacy zero-token empty context leaves, drops legacy `step_indices` allocations, and
/// pre-canonicalizes `requested_model`.
pub(crate) fn compact_cached_entry_in_place(entry: &mut CachedSourceEntry, pool: &mut StringPool) {
    for req in &mut entry.output.requests {
        compact_raw_request_in_place(Arc::make_mut(req), pool);
    }
    for sess in &mut entry.output.sessions {
        intern_session_metadata_in_place(sess, pool);
    }
}

struct PooledEntriesSeed<'a> {
    pool: &'a mut StringPool,
}

impl<'de> DeserializeSeed<'de> for PooledEntriesSeed<'_> {
    type Value = HashMap<Arc<str>, CachedSourceEntry>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EntriesVisitor<'a> {
            pool: &'a mut StringPool,
        }

        impl<'de> Visitor<'de> for EntriesVisitor<'_> {
            type Value = HashMap<Arc<str>, CachedSourceEntry>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of cached source paths to CachedSourceEntry")
            }

            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut map = HashMap::with_capacity(access.size_hint().unwrap_or(0));
                while let Some((raw_key, mut entry)) =
                    access.next_entry::<String, CachedSourceEntry>()?
                {
                    let key = self.pool.intern(&raw_key);
                    compact_cached_entry_in_place(&mut entry, self.pool);
                    map.insert(key, entry);
                }
                Ok(map)
            }
        }

        deserializer.deserialize_map(EntriesVisitor { pool: self.pool })
    }
}

/// Versioned persistent incremental disk index cache (`%LOCALAPPDATA%\token-trace\index-v1.bin`).
#[derive(Debug, Clone, Default)]
pub struct DiskIndexCache {
    pub entries: HashMap<Arc<str>, CachedSourceEntry>,
    pub loaded_from_disk: bool,
}

impl DiskIndexCache {
    pub fn index_file_path(cache_dir: &Path) -> PathBuf {
        cache_dir.join(INDEX_CACHE_FILENAME)
    }

    /// Loads `index-v1.bin` using an ephemeral local [`StringPool`].
    /// Returns an empty cache on version mismatch or corruption so the coordinator rebuilds cleanly.
    pub fn load(path: &Path) -> Self {
        let mut pool = StringPool::new();
        Self::load_with_pool(path, &mut pool)
    }

    /// Streams `index-v1.bin` entry-by-entry directly into `pool`, preserving 100% `bincode 1.3`
    /// schema-v1 wire compatibility (`with_fixint_encoding().allow_trailing_bytes()`) while
    /// deduplicating Layer A strings, coalescing Layer B IDs, pruning legacy zero-token context
    /// leaves, releasing `step_indices` capacity, and pre-canonicalizing `requested_model`.
    pub fn load_with_pool(path: &Path, pool: &mut StringPool) -> Self {
        let Ok(file) = File::open(path) else {
            return Self::default();
        };
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut header = [0u8; 8];
        if reader.read_exact(&mut header).is_err() {
            return Self::default();
        }
        if &header[0..4] != CACHE_MAGIC {
            return Self::default();
        }
        let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        if version != CACHE_SCHEMA_VERSION {
            return Self::default();
        }
        match bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .deserialize_from_seed(PooledEntriesSeed { pool }, reader)
        {
            Ok(entries) => Self {
                entries,
                loaded_from_disk: true,
            },
            Err(_) => Self::default(),
        }
    }

    /// Persists the index cache atomically via `.tmp` write and rename.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("bin.tmp");
        {
            let file = File::create(&tmp)?;
            let mut writer = BufWriter::with_capacity(256 * 1024, file);
            writer.write_all(CACHE_MAGIC)?;
            writer.write_all(&CACHE_SCHEMA_VERSION.to_le_bytes())?;
            bincode::serialize_into(&mut writer, &self.entries)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            writer.flush()?;
        }
        atomic_replace_file(&tmp, path)
    }

    /// Removes the local index cache file and clears in-memory entries.
    pub fn reset(&mut self, path: &Path) -> io::Result<()> {
        self.entries.clear();
        self.loaded_from_disk = false;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_trace_core::{
        NormalizedTokenUsage, RawRequestRecord, RequestScope, RequestStatus, SubSource,
        TimingMetrics,
    };
    use token_trace_providers::ParentLinkRecord;

    #[test]
    fn disk_cache_round_trips_invalidates_on_schema_mismatch_and_resets() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = DiskIndexCache::index_file_path(dir.path());

        let mut cache = DiskIndexCache::default();
        let fp = SourceFingerprint {
            size: 4096,
            mtime_ns: 123_456_789,
            wal_size: 32,
            wal_mtime_ns: 123_456_789,
            change_counter: 7,
            version_valid_for: 7,
        };
        let req = Arc::new(RawRequestRecord {
            event_id: Arc::from("ev-cache-1"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-1"),
            execution_id: None,
            provider_request_id: None,
            provider_response_id: None,
            gen_index: 0,
            timestamp_ms: 1_760_000_000_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: None,
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Gemini Neon (XHigh)"),
            model_enum: Some(1535),
            response_model: None,
            response_model_full: None,
            api_provider: None,
            service_tier: None,
            tokens: NormalizedTokenUsage::from_raw(100, 900, 0, 200, 100, 100, true),
            timing: TimingMetrics::default(),
            context_window: None,
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![1],
            source_path: Arc::from("conv-1.db"),
            from_fallback: false,
        });
        cache.entries.insert(
            Arc::from("conv-1.db"),
            CachedSourceEntry {
                harness: HarnessId::GoogleAntigravity,
                fingerprint: fp,
                output: SourceParseOutput {
                    requests: vec![req],
                    ..Default::default()
                },
            },
        );

        cache.save_atomic(&cache_path).unwrap();
        let mut pool = StringPool::new();
        let loaded = DiskIndexCache::load_with_pool(&cache_path, &mut pool);
        assert!(loaded.loaded_from_disk);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries["conv-1.db"].fingerprint, fp);
        assert_eq!(loaded.entries["conv-1.db"].output.requests.len(), 1);
        assert!(
            loaded.entries["conv-1.db"].output.requests[0]
                .step_indices
                .is_empty()
        );
        assert_eq!(
            loaded.entries["conv-1.db"].output.requests[0]
                .step_indices
                .capacity(),
            0
        );

        // Corrupt schema version -> must cleanly invalidate to empty cache
        let mut raw = std::fs::read(&cache_path).unwrap();
        raw[4..8].copy_from_slice(&(CACHE_SCHEMA_VERSION + 1).to_le_bytes());
        std::fs::write(&cache_path, &raw).unwrap();
        let mismatched = DiskIndexCache::load(&cache_path);
        assert!(!mismatched.loaded_from_disk);
        assert!(mismatched.entries.is_empty());

        // Reset removes the file cleanly
        cache.reset(&cache_path).unwrap();
        assert!(!cache_path.exists());
    }

    #[test]
    fn streaming_load_with_pool_reads_legacy_string_bincode_v1_interns_and_prunes() {
        // Exact pre-optimization String-based layout of `index-v1.bin` entries
        #[derive(Serialize, Deserialize)]
        struct LegacyContextCategoryUsage {
            label: String,
            tokens: u64,
            children: Vec<LegacyContextCategoryUsage>,
        }
        #[derive(Serialize, Deserialize)]
        struct LegacyContextWindowUsage {
            used_tokens: u64,
            max_tokens: u64,
            categories: Vec<LegacyContextCategoryUsage>,
        }
        #[derive(Serialize, Deserialize)]
        struct LegacySessionMetadata {
            conversation_id: String,
            harness: Option<HarnessId>,
            sub_source: Option<SubSource>,
            title: Option<String>,
            workspace_path: Option<String>,
            git_root: Option<String>,
            repo_name: Option<String>,
            project_label: Option<String>,
            git_branch: Option<String>,
            parent_conversation_id: Option<String>,
            root_conversation_id: Option<String>,
            fork_source_conversation_id: Option<String>,
            subagent_type: Option<String>,
            created_at_ms: Option<i64>,
            updated_at_ms: Option<i64>,
            source_path: String,
        }
        #[derive(Serialize, Deserialize)]
        struct LegacyRawRequestRecord {
            event_id: String,
            harness: HarnessId,
            sub_source: SubSource,
            conversation_id: String,
            execution_id: Option<String>,
            provider_request_id: Option<String>,
            provider_response_id: Option<String>,
            gen_index: u32,
            timestamp_ms: i64,
            scope: RequestScope,
            subagent_type: Option<String>,
            cascade_id: Option<String>,
            parent_cascade_id: Option<String>,
            root_cascade_id: Option<String>,
            fork_source_cascade_id: Option<String>,
            requested_model: String,
            model_enum: Option<u32>,
            response_model: Option<String>,
            response_model_full: Option<String>,
            api_provider: Option<String>,
            service_tier: Option<String>,
            tokens: NormalizedTokenUsage,
            timing: TimingMetrics,
            context_window: Option<LegacyContextWindowUsage>,
            status: RequestStatus,
            retries: u32,
            error: Option<String>,
            retry_errors: Vec<String>,
            step_indices: Vec<u32>,
            source_path: String,
            from_fallback: bool,
        }
        #[derive(Serialize, Deserialize)]
        struct LegacySourceParseOutput {
            requests: Vec<LegacyRawRequestRecord>,
            sessions: Vec<LegacySessionMetadata>,
            parent_links: Vec<ParentLinkRecord>,
            btw_titles: HashMap<String, String>,
            fallback_titles: HashMap<String, String>,
            failed_db_conversations: Vec<String>,
            diagnostics: Vec<String>,
            was_staged: bool,
        }
        #[derive(Serialize, Deserialize)]
        struct LegacyCachedSourceEntry {
            harness: HarnessId,
            fingerprint: SourceFingerprint,
            output: LegacySourceParseOutput,
        }

        let make_legacy_entry = |conv: &str, event: &str, path: &str| LegacyCachedSourceEntry {
            harness: HarnessId::GoogleAntigravity,
            fingerprint: SourceFingerprint::default(),
            output: LegacySourceParseOutput {
                requests: vec![LegacyRawRequestRecord {
                    event_id: event.to_string(),
                    harness: HarnessId::GoogleAntigravity,
                    sub_source: SubSource::Desktop,
                    conversation_id: conv.to_string(),
                    execution_id: Some("exec-shared".to_string()),
                    provider_request_id: Some(event.to_string()),
                    provider_response_id: Some(format!("resp-{event}")),
                    gen_index: 0,
                    timestamp_ms: 1_760_000_000_000,
                    scope: RequestScope::Primary,
                    subagent_type: None,
                    cascade_id: Some(conv.to_string()),
                    parent_cascade_id: None,
                    root_cascade_id: None,
                    fork_source_cascade_id: None,
                    requested_model: "Gemini 4 Argon (Extra High)".to_string(),
                    model_enum: Some(1417),
                    response_model: Some("gemini-4-argon".to_string()),
                    response_model_full: Some("models/gemini-4-argon".to_string()),
                    api_provider: Some("google".to_string()),
                    service_tier: Some("priority".to_string()),
                    tokens: NormalizedTokenUsage::from_raw(500, 4500, 0, 300, 100, 200, true),
                    timing: TimingMetrics::default(),
                    context_window: Some(LegacyContextWindowUsage {
                        used_tokens: 5000,
                        max_tokens: 1_000_000,
                        categories: vec![
                            LegacyContextCategoryUsage {
                                label: "Zero Leaf".to_string(),
                                tokens: 0,
                                children: vec![],
                            },
                            LegacyContextCategoryUsage {
                                label: "System Prompt".to_string(),
                                tokens: 5000,
                                children: vec![],
                            },
                        ],
                    }),
                    status: RequestStatus::Success,
                    retries: 0,
                    error: None,
                    retry_errors: vec![],
                    step_indices: vec![1, 2, 3, 4],
                    source_path: path.to_string(),
                    from_fallback: false,
                }],
                sessions: vec![LegacySessionMetadata {
                    conversation_id: conv.to_string(),
                    harness: Some(HarnessId::GoogleAntigravity),
                    sub_source: Some(SubSource::Desktop),
                    title: Some("Shared Session".to_string()),
                    workspace_path: Some("/work/token-trace".to_string()),
                    git_root: Some("/work/token-trace".to_string()),
                    repo_name: Some("token-trace".to_string()),
                    project_label: None,
                    git_branch: Some("main".to_string()),
                    parent_conversation_id: None,
                    root_conversation_id: None,
                    fork_source_conversation_id: None,
                    subagent_type: None,
                    created_at_ms: Some(1_760_000_000_000),
                    updated_at_ms: Some(1_760_000_000_000),
                    source_path: path.to_string(),
                }],
                parent_links: vec![],
                btw_titles: HashMap::new(),
                fallback_titles: HashMap::new(),
                failed_db_conversations: vec![],
                diagnostics: vec![],
                was_staged: false,
            },
        };

        let mut legacy_entries = HashMap::new();
        legacy_entries.insert(
            "conv-a.db".to_string(),
            make_legacy_entry("conv-a", "uuid-a", "conv-a.db"),
        );
        legacy_entries.insert(
            "conv-b.db".to_string(),
            make_legacy_entry("conv-b", "uuid-b", "conv-b.db"),
        );

        let dir = tempfile::tempdir().unwrap();
        let cache_path = DiskIndexCache::index_file_path(dir.path());
        {
            let file = File::create(&cache_path).unwrap();
            let mut writer = BufWriter::new(file);
            writer.write_all(CACHE_MAGIC).unwrap();
            writer
                .write_all(&CACHE_SCHEMA_VERSION.to_le_bytes())
                .unwrap();
            bincode::serialize_into(&mut writer, &legacy_entries).unwrap();
            writer.flush().unwrap();
        }

        let mut pool = StringPool::new();
        let loaded = DiskIndexCache::load_with_pool(&cache_path, &mut pool);
        assert!(loaded.loaded_from_disk);
        assert_eq!(loaded.entries.len(), 2);

        let req_a = &loaded.entries["conv-a.db"].output.requests[0];
        let req_b = &loaded.entries["conv-b.db"].output.requests[0];
        let sess_a = &loaded.entries["conv-a.db"].output.sessions[0];
        let sess_b = &loaded.entries["conv-b.db"].output.sessions[0];

        // Pre-canonicalized model string & cross-entry Arc::ptr_eq sharing
        assert_eq!(req_a.requested_model.as_ref(), "Gemini Argon (XHigh)");
        assert!(Arc::ptr_eq(&req_a.requested_model, &req_b.requested_model));
        assert!(Arc::ptr_eq(
            req_a.execution_id.as_ref().unwrap(),
            req_b.execution_id.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            req_a.response_model_full.as_ref().unwrap(),
            req_b.response_model_full.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            sess_a.workspace_path.as_ref().unwrap(),
            sess_b.workspace_path.as_ref().unwrap()
        ));

        // Map key shares Arc pointer with source_path inside entry
        let (key_a, _) = loaded.entries.get_key_value("conv-a.db").unwrap();
        assert!(Arc::ptr_eq(key_a, &req_a.source_path));
        assert!(Arc::ptr_eq(key_a, &sess_a.source_path));

        // Layer B intra-record coalescing (NOT pooled in StringPool)
        assert!(Arc::ptr_eq(
            &req_a.event_id,
            req_a.provider_request_id.as_ref().unwrap()
        ));
        assert_eq!(Arc::strong_count(&req_a.event_id), 2);

        // Zero-token leaf pruned & surviving label shared across entries
        let cats_a = &req_a.context_window.as_ref().unwrap().categories;
        let cats_b = &req_b.context_window.as_ref().unwrap().categories;
        assert_eq!(cats_a.len(), 1);
        assert_eq!(cats_a[0].label.as_ref(), "System Prompt");
        assert!(Arc::ptr_eq(&cats_a[0].label, &cats_b[0].label));

        // Legacy step_indices cleared with zero capacity
        assert!(req_a.step_indices.is_empty());
        assert_eq!(req_a.step_indices.capacity(), 0);

        // Also verify reverse bincode 1.3 compatibility: new save_atomic bytes deserialize into Legacy structs!
        let re_saved_path = dir.path().join("resaved-v1.bin");
        loaded.save_atomic(&re_saved_path).unwrap();
        let file = File::open(&re_saved_path).unwrap();
        let mut reader = BufReader::new(file);
        let mut hdr = [0u8; 8];
        reader.read_exact(&mut hdr).unwrap();
        assert_eq!(&hdr[0..4], CACHE_MAGIC);
        assert_eq!(
            u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]),
            CACHE_SCHEMA_VERSION
        );
        let round_tripped: HashMap<String, LegacyCachedSourceEntry> =
            bincode::deserialize_from(reader).expect("new v1 bytes must decode into legacy schema");
        assert_eq!(round_tripped.len(), 2);
        assert_eq!(
            round_tripped["conv-a.db"].output.requests[0].requested_model,
            "Gemini Argon (XHigh)"
        );
    }
}
