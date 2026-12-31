use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use rayon::prelude::*;
use token_trace_core::{
    AnalyticsSnapshot, HarnessId, RawRequestRecord, ScanStats, SessionMetadata, StringPool,
    SubSource, build_snapshot,
};
use token_trace_providers::{
    DiscoveredRoot, DiscoveredSource, ProviderRegistry, SourceParseOutput, StagingBudget,
    canonical_path_clean, default_provider_registry, sweep_stale_staging_dirs,
};

use crate::cache::{CachedSourceEntry, DiskIndexCache, compact_cached_entry_in_place};
use crate::settings::default_app_data_dir;

/// Incremental indexing progress phase reported to the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexPhase {
    Discovering,
    HydratingCache,
    Parsing,
    Finalizing,
    Ready,
}

/// Progress update emitted during indexing scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineProgress {
    pub phase: IndexPhase,
    pub total_sources: usize,
    pub processed_sources: usize,
    pub cached_sources: usize,
    pub parsed_sources: usize,
}

/// Configuration for a `ScanCoordinator`.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub cache_dir: PathBuf,
    pub custom_paths: Vec<PathBuf>,
    /// When `false` (used in isolated tests), skips auto-discovering host default directories
    /// and scans strictly `custom_paths`.
    pub include_default_roots: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            cache_dir: default_app_data_dir(),
            custom_paths: Vec::new(),
            include_default_roots: true,
        }
    }
}

/// Incremental parallel scan coordinator managing disk-cache hydration, `rayon` dirty-file parsing,
/// deduplication, shared string-pool reclamation, and `Arc<AnalyticsSnapshot>` construction.
pub struct ScanCoordinator {
    registry: Arc<ProviderRegistry>,
    string_pool: StringPool,
    cache: DiskIndexCache,
    config: ScanConfig,
    last_roots: Vec<DiscoveredRoot>,
    last_sources: Vec<DiscoveredSource>,
    has_published_snapshot: bool,
    swept_staging: bool,
    cache_dirty: bool,
    first_cache_dirty_at: Option<Instant>,
    last_cache_dirty_at: Option<Instant>,
    last_cache_flush_at: Option<Instant>,
}

impl ScanCoordinator {
    pub fn new(config: ScanConfig) -> Self {
        Self::with_registry(Arc::new(default_provider_registry()), config)
    }

    pub fn with_registry(registry: Arc<ProviderRegistry>, config: ScanConfig) -> Self {
        let mut string_pool = StringPool::new();
        let cache_path = DiskIndexCache::index_file_path(&config.cache_dir);
        let cache = DiskIndexCache::load_with_pool(&cache_path, &mut string_pool);
        Self {
            registry,
            string_pool,
            cache,
            config,
            last_roots: Vec::new(),
            last_sources: Vec::new(),
            has_published_snapshot: false,
            swept_staging: false,
            cache_dirty: false,
            first_cache_dirty_at: None,
            last_cache_dirty_at: None,
            last_cache_flush_at: None,
        }
    }

    pub fn config(&self) -> &ScanConfig {
        &self.config
    }

    pub fn string_pool_len(&self) -> usize {
        self.string_pool.len()
    }

    pub fn has_dirty_cache(&self) -> bool {
        self.cache_dirty
    }

    pub fn first_cache_dirty_at(&self) -> Option<Instant> {
        self.first_cache_dirty_at
    }

    pub fn last_cache_dirty_at(&self) -> Option<Instant> {
        self.last_cache_dirty_at
    }

    pub fn last_cache_flush_at(&self) -> Option<Instant> {
        self.last_cache_flush_at
    }

    /// Synchronously persists deferred in-memory dirty cache updates to `index-v1.bin` and
    /// reclaims any unreferenced strings from [`StringPool`].
    pub fn flush_cache_if_dirty(&mut self) -> std::io::Result<bool> {
        if !self.cache_dirty {
            return Ok(false);
        }
        let cache_path = DiskIndexCache::index_file_path(&self.config.cache_dir);
        self.cache.save_atomic(&cache_path)?;
        self.cache.loaded_from_disk = true;
        self.cache_dirty = false;
        self.first_cache_dirty_at = None;
        self.last_cache_dirty_at = None;
        self.last_cache_flush_at = Some(Instant::now());
        self.string_pool.prune_unreferenced();
        Ok(true)
    }

