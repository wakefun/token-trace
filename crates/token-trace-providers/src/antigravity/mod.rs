pub mod dedup;
pub mod discovery;
pub mod proto_parse;
pub mod sqlite_parse;
pub mod summary_parse;
pub mod transcript_fallback;

use std::path::PathBuf;

use token_trace_core::HarnessId;

use crate::provider::{
    DiscoveredRoot, DiscoveredSource, HarnessProvider, ProviderFinalizeResult, SourceKind,
    SourceParseOutput,
};
use crate::safe_sqlite::StagingBudget;

/// Active zero-intrusion provider for Google Antigravity (`Desktop`, `CLI`, `IDE`, `ACP`, `Custom`).
#[derive(Debug, Default)]
pub struct GoogleAntigravityProvider;

impl GoogleAntigravityProvider {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessProvider for GoogleAntigravityProvider {
    fn harness_id(&self) -> HarnessId {
        HarnessId::GoogleAntigravity
    }

    fn discover_roots(&self, custom_paths: &[PathBuf]) -> Vec<DiscoveredRoot> {
        discovery::discover_antigravity_roots(custom_paths)
    }

    fn discover_sources(&self, roots: &[DiscoveredRoot]) -> Vec<DiscoveredSource> {
        discovery::discover_antigravity_sources(roots)
    }

    fn parse_source(
        &self,
        source: &DiscoveredSource,
        staging_budget: Option<&StagingBudget>,
    ) -> SourceParseOutput {
        match source.kind {
            SourceKind::ConversationDb => {
                sqlite_parse::parse_conversation_db(source, staging_budget)
            }
            SourceKind::SummariesProto => summary_parse::parse_summaries_proto(source),
            SourceKind::SummariesDb => summary_parse::parse_summaries_db(source, staging_budget),
            SourceKind::AnnotationPbtxt => summary_parse::parse_annotation_pbtxt(source),
            SourceKind::FallbackTranscript { db_exists } => {
                transcript_fallback::parse_transcript_fallback(source, db_exists)
            }
        }
    }

    fn finalize_and_deduplicate(&self, outputs: &[&SourceParseOutput]) -> ProviderFinalizeResult {
        dedup::finalize_antigravity_outputs(outputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto_wire::encode;
    use rusqlite::Connection;
    use std::io::Write;
    use token_trace_core::SubSource;

    #[test]
    fn end_to_end_antigravity_root_handles_db_priority_and_dbless_jsonl_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("conversations")).unwrap();
        std::fs::create_dir_all(root.join("brain/conv-with-db/.system_generated/logs")).unwrap();
        std::fs::create_dir_all(root.join("brain/conv-dbless/.system_generated/logs")).unwrap();

        // 1. Authoritative `.db` for `conv-with-db`
        let db_path = root.join("conversations/conv-with-db.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);")
                .unwrap();
            let mut usage = Vec::new();
            encode::push_varint_field(&mut usage, 2, 1000);
            encode::push_varint_field(&mut usage, 3, 250);
            encode::push_varint_field(&mut usage, 5, 4000);
            let mut chat = Vec::new();
            encode::push_bytes_field(&mut chat, 4, &usage);
            encode::push_string_field(&mut chat, 21, "Gemini Helium (High)");
            let mut g = Vec::new();
            encode::push_bytes_field(&mut g, 1, &chat);
            conn.execute("INSERT INTO gen_metadata VALUES (0, ?1)", [&g])
                .unwrap();
        }

        // Companion transcript.jsonl AND transcript_full.jsonl for `conv-with-db` (must NOT double-count!)
        {
            let mut f = std::fs::File::create(
                root.join("brain/conv-with-db/.system_generated/logs/transcript.jsonl"),
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"USER_INPUT","text":"Title from transcript"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"LLM","model":"Gemini Helium (High)","usage":{{"inputTokens":9999,"outputTokens":9999}}}}"#
            )
            .unwrap();
            let mut full = std::fs::File::create(
                root.join("brain/conv-with-db/.system_generated/logs/transcript_full.jsonl"),
            )
            .unwrap();
            writeln!(
                full,
                r#"{{"type":"LLM","model":"Gemini Helium (High)","usage":{{"inputTokens":88888,"outputTokens":88888}}}}"#
            )
            .unwrap();
        }

        // 2. DB-less conversation `conv-dbless` with `transcript.jsonl` + `transcript_full.jsonl`
        {
            let mut f = std::fs::File::create(
                root.join("brain/conv-dbless/.system_generated/logs/transcript.jsonl"),
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"USER_INPUT","text":"DB-less prompt title"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"LLM","model":"Gemini Carbon (High)","usage":{{"inputTokens":500,"outputTokens":200}}}}"#
            )
            .unwrap();
            let mut full = std::fs::File::create(
                root.join("brain/conv-dbless/.system_generated/logs/transcript_full.jsonl"),
            )
            .unwrap();
            writeln!(
                full,
                r#"{{"type":"LLM","model":"Gemini Carbon (High)","usage":{{"inputTokens":77777,"outputTokens":77777}}}}"#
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
        // Must NEVER include transcript_full.jsonl
        assert!(
            sources
                .iter()
                .all(|s| !s.canonical_path.ends_with("transcript_full.jsonl"))
        );

        let outputs: Vec<_> = sources
            .iter()
            .map(|s| provider.parse_source(s, None))
            .collect();
        let refs: Vec<&_> = outputs.iter().collect();
        let finalized = provider.finalize_and_deduplicate(&refs);

        assert_eq!(finalized.requests.len(), 2);
        let db_req = finalized
            .requests
            .iter()
            .find(|r| r.conversation_id.as_ref() == "conv-with-db")
            .unwrap();
        assert!(!db_req.from_fallback);
        assert_eq!(db_req.tokens.total_tokens(), 5250);
        assert_eq!(
            finalized
                .sessions
                .get("conv-with-db")
                .and_then(|s| s.title.as_deref()),
            Some("Title from transcript")
        );

        let fb_req = finalized
            .requests
            .iter()
            .find(|r| r.conversation_id.as_ref() == "conv-dbless")
            .unwrap();
        assert!(fb_req.from_fallback);
        assert_eq!(fb_req.tokens.total_tokens(), 700);
        assert!(!fb_req.tokens.cache_metrics_known);
        assert_eq!(
            finalized
                .sessions
                .get("conv-dbless")
                .and_then(|s| s.title.as_deref()),
            Some("DB-less prompt title")
        );
    }
}
