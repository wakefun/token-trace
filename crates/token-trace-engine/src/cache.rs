use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use token_trace_core::HarnessId;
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

/// Versioned persistent incremental disk index cache (`%LOCALAPPDATA%\token-trace\index-v1.bin`).
#[derive(Debug, Clone, Default)]
pub struct DiskIndexCache {
    pub entries: HashMap<String, CachedSourceEntry>,
    pub loaded_from_disk: bool,
}

impl DiskIndexCache {
    pub fn index_file_path(cache_dir: &Path) -> PathBuf {
        cache_dir.join(INDEX_CACHE_FILENAME)
    }

    /// Loads `index-v1.bin` if it exists and matches `CACHE_MAGIC` + `CACHE_SCHEMA_VERSION`.
    /// Returns an empty cache on version mismatch or corruption so the coordinator rebuilds cleanly.
    pub fn load(path: &Path) -> Self {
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
        match bincode::deserialize_from::<_, HashMap<String, CachedSourceEntry>>(reader) {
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
        let req = RawRequestRecord {
            event_id: "ev-cache-1".to_string(),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: "conv-1".to_string(),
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
            requested_model: "Gemini Neon (XHigh)".to_string(),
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
            source_path: "conv-1.db".to_string(),
            from_fallback: false,
        };
        cache.entries.insert(
            "conv-1.db".to_string(),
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
        let loaded = DiskIndexCache::load(&cache_path);
        assert!(loaded.loaded_from_disk);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries["conv-1.db"].fingerprint, fp);
        assert_eq!(loaded.entries["conv-1.db"].output.requests.len(), 1);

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
}
