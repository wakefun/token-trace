use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use token_trace_core::{
    HARNESS_CATALOG, HarnessDescriptor, HarnessId, RawRequestRecord, SessionMetadata, SubSource,
};

use crate::safe_sqlite::StagingBudget;

/// Discovered local root directory for an active AI Harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRoot {
    pub harness: HarnessId,
    pub sub_source: SubSource,
    pub root_path: PathBuf,
}

/// Kind of local artifact discovered under a harness root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceKind {
    ConversationDb,
    FallbackTranscript { db_exists: bool },
    SummariesProto,
    SummariesDb,
    AnnotationPbtxt,
}

/// Stable file fingerprint used for `O(dirty_files)` incremental caching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SourceFingerprint {
    pub size: u64,
    pub mtime_ns: i64,
    pub wal_size: u64,
    pub wal_mtime_ns: i64,
    pub change_counter: u32,
    pub version_valid_for: u32,
}

/// Concrete local telemetry artifact scheduled for incremental cache check / parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSource {
    pub harness: HarnessId,
    pub sub_source: SubSource,
    pub kind: SourceKind,
    pub conversation_id: Option<String>,
    pub path: PathBuf,
    pub canonical_path: String,
    pub root_path: PathBuf,
    pub fingerprint: SourceFingerprint,
}

/// Parent-child conversation link extracted from summary stores (used for `/btw` title joins).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentLinkRecord {
    pub child_conversation_id: String,
    pub parent_conversation_id: String,
    pub agent_name: Option<String>,
}

/// Cacheable per-file parse output emitted by `HarnessProvider::parse_source`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceParseOutput {
    pub requests: Vec<Arc<RawRequestRecord>>,
    pub sessions: Vec<SessionMetadata>,
    pub parent_links: Vec<ParentLinkRecord>,
    /// Extracted `/btw` side-question titles indexed by child conversation ID (or parent-extracted map).
    pub btw_titles: HashMap<String, String>,
    /// Optional fallback titles extracted from first `USER_INPUT` in `transcript.jsonl`.
    pub fallback_titles: HashMap<String, String>,
    /// Conversation IDs whose primary `.db` failed to parse so fallback transcript records may be activated.
    pub failed_db_conversations: Vec<String>,
    pub diagnostics: Vec<String>,
    pub was_staged: bool,
}

/// Result after merging all cached/parsed `SourceParseOutput` entries for a provider.
#[derive(Debug, Clone, Default)]
pub struct ProviderFinalizeResult {
    pub requests: Vec<Arc<RawRequestRecord>>,
    pub sessions: HashMap<Arc<str>, SessionMetadata>,
    pub diagnostics: Vec<String>,
}

/// Pluggable local AI Harness provider contract.
///
/// Adding support for any of the remaining 24 cataloged harnesses in v0.2+ requires only
/// implementing this trait and registering it in `ProviderRegistry::with_default_providers()`.
pub trait HarnessProvider: Send + Sync {
    fn harness_id(&self) -> HarnessId;

    fn descriptor(&self) -> &'static HarnessDescriptor {
        self.harness_id().descriptor()
    }

    /// Discovers existing local data roots for this harness (plus any user-configured custom paths).
    fn discover_roots(&self, custom_paths: &[PathBuf]) -> Vec<DiscoveredRoot>;

    /// Enumerates telemetry source artifacts inside `roots` with current fingerprints.
    fn discover_sources(&self, roots: &[DiscoveredRoot]) -> Vec<DiscoveredSource>;

    /// Parses one dirty/uncached artifact strictly read-only without mutating the watched directory.
    fn parse_source(
        &self,
        source: &DiscoveredSource,
        staging_budget: Option<&StagingBudget>,
    ) -> SourceParseOutput;

    /// Merges session metadata across sources, resolves `/btw` titles, deduplicates requests across
    /// copies/roots, and suppresses archived parent fork subsets.
    fn finalize_and_deduplicate(&self, outputs: &[&SourceParseOutput]) -> ProviderFinalizeResult;
}

/// Central registry managing active providers alongside the full 25-harness catalog.
pub struct ProviderRegistry {
    providers: Vec<Arc<dyn HarnessProvider>>,
}

impl ProviderRegistry {
    pub fn empty() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    pub fn register(&mut self, provider: Arc<dyn HarnessProvider>) {
        self.providers.push(provider);
    }

    pub fn active_providers(&self) -> &[Arc<dyn HarnessProvider>] {
        &self.providers
    }

    pub fn provider(&self, id: HarnessId) -> Option<&Arc<dyn HarnessProvider>> {
        self.providers.iter().find(|p| p.harness_id() == id)
    }

    /// Returns all 25 catalog descriptors from `README.md` (1 active + 24 planned in v0.1).
    pub fn catalog(&self) -> &'static [HarnessDescriptor] {
        HARNESS_CATALOG
    }
}