    pub fn update_custom_paths(&mut self, custom_paths: Vec<PathBuf>) {
        self.config.custom_paths = custom_paths;
    }

    pub fn reset_cache(&mut self) -> std::io::Result<()> {
        self.has_published_snapshot = false;
        self.cache_dirty = false;
        self.first_cache_dirty_at = None;
        self.last_cache_dirty_at = None;
        let cache_path = DiskIndexCache::index_file_path(&self.config.cache_dir);
        let res = self.cache.reset(&cache_path);
        self.string_pool.prune_unreferenced();
        res
    }

    pub fn last_roots(&self) -> &[DiscoveredRoot] {
        &self.last_roots
    }

    pub fn last_sources(&self) -> &[DiscoveredSource] {
        &self.last_sources
    }

    /// Executes an incremental scan: unchanged files reuse cached `SourceParseOutput` entries
    /// without opening SQLite DBs; new/modified files are parsed in parallel via `rayon` and
    /// persisted synchronously to disk.
    pub fn run_incremental_scan<F>(&mut self, on_progress: F) -> Arc<AnalyticsSnapshot>
    where
        F: Fn(EngineProgress) + Send + Sync,
    {
        self.scan_internal(false, true, on_progress)
            .expect("unconditional incremental scan always produces a snapshot")
    }

    /// Executes a change-aware incremental scan that short-circuits and returns `None` when an
    /// initial snapshot has already been published, discovered roots are unchanged, no sources
    /// have dirty fingerprints, and no stale cache entries need pruning. Dirty cache updates
    /// are persisted synchronously to disk by default.
    pub fn run_incremental_scan_if_changed<F>(
        &mut self,
        on_progress: F,
    ) -> Option<Arc<AnalyticsSnapshot>>
    where
        F: Fn(EngineProgress) + Send + Sync,
    {
        self.scan_internal(true, true, on_progress)
    }

    /// Executes a change-aware incremental scan with explicit control over whether dirty disk-cache
    /// mutations persist synchronously (`true`) or defer until [`ScanCoordinator::flush_cache_if_dirty`]
    /// (`false`, used for post-startup automatic background live-watch write throttling).
    pub fn run_incremental_scan_if_changed_with_persist<F>(
        &mut self,
        persist_immediately: bool,
        on_progress: F,
    ) -> Option<Arc<AnalyticsSnapshot>>
    where
        F: Fn(EngineProgress) + Send + Sync,
    {
        self.scan_internal(true, persist_immediately, on_progress)
    }

