//! Pluggable zero-intrusion AI Harness providers and shared local filesystem/SQLite/wire readers.

pub mod antigravity;
pub mod jsonl;
pub mod proto_wire;
pub mod provider;
pub mod safe_fs;
pub mod safe_sqlite;

use std::sync::Arc;

pub use antigravity::GoogleAntigravityProvider;
pub use jsonl::{JsonlScanStats, MAX_JSONL_FILE_BYTES, MAX_JSONL_LINE_BYTES, scan_jsonl_file};
pub use proto_wire::{
    MAX_PROTO_DEPTH, MAX_PROTO_MESSAGE_BYTES, WireField, WireIter, WireValue, decode_duration_ms,
    decode_packed_varints, decode_timestamp_ms, iter_fields,
};
pub use provider::{
    DiscoveredRoot, DiscoveredSource, HarnessProvider, ParentLinkRecord, ProviderFinalizeResult,
    ProviderRegistry, SourceFingerprint, SourceKind, SourceParseOutput,
};
pub use safe_fs::{
    canonical_path_clean, canonical_path_string, copy_file_chunked_shared,
    decode_file_uri_to_native_path, file_size_and_mtime_ns, open_read_shared,
    path_to_sqlite_file_uri, read_bytes_bounded, read_prefix_bytes, strip_windows_verbatim_prefix,
};
pub use safe_sqlite::{
    MAX_SCAN_STAGING_BUDGET_BYTES, MAX_SQL_BLOB_BYTES, MAX_STAGED_DB_BYTES, SafeSqliteError,
    SafeSqliteOutput, SqliteStateProbe, StagedSqliteDir, StagingBudget, WAL_COLD_THRESHOLD_BYTES,
    bounded_blob_sql, open_and_query, probe_sqlite_state, sqlite_sidecar_paths, staging_root_dir,
    sweep_stale_staging_dirs, table_columns, table_exists,
};

/// Creates the default v0.1 `ProviderRegistry` with 1 active provider (`GoogleAntigravity`)
/// alongside the full 25-harness catalog.
pub fn default_provider_registry() -> ProviderRegistry {
    let mut registry = ProviderRegistry::empty();
    registry.register(Arc::new(GoogleAntigravityProvider::new()));
    registry
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_trace_core::{HarnessId, ImplementationStatus};

    #[test]
    fn default_registry_registers_only_antigravity_active_plus_25_catalog() {
        let reg = default_provider_registry();
        assert_eq!(reg.active_providers().len(), 1);
        assert_eq!(
            reg.active_providers()[0].harness_id(),
            HarnessId::GoogleAntigravity
        );
        assert_eq!(reg.catalog().len(), 25);
        assert_eq!(
            reg.catalog()
                .iter()
                .filter(|d| d.status == ImplementationStatus::Active)
                .count(),
            1
        );
    }
}
