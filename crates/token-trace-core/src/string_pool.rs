use std::collections::HashSet;
use std::sync::Arc;

use crate::model::{ContextCategoryUsage, RawRequestRecord, SessionMetadata};
use crate::models_norm::resolve_canonical_requested_model;

/// Reference-counted interning pool for low/medium-cardinality repeated strings (Layer A).
///
/// Lookup uses `HashSet::get(&str)` via `Arc<str>: Borrow<str>` with zero allocation on cache hits.
/// Calling [`StringPool::prune_unreferenced`] reclaims strings whose `Arc::strong_count == 1`
/// (referenced solely by the pool) so deleted or pruned telemetry sources never leak memory.
#[derive(Debug, Default)]
pub struct StringPool {
    set: HashSet<Arc<str>>,
}

impl StringPool {
    pub fn new() -> Self {
        Self {
            set: HashSet::new(),
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            set: HashSet::with_capacity(capacity),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.set.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Returns a canonical pooled `Arc<str>` matching `s`, allocating only on a pool miss.
    pub fn intern(&mut self, s: &str) -> Arc<str> {
        if let Some(existing) = self.set.get(s) {
            return Arc::clone(existing);
        }
        let arc: Arc<str> = Arc::from(s);
        self.set.insert(Arc::clone(&arc));
        arc
    }

    /// Replaces `slot` in place with the canonical pooled `Arc<str>` if one already exists,
    /// otherwise inserts `Arc::clone(slot)` into the pool without reallocating.
    pub fn intern_arc(&mut self, slot: &mut Arc<str>) {
        if let Some(existing) = self.set.get(slot.as_ref()) {
            if !Arc::ptr_eq(slot, existing) {
                *slot = Arc::clone(existing);
            }
            return;
        }
        self.set.insert(Arc::clone(slot));
    }

    /// Interns an optional `Arc<str>` slot in place via [`StringPool::intern_arc`].
    pub fn intern_opt_arc(&mut self, slot: &mut Option<Arc<str>>) {
        if let Some(arc) = slot.as_mut() {
            self.intern_arc(arc);
        }
    }

    /// Drops entries held exclusively by this pool (`Arc::strong_count(s) <= 1`),
    /// returning the number of reclaimed strings.
    pub fn prune_unreferenced(&mut self) -> usize {
        let before = self.set.len();
        self.set.retain(|s| Arc::strong_count(s) > 1);
        before.saturating_sub(self.set.len())
    }
}

/// Recursively prunes zero-token empty leaf categories (`tokens == 0 && children.is_empty()`)
/// bottom-up while retaining parents with positive-token descendants and interning all surviving
/// category labels into `pool`.
pub fn prune_and_intern_context_categories(
    categories: &mut Vec<ContextCategoryUsage>,
    pool: &mut StringPool,
) {
    let before_len = categories.len();
    for cat in categories.iter_mut() {
        prune_and_intern_context_categories(&mut cat.children, pool);
    }
    categories.retain(|cat| cat.tokens > 0 || !cat.children.is_empty());
    for cat in categories.iter_mut() {
        pool.intern_arc(&mut cat.label);
    }
    if categories.is_empty() {
        if categories.capacity() > 0 {
            *categories = Vec::new();
        }
    } else if categories.len() < before_len {
        categories.shrink_to_fit();
    }
}

/// Compacts a [`RawRequestRecord`] in place using the three-tier string policy:
/// - **Layer A**: interns repeated metadata/model/path/ID strings into `pool` (and pre-canonicalizes
///   `requested_model` so `build_snapshot_with_tz` preserves zero-copy `Arc<RawRequestRecord>`).
/// - **Layer B**: coalesces `provider_request_id` with `event_id` via `Arc::clone` when equal
///   without inserting either high-cardinality ID into `pool`.
/// - **Layer C**: leaves `provider_response_id` / `error` / `retry_errors` unpooled (`Box<str>`).
/// - Recursively prunes zero-token empty context window leaves and releases `step_indices` heap capacity.
pub fn compact_raw_request_in_place(raw: &mut RawRequestRecord, pool: &mut StringPool) {
    // Layer A: repeated low/medium-cardinality strings
    pool.intern_arc(&mut raw.source_path);
    pool.intern_arc(&mut raw.conversation_id);
    if raw.cascade_id.as_deref() == Some(raw.conversation_id.as_ref()) {
        if raw
            .cascade_id
            .as_ref()
            .is_some_and(|cid| !Arc::ptr_eq(cid, &raw.conversation_id))
        {
            raw.cascade_id = Some(Arc::clone(&raw.conversation_id));
        }
    } else {
        pool.intern_opt_arc(&mut raw.cascade_id);
    }
    pool.intern_opt_arc(&mut raw.parent_cascade_id);
    pool.intern_opt_arc(&mut raw.root_cascade_id);
    pool.intern_opt_arc(&mut raw.fork_source_cascade_id);
    pool.intern_opt_arc(&mut raw.execution_id);

    let canonical_model = resolve_canonical_requested_model(&raw.requested_model, raw.model_enum);
    if raw.requested_model.as_ref() != canonical_model.as_str() {
        raw.requested_model = pool.intern(&canonical_model);
    } else {
        pool.intern_arc(&mut raw.requested_model);
    }

    pool.intern_opt_arc(&mut raw.response_model);
    pool.intern_opt_arc(&mut raw.response_model_full);
    pool.intern_opt_arc(&mut raw.api_provider);
    pool.intern_opt_arc(&mut raw.service_tier);
    pool.intern_opt_arc(&mut raw.subagent_type);

    // Layer B: intra-record coalescing for high-cardinality event_id / provider_request_id (never pooled)
    if let Some(pid) = raw.provider_request_id.as_ref()
        && pid.as_ref() == raw.event_id.as_ref()
        && !Arc::ptr_eq(pid, &raw.event_id)
    {
        raw.provider_request_id = Some(Arc::clone(&raw.event_id));
    }

    // Context window zero-leaf pruning + label interning
    if let Some(cw) = raw.context_window.as_mut() {
        prune_and_intern_context_categories(&mut cw.categories, pool);
    }

    // Drop legacy/transient step_indices buffer while preserving bincode v1 wire layout
    if !raw.step_indices.is_empty() || raw.step_indices.capacity() > 0 {
        raw.step_indices = Vec::new();
    }
    if raw.retry_errors.is_empty() && raw.retry_errors.capacity() > 0 {
        raw.retry_errors = Vec::new();
    }
}

/// Interns all Layer A string fields of a [`SessionMetadata`] entry in place.
pub fn intern_session_metadata_in_place(meta: &mut SessionMetadata, pool: &mut StringPool) {
    pool.intern_arc(&mut meta.conversation_id);
    pool.intern_opt_arc(&mut meta.title);
    pool.intern_opt_arc(&mut meta.workspace_path);
    pool.intern_opt_arc(&mut meta.git_root);
    pool.intern_opt_arc(&mut meta.repo_name);
    pool.intern_opt_arc(&mut meta.project_label);
    pool.intern_opt_arc(&mut meta.git_branch);
    pool.intern_opt_arc(&mut meta.parent_conversation_id);
    pool.intern_opt_arc(&mut meta.root_conversation_id);
    pool.intern_opt_arc(&mut meta.fork_source_conversation_id);
    pool.intern_opt_arc(&mut meta.subagent_type);
    pool.intern_arc(&mut meta.source_path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::HarnessId;
    use crate::model::{
        ContextWindowUsage, NormalizedTokenUsage, RequestScope, RequestStatus, SubSource,
        TimingMetrics,
    };

    #[test]
    fn string_pool_deduplicates_pointers_and_reclaims_unreferenced_entries() {
        let mut pool = StringPool::new();
        assert!(pool.is_empty());

        let a1 = pool.intern("Gemini Neon (XHigh)");
        let a2 = pool.intern("Gemini Neon (XHigh)");
        assert!(Arc::ptr_eq(&a1, &a2));
        assert_eq!(pool.len(), 1);

        let mut b: Arc<str> = Arc::from("Gemini Neon (XHigh)");
        assert!(!Arc::ptr_eq(&a1, &b));
        pool.intern_arc(&mut b);
        assert!(Arc::ptr_eq(&a1, &b));
        assert_eq!(pool.len(), 1);

        let mut opt_c: Option<Arc<str>> = Some(Arc::from("work/token-trace"));
        pool.intern_opt_arc(&mut opt_c);
        assert_eq!(pool.len(), 2);

        // Both strings are still referenced externally, so pruning reclaims 0
        assert_eq!(pool.prune_unreferenced(), 0);
        assert_eq!(pool.len(), 2);

        // Drop all external references to "work/token-trace"
        drop(opt_c);
        assert_eq!(pool.prune_unreferenced(), 1);
        assert_eq!(pool.len(), 1);

        // Drop remaining references to "Gemini Neon (XHigh)"
        drop(a1);
        drop(a2);
        drop(b);
        assert_eq!(pool.prune_unreferenced(), 1);
        assert!(pool.is_empty());
    }

    #[test]
    fn compact_raw_request_coalesces_layer_b_without_pooling_and_prunes_zero_leaves() {
        let mut pool = StringPool::new();
        let mut r1 = RawRequestRecord {
            event_id: Arc::from("req-uuid-1111"),
            harness: HarnessId::GoogleAntigravity,
            sub_source: SubSource::Desktop,
            conversation_id: Arc::from("conv-1"),
            execution_id: Some(Arc::from("exec-1")),
            provider_request_id: Some(Arc::from("req-uuid-1111")),
            provider_response_id: Some(Box::from("resp-uuid-1111")),
            gen_index: 0,
            timestamp_ms: 1_760_000_000_000,
            scope: RequestScope::Primary,
            subagent_type: None,
            cascade_id: Some(Arc::from("conv-1")),
            parent_cascade_id: None,
            root_cascade_id: None,
            fork_source_cascade_id: None,
            requested_model: Arc::from("Model #1535"),
            model_enum: Some(1535),
            response_model: Some(Arc::from("gemini-4-neon-control")),
            response_model_full: Some(Arc::from("models/gemini-4-neon-control")),
            api_provider: Some(Arc::from("google")),
            service_tier: Some(Arc::from("priority")),
            tokens: NormalizedTokenUsage::from_raw(100, 900, 0, 200, 100, 100, true),
            timing: TimingMetrics::default(),
            context_window: Some(ContextWindowUsage {
                used_tokens: 5000,
                max_tokens: 1_000_000,
                categories: vec![
                    ContextCategoryUsage {
                        label: Arc::from("Empty Leaf"),
                        tokens: 0,
                        children: vec![],
                    },
                    ContextCategoryUsage {
                        label: Arc::from("Parent With Positive Child"),
                        tokens: 0,
                        children: vec![
                            ContextCategoryUsage {
                                label: Arc::from("Empty Subleaf"),
                                tokens: 0,
                                children: vec![],
                            },
                            ContextCategoryUsage {
                                label: Arc::from("System Prompt"),
                                tokens: 5000,
                                children: vec![],
                            },
                        ],
                    },
                ],
            }),
            status: RequestStatus::Success,
            retries: 0,
            error: None,
            retry_errors: vec![],
            step_indices: vec![1, 2, 3],
            source_path: Arc::from("C:/data/conv-1.db"),
            from_fallback: false,
        };

        let mut r2 = r1.clone();
        r2.event_id = Arc::from("req-uuid-2222");
        r2.provider_request_id = Some(Arc::from("req-uuid-2222"));

        compact_raw_request_in_place(&mut r1, &mut pool);
        compact_raw_request_in_place(&mut r2, &mut pool);

        // Layer A strings share identical pointers across records
        assert!(Arc::ptr_eq(&r1.conversation_id, &r2.conversation_id));
        assert!(Arc::ptr_eq(
            &r1.conversation_id,
            r1.cascade_id.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(&r1.requested_model, &r2.requested_model));
        assert_eq!(r1.requested_model.as_ref(), "Gemini Neon (XHigh)");
        assert!(Arc::ptr_eq(&r1.source_path, &r2.source_path));
        assert!(Arc::ptr_eq(
            r1.response_model_full.as_ref().unwrap(),
            r2.response_model_full.as_ref().unwrap()
        ));

        // Layer B event_id == provider_request_id shares pointer intra-record and is NEVER pooled
        assert!(Arc::ptr_eq(
            &r1.event_id,
            r1.provider_request_id.as_ref().unwrap()
        ));
        assert_eq!(Arc::strong_count(&r1.event_id), 2); // only event_id + provider_request_id, NOT in pool!

        // step_indices capacity released
        assert!(r1.step_indices.is_empty());
        assert_eq!(r1.step_indices.capacity(), 0);

        // Zero-token empty leaves pruned while parent with positive child preserved
        let cats = &r1.context_window.as_ref().unwrap().categories;
        assert_eq!(cats.len(), 1);
        assert_eq!(cats[0].label.as_ref(), "Parent With Positive Child");
        assert_eq!(cats[0].children.len(), 1);
        assert_eq!(cats[0].children[0].label.as_ref(), "System Prompt");
        assert!(Arc::ptr_eq(
            &cats[0].children[0].label,
            &r2.context_window.as_ref().unwrap().categories[0].children[0].label
        ));
    }
}