    fn scan_internal<F>(
        &mut self,
        short_circuit_if_unchanged: bool,
        persist_immediately: bool,
        on_progress: F,
    ) -> Option<Arc<AnalyticsSnapshot>>
    where
        F: Fn(EngineProgress) + Send + Sync,
    {
        let start = Instant::now();
        if !self.swept_staging {
            sweep_stale_staging_dirs();
            self.swept_staging = true;
        }

        on_progress(EngineProgress {
            phase: IndexPhase::Discovering,
            total_sources: 0,
            processed_sources: 0,
            cached_sources: 0,
            parsed_sources: 0,
        });

        let mut all_roots: Vec<DiscoveredRoot> = Vec::new();
        let mut detected_harnesses: HashSet<HarnessId> = HashSet::new();
        let mut all_sources: Vec<DiscoveredSource> = Vec::new();

        for provider in self.registry.active_providers() {
            let roots = if self.config.include_default_roots {
                provider.discover_roots(&self.config.custom_paths)
            } else {
                self.config
                    .custom_paths
                    .iter()
                    .filter(|p| p.is_dir())
                    .map(|p| DiscoveredRoot {
                        harness: provider.harness_id(),
                        sub_source: SubSource::Custom,
                        root_path: canonical_path_clean(p),
                    })
                    .collect()
            };

            if !roots.is_empty() {
                detected_harnesses.insert(provider.harness_id());
            }

            let sources = provider.discover_sources(&roots);
            all_roots.extend(roots);
            all_sources.extend(sources);
        }

        let roots_unchanged = all_roots == self.last_roots;
        self.last_roots = all_roots;

        let total_sources = all_sources.len();
        let mut dirty_sources: Vec<&DiscoveredSource> = Vec::new();
        let mut active_keys: HashSet<&str> = HashSet::with_capacity(total_sources);
        let mut cached_sources = 0usize;

        for src in &all_sources {
            active_keys.insert(src.canonical_path.as_str());
            let hit = self
                .cache
                .entries
                .get(src.canonical_path.as_str())
                .is_some_and(|e| e.harness == src.harness && e.fingerprint == src.fingerprint);
            if hit {
                cached_sources += 1;
            } else {
                dirty_sources.push(src);
            }
        }

        let no_stale_keys = self
            .cache
            .entries
            .keys()
            .all(|k| active_keys.contains(k.as_ref()));
        if short_circuit_if_unchanged
            && self.has_published_snapshot
            && roots_unchanged
            && dirty_sources.is_empty()
            && no_stale_keys
        {
            if persist_immediately && self.cache_dirty {
                let _ = self.flush_cache_if_dirty();
            }
            drop(active_keys);
            self.last_sources = all_sources;
            on_progress(EngineProgress {
                phase: IndexPhase::Ready,
                total_sources,
                processed_sources: total_sources,
                cached_sources,
                parsed_sources: 0,
            });
            return None;
        }

        on_progress(EngineProgress {
            phase: IndexPhase::HydratingCache,
            total_sources,
            processed_sources: cached_sources,
            cached_sources,
            parsed_sources: 0,
        });

        let parsed_count = dirty_sources.len();
        let staged_counter = AtomicUsize::new(0);
        let failed_counter = AtomicUsize::new(0);
        let progress_counter = AtomicUsize::new(cached_sources);
        let staging_budget = StagingBudget::default_scan_budget();

        let parsed_entries: Vec<(String, CachedSourceEntry)> = if dirty_sources.is_empty() {
            Vec::new()
        } else {
            on_progress(EngineProgress {
                phase: IndexPhase::Parsing,
                total_sources,
                processed_sources: cached_sources,
                cached_sources,
                parsed_sources: 0,
            });

            dirty_sources
                .par_iter()
                .filter_map(|src| {
                    let provider = self.registry.provider(src.harness)?;
                    let output = provider.parse_source(src, Some(&staging_budget));
                    if output.was_staged {
                        staged_counter.fetch_add(1, Ordering::Relaxed);
                    }
                    if !output.failed_db_conversations.is_empty() {
                        failed_counter.fetch_add(1, Ordering::Relaxed);
                    }
                    let done = progress_counter.fetch_add(1, Ordering::Relaxed) + 1;
                    if done.is_multiple_of(16) || done == total_sources {
                        on_progress(EngineProgress {
                            phase: IndexPhase::Parsing,
                            total_sources,
                            processed_sources: done,
                            cached_sources,
                            parsed_sources: done.saturating_sub(cached_sources),
                        });
                    }
                    Some((
                        src.canonical_path.clone(),
                        CachedSourceEntry {
                            harness: src.harness,
                            fingerprint: src.fingerprint,
                            output,
                        },
                    ))
                })
                .collect()
        };

        // Prune removed files and insert updated entries into cache (interning into `string_pool`)
        let pre_len = self.cache.entries.len();
        self.cache
            .entries
            .retain(|k, _| active_keys.contains(k.as_ref()));
        let pruned = self.cache.entries.len() != pre_len;
        drop(active_keys);

        let mut cache_mutated = pruned || !parsed_entries.is_empty();
        for (raw_key, mut entry) in parsed_entries {
            let key = self.string_pool.intern(&raw_key);
            compact_cached_entry_in_place(&mut entry, &mut self.string_pool);
            self.cache.entries.insert(key, entry);
        }
        if pruned {
            self.string_pool.prune_unreferenced();
        }

        let cache_path = DiskIndexCache::index_file_path(&self.config.cache_dir);
        if !cache_mutated && !self.cache.loaded_from_disk && !self.cache.entries.is_empty() {
            cache_mutated = true;
        }
        let mut diagnostics: Vec<String> = Vec::new();
        if cache_mutated {
            let now = Instant::now();
            self.cache_dirty = true;
            self.first_cache_dirty_at.get_or_insert(now);
            self.last_cache_dirty_at = Some(now);
        }
        if persist_immediately
            && self.cache_dirty
            && let Err(err) = self.flush_cache_if_dirty()
        {
            diagnostics.push(format!(
                "Failed persisting incremental index cache {}: {err}",
                cache_path.display()
            ));
        }

        on_progress(EngineProgress {
            phase: IndexPhase::Finalizing,
            total_sources,
            processed_sources: total_sources,
            cached_sources,
            parsed_sources: parsed_count,
        });

        // Finalize & deduplicate per provider in deterministic key order
        let mut sorted_keys: Vec<&Arc<str>> = self.cache.entries.keys().collect();
        sorted_keys.sort();

        let mut merged_requests: Vec<Arc<RawRequestRecord>> = Vec::new();
        let mut merged_sessions: HashMap<Arc<str>, SessionMetadata> = HashMap::new();

        for provider in self.registry.active_providers() {
            let hid = provider.harness_id();
            let outputs: Vec<&SourceParseOutput> = sorted_keys
                .iter()
                .filter_map(|k| self.cache.entries.get(*k))
                .filter(|e| e.harness == hid)
                .map(|e| &e.output)
                .collect();
            let finalized = provider.finalize_and_deduplicate(&outputs);
            merged_requests.extend(finalized.requests);
            for (cid, sess) in finalized.sessions {
                merged_sessions.insert(cid, sess);
            }
            diagnostics.extend(finalized.diagnostics);
        }

        self.last_sources = all_sources;

        let duration_ms = start.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let scan_stats = ScanStats {
            duration_ms,
            total_sources,
            cached_sources,
            parsed_sources: parsed_count,
            failed_sources: failed_counter.load(Ordering::Relaxed),
            staged_wal_sources: staged_counter.load(Ordering::Relaxed),
            warm_cache_hit: parsed_count == 0 && cached_sources > 0,
        };

        let snapshot = Arc::new(build_snapshot(
            merged_requests,
            merged_sessions,
            &detected_harnesses,
            scan_stats,
            diagnostics,
        ));
        self.has_published_snapshot = true;

        on_progress(EngineProgress {
            phase: IndexPhase::Ready,
            total_sources,
            processed_sources: total_sources,
            cached_sources,
            parsed_sources: parsed_count,
        });

        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use token_trace_providers::proto_wire::encode;

    fn write_sample_conv_db(path: &std::path::Path, tokens: u64) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        let mut usage = Vec::new();
        encode::push_varint_field(&mut usage, 2, tokens);
        encode::push_varint_field(&mut usage, 3, 250);
        encode::push_varint_field(&mut usage, 5, 4000);
        let mut chat = Vec::new();
        encode::push_bytes_field(&mut chat, 4, &usage);
        encode::push_string_field(&mut chat, 21, "Gemini Neon (XHigh)");
        let mut g = Vec::new();
        encode::push_bytes_field(&mut g, 1, &chat);
        conn.execute("INSERT OR REPLACE INTO gen_metadata VALUES (0, ?1)", [&g])
            .unwrap();
    }

    #[test]
    fn warm_reload_skips_sqlite_reparsing_for_unchanged_files() {
        let workspace = tempfile::tempdir().unwrap();
        let data_root = workspace.path().join("antigravity_root");
        let cache_dir = workspace.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();

        write_sample_conv_db(&data_root.join("conversations/c1.db"), 1000);
        write_sample_conv_db(&data_root.join("conversations/c2.db"), 2000);

        let cfg = ScanConfig {
            cache_dir: cache_dir.clone(),
            custom_paths: vec![data_root.clone()],
            include_default_roots: false,
        };

        // Cold scan: parses both DBs and persists index-v1.bin
        let mut cold_coord = ScanCoordinator::new(cfg.clone());
        let snap1 = cold_coord.run_incremental_scan(|_| {});
        assert_eq!(snap1.requests.len(), 2);
        assert_eq!(snap1.scan_stats.parsed_sources, 2);
        assert_eq!(snap1.scan_stats.cached_sources, 0);
        assert!(!snap1.scan_stats.warm_cache_hit);

        // Warm scan with fresh coordinator instance loading disk cache: 0 files parsed!
        let mut warm_coord = ScanCoordinator::new(cfg);
        let snap2 = warm_coord.run_incremental_scan(|_| {});
        assert_eq!(snap2.requests.len(), 2);
        assert_eq!(snap2.scan_stats.parsed_sources, 0);
        assert_eq!(snap2.scan_stats.cached_sources, 2);
        assert!(snap2.scan_stats.warm_cache_hit);
    }

    #[test]
    fn incremental_scan_if_changed_short_circuits_unchanged_and_publishes_on_mutations() {
        use std::sync::Mutex;

        let workspace = tempfile::tempdir().unwrap();
        let data_root = workspace.path().join("antigravity_root");
        let extra_root = workspace.path().join("antigravity_extra");
        let cache_dir = workspace.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();
        std::fs::create_dir_all(&extra_root).unwrap();

        let c1_path = data_root.join("conversations/c1.db");
        let c2_path = data_root.join("conversations/c2.db");
        write_sample_conv_db(&c1_path, 1000);
        write_sample_conv_db(&c2_path, 2000);

        let cfg = ScanConfig {
            cache_dir: cache_dir.clone(),
            custom_paths: vec![data_root.clone()],
            include_default_roots: false,
        };
        let cache_file = DiskIndexCache::index_file_path(&cache_dir);

        // 1. Initial publish always returns Some(snap)
        let mut coord = ScanCoordinator::new(cfg);
        let snap1 = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("initial scan must publish snapshot");
        assert_eq!(snap1.requests.len(), 2);
        assert_eq!(snap1.scan_stats.parsed_sources, 2);
        assert!(cache_file.is_file());

        // 2. Unchanged scan short-circuits to None without rewriting DiskIndexCache or finalizing
        std::fs::remove_file(&cache_file).unwrap();
        let phases = Mutex::new(Vec::new());
        let no_op = coord.run_incremental_scan_if_changed(|p| {
            phases.lock().unwrap().push(p.phase);
        });
        assert!(no_op.is_none(), "unchanged scan must short-circuit to None");
        assert!(
            !cache_file.exists(),
            "short-circuited scan must not rewrite disk index cache"
        );
        let recorded = phases.into_inner().unwrap();
        assert_eq!(recorded, vec![IndexPhase::Discovering, IndexPhase::Ready]);

        // 3. Dirty source change publishes Some(snap) and persists cache
        let c3_path = data_root.join("conversations/c3.db");
        write_sample_conv_db(&c3_path, 3000);
        let snap_dirty = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("dirty source must publish snapshot");
        assert_eq!(snap_dirty.requests.len(), 3);
        assert_eq!(snap_dirty.scan_stats.parsed_sources, 1);
        assert_eq!(snap_dirty.scan_stats.cached_sources, 2);
        assert!(cache_file.is_file());
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());

        // 4. Pruned source (deleted file) publishes Some(snap)
        for suffix in ["", "-wal", "-shm"] {
            let p = PathBuf::from(format!("{}{}", c2_path.display(), suffix));
            let _ = std::fs::remove_file(p);
        }
        let snap_pruned = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("pruned source must publish snapshot");
        assert_eq!(snap_pruned.requests.len(), 2);
        assert_eq!(snap_pruned.scan_stats.parsed_sources, 0);
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());

        // 5. Root-list change (even adding an empty root) publishes Some(snap)
        coord.update_custom_paths(vec![data_root.clone(), extra_root.clone()]);
        let snap_roots = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("root change must publish snapshot even with 0 dirty sources");
        assert_eq!(snap_roots.requests.len(), 2);
        assert_eq!(coord.last_roots().len(), 2);
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());

        // 6. Post-reset_cache clears has_published_snapshot and forces full rebuild
        coord.reset_cache().unwrap();
        assert!(!cache_file.exists());
        let snap_rebuilt = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("post-reset_cache scan must always publish snapshot");
        assert_eq!(snap_rebuilt.requests.len(), 2);
        assert_eq!(snap_rebuilt.scan_stats.parsed_sources, 2);
        assert_eq!(snap_rebuilt.scan_stats.cached_sources, 0);
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());
    }

    #[test]
    fn incremental_scan_if_changed_publishes_initial_and_post_reset_on_empty_corpus() {
        let workspace = tempfile::tempdir().unwrap();
        let cfg = ScanConfig {
            cache_dir: workspace.path().join("cache"),
            custom_paths: vec![],
            include_default_roots: false,
        };

        let mut coord = ScanCoordinator::new(cfg);
        let snap1 = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("initial empty scan must still publish snapshot");
        assert!(snap1.requests.is_empty());
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());

        coord.reset_cache().unwrap();
        let snap2 = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("post-reset_cache empty scan must publish snapshot");
        assert!(snap2.requests.is_empty());
        assert!(coord.run_incremental_scan_if_changed(|_| {}).is_none());
    }

    #[test]
    fn coordinator_shares_arc_records_with_snapshot_and_reclaims_pool_on_pruning_and_reset() {
        let workspace = tempfile::tempdir().unwrap();
        let data_root = workspace.path().join("antigravity_root");
        let cache_dir = workspace.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();

        let c1_path = data_root.join("conversations/c-keep.db");
        let c2_path = data_root.join("conversations/c-delete.db");
        write_sample_conv_db(&c1_path, 1000);
        write_sample_conv_db(&c2_path, 2000);

        let cfg = ScanConfig {
            cache_dir,
            custom_paths: vec![data_root],
            include_default_roots: false,
        };

        let mut coord = ScanCoordinator::new(cfg);
        let snap1 = coord.run_incremental_scan(|_| {});
        assert_eq!(snap1.requests.len(), 2);

        // Zero-copy Arc::ptr_eq sharing between DiskIndexCache and published AnalyticsSnapshot!
        for req in &snap1.requests {
            let cached_entry = coord
                .cache
                .entries
                .get(req.raw.source_path.as_ref())
                .unwrap();
            assert!(
                cached_entry
                    .output
                    .requests
                    .iter()
                    .any(|cached| Arc::ptr_eq(cached, &req.raw)),
                "AnalyticsSnapshot must share Arc<RawRequestRecord> with DiskIndexCache without deep-copying"
            );
        }

        // Drop snapshot so only cache + string_pool hold references, then delete c-delete.db
        let pool_len_with_two = coord.string_pool_len();
        assert!(pool_len_with_two > 0);
        drop(snap1);

        for suffix in ["", "-wal", "-shm"] {
            let p = PathBuf::from(format!("{}{}", c2_path.display(), suffix));
            let _ = std::fs::remove_file(p);
        }

        let snap2 = coord
            .run_incremental_scan_if_changed(|_| {})
            .expect("deleting c-delete.db must trigger snapshot rebuild");
        assert_eq!(snap2.requests.len(), 1);
        let pool_len_after_prune = coord.string_pool_len();
        assert!(
            pool_len_after_prune < pool_len_with_two,
            "pruning deleted source must reclaim unreferenced strings from StringPool ({pool_len_after_prune} < {pool_len_with_two})"
        );

        // Dropping snapshot and resetting cache must reclaim ALL pooled strings to 0
        drop(snap2);
        coord.reset_cache().unwrap();
        assert_eq!(
            coord.string_pool_len(),
            0,
            "reset_cache must reclaim all unreferenced interned strings"
        );
    }

    #[test]
    fn deferred_persist_marks_cache_dirty_until_explicit_flush() {
        let workspace = tempfile::tempdir().unwrap();
        let data_root = workspace.path().join("antigravity_root");
        let cache_dir = workspace.path().join("cache");
        std::fs::create_dir_all(data_root.join("conversations")).unwrap();

        write_sample_conv_db(&data_root.join("conversations/c1.db"), 1000);
        let cfg = ScanConfig {
            cache_dir: cache_dir.clone(),
            custom_paths: vec![data_root.clone()],
            include_default_roots: false,
        };
        let cache_file = DiskIndexCache::index_file_path(&cache_dir);

        let mut coord = ScanCoordinator::new(cfg);
        let _ = coord.run_incremental_scan(|_| {});
        assert!(!coord.has_dirty_cache());
        assert!(cache_file.is_file());

        // Remove disk cache sentinel and add a new DB using deferred persistence (`persist_immediately = false`)
        std::fs::remove_file(&cache_file).unwrap();
        write_sample_conv_db(&data_root.join("conversations/c2.db"), 2000);
        let snap = coord
            .run_incremental_scan_if_changed_with_persist(false, |_| {})
            .expect("must publish in-memory snapshot immediately");
        assert_eq!(snap.requests.len(), 2);
        assert!(coord.has_dirty_cache());
        assert!(
            !cache_file.exists(),
            "deferred persistence must skip immediate disk rewrite"
        );

        // Explicit flush persists cleanly and clears dirty flag
        assert!(coord.flush_cache_if_dirty().unwrap());
        assert!(!coord.has_dirty_cache());
        assert!(cache_file.is_file());
        assert!(!coord.flush_cache_if_dirty().unwrap());
    }
}
