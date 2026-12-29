use std::collections::HashSet;
use std::path::{Path, PathBuf};

use token_trace_core::{HarnessId, SubSource};

use crate::provider::{DiscoveredRoot, DiscoveredSource, SourceFingerprint, SourceKind};
use crate::safe_fs::{canonical_path_clean, file_size_and_mtime_ns};
use crate::safe_sqlite::probe_sqlite_state;

/// Discovers all existing local Google Antigravity roots across Desktop, CLI, IDE, ACP, env overrides, and custom paths.
pub fn discover_antigravity_roots(custom_paths: &[PathBuf]) -> Vec<DiscoveredRoot> {
    let mut candidates: Vec<(PathBuf, SubSource)> = Vec::new();

    if let Some(home_override) = std::env::var_os("ANTIGRAVITY_HOME") {
        let p = PathBuf::from(home_override);
        let sub = infer_sub_source(&p, SubSource::Custom);
        candidates.push((p, sub));
    }

    if let Some(cli_override) = std::env::var_os("GEMINI_CLI_HOME") {
        candidates.push((PathBuf::from(cli_override), SubSource::Cli));
    }

    if let Some(home) = user_home_dir() {
        let gemini_dir = home.join(".gemini");
        candidates.push((gemini_dir.join("antigravity"), SubSource::Desktop));
        candidates.push((gemini_dir.join("antigravity-cli"), SubSource::Cli));
        candidates.push((gemini_dir.join("antigravity-ide"), SubSource::Ide));
        candidates.push((gemini_dir.join("antigravity-ide-insiders"), SubSource::Ide));
        candidates.push((gemini_dir.join("antigravity-insiders"), SubSource::Ide));

        // Static ACP roots
        candidates.push((home.join(".t3").join("antigravity"), SubSource::Acp));
        candidates.push((home.join(".t3"), SubSource::Acp));
    }

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let orca = PathBuf::from(appdata).join("orca");
        candidates.push((orca.join("antigravity"), SubSource::Acp));
        candidates.push((orca, SubSource::Acp));
    }

    for custom in custom_paths {
        let sub = infer_sub_source(custom, SubSource::Custom);
        candidates.push((custom.clone(), sub));
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut roots: Vec<DiscoveredRoot> = Vec::new();

    for (path, sub_source) in candidates {
        if !path.is_dir() {
            continue;
        }
        // For broad ACP root folders like `~/.t3` or `%APPDATA%\orca`, only register if Antigravity
        // conversation/brain artifacts actually exist inside to avoid false-positive detection.
        if sub_source == SubSource::Acp && !looks_like_antigravity_root(&path) {
            continue;
        }

        let clean = canonical_path_clean(&path);
        let dedup_key = path_dedup_key(&clean);
        if seen.insert(dedup_key) {
            roots.push(DiscoveredRoot {
                harness: HarnessId::GoogleAntigravity,
                sub_source,
                root_path: clean,
            });
        }
    }

    roots
}

fn looks_like_antigravity_root(path: &Path) -> bool {
    path.join("conversations").is_dir()
        || path.join("agyhub_summaries_proto.pb").is_file()
        || path.join("jetbox_summaries_proto.pb").is_file()
        || path.join("conversation_summaries.db").is_file()
        || path.join("brain").is_dir()
}

fn infer_sub_source(path: &Path, default: SubSource) -> SubSource {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with("antigravity-cli") {
        SubSource::Cli
    } else if lower.contains("antigravity-ide") || lower.contains("insiders") {
        SubSource::Ide
    } else if lower.ends_with("antigravity") && lower.contains(".gemini") {
        SubSource::Desktop
    } else {
        default
    }
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn path_dedup_key(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(windows)]
    {
        s.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s.into_owned()
    }
}

/// Enumerates all Antigravity telemetry sources across discovered roots with fresh fingerprints.
pub fn discover_antigravity_sources(roots: &[DiscoveredRoot]) -> Vec<DiscoveredSource> {
    let mut sources = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();

    for root in roots {
        let mut valid_db_convs: HashSet<String> = HashSet::new();

        // 1. Primary conversation SQLite databases: `conversations/<uuid>.db`
        let conv_dir = root.root_path.join("conversations");
        if let Ok(entries) = std::fs::read_dir(&conv_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let is_db = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("db"));
                if !is_db {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let conv_id = stem.to_string();
                // `root.root_path` is already canonicalized, so joining child paths avoids 500+ extra Windows kernel handles
                let canonical = path.to_string_lossy().into_owned();
                if !seen_files.insert(path_key(&canonical)) {
                    continue;
                }

                // Single shared probe (stat + 100-byte header read) without touching or locking DB
                let Ok(probe) = probe_sqlite_state(&path) else {
                    continue;
                };

                if probe.db_size >= 100 && probe.has_sqlite_magic {
                    valid_db_convs.insert(conv_id.clone());
                }

                sources.push(DiscoveredSource {
                    harness: HarnessId::GoogleAntigravity,
                    sub_source: root.sub_source,
                    kind: SourceKind::ConversationDb,
                    conversation_id: Some(conv_id),
                    path,
                    canonical_path: canonical,
                    root_path: root.root_path.clone(),
                    fingerprint: SourceFingerprint {
                        size: probe.db_size,
                        mtime_ns: probe.db_mtime_ns,
                        wal_size: probe.wal_size,
                        wal_mtime_ns: probe.wal_mtime_ns,
                        change_counter: probe.change_counter,
                        version_valid_for: probe.version_valid_for,
                    },
                });
            }
        }

        // 2. Lock-free Protobuf summary stores (`agyhub_summaries_proto.pb`, `jetbox_summaries_proto.pb`)
        for proto_name in ["agyhub_summaries_proto.pb", "jetbox_summaries_proto.pb"] {
            let p = root.root_path.join(proto_name);
            if p.is_file()
                && let Some((size, mtime_ns)) = file_size_and_mtime_ns(&p)
            {
                let canonical = p.to_string_lossy().into_owned();
                if seen_files.insert(path_key(&canonical)) {
                    sources.push(DiscoveredSource {
                        harness: HarnessId::GoogleAntigravity,
                        sub_source: root.sub_source,
                        kind: SourceKind::SummariesProto,
                        conversation_id: None,
                        path: p,
                        canonical_path: canonical,
                        root_path: root.root_path.clone(),
                        fingerprint: SourceFingerprint {
                            size,
                            mtime_ns,
                            ..Default::default()
                        },
                    });
                }
            }
        }

        // 3. `conversation_summaries.db` (zero-sidecar SQLite read)
        let summaries_db = root.root_path.join("conversation_summaries.db");
        if summaries_db.is_file()
            && let Ok(probe) = probe_sqlite_state(&summaries_db)
        {
            let canonical = summaries_db.to_string_lossy().into_owned();
            if seen_files.insert(path_key(&canonical)) {
                sources.push(DiscoveredSource {
                    harness: HarnessId::GoogleAntigravity,
                    sub_source: root.sub_source,
                    kind: SourceKind::SummariesDb,
                    conversation_id: None,
                    path: summaries_db,
                    canonical_path: canonical,
                    root_path: root.root_path.clone(),
                    fingerprint: SourceFingerprint {
                        size: probe.db_size,
                        mtime_ns: probe.db_mtime_ns,
                        wal_size: probe.wal_size,
                        wal_mtime_ns: probe.wal_mtime_ns,
                        change_counter: probe.change_counter,
                        version_valid_for: probe.version_valid_for,
                    },
                });
            }
        }

        // 4. `annotations/*.pbtxt`
        let ann_dir = root.root_path.join("annotations");
        if let Ok(entries) = std::fs::read_dir(&ann_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_pbtxt = path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("pbtxt"));
                if !is_pbtxt {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if let Some((size, mtime_ns)) = file_size_and_mtime_ns(&path) {
                    let canonical = path.to_string_lossy().into_owned();
                    if seen_files.insert(path_key(&canonical)) {
                        sources.push(DiscoveredSource {
                            harness: HarnessId::GoogleAntigravity,
                            sub_source: root.sub_source,
                            kind: SourceKind::AnnotationPbtxt,
                            conversation_id: Some(stem.to_string()),
                            path,
                            canonical_path: canonical,
                            root_path: root.root_path.clone(),
                            fingerprint: SourceFingerprint {
                                size,
                                mtime_ns,
                                ..Default::default()
                            },
                        });
                    }
                }
            }
        }

        // 5. Fallback-only `brain/<uuid>/.system_generated/logs/transcript.jsonl`
        // STRICTLY NEVER reads or enumerates `transcript_full.jsonl`!
        let brain_dir = root.root_path.join("brain");
        if let Ok(entries) = std::fs::read_dir(&brain_dir) {
            for entry in entries.flatten() {
                let conv_dir = entry.path();
                if !conv_dir.is_dir() {
                    continue;
                }
                let conv_id = entry.file_name().to_string_lossy().into_owned();
                let transcript = conv_dir
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if !transcript.is_file() {
                    continue;
                }
                if let Some((size, mtime_ns)) = file_size_and_mtime_ns(&transcript) {
                    let canonical = transcript.to_string_lossy().into_owned();
                    if seen_files.insert(path_key(&canonical)) {
                        let db_exists = valid_db_convs.contains(&conv_id);
                        sources.push(DiscoveredSource {
                            harness: HarnessId::GoogleAntigravity,
                            sub_source: root.sub_source,
                            kind: SourceKind::FallbackTranscript { db_exists },
                            conversation_id: Some(conv_id),
                            path: transcript,
                            canonical_path: canonical,
                            root_path: root.root_path.clone(),
                            fingerprint: SourceFingerprint {
                                size,
                                mtime_ns,
                                ..Default::default()
                            },
                        });
                    }
                }
            }
        }
    }

    sources
}

fn path_key(canonical: &str) -> String {
    #[cfg(windows)]
    {
        canonical.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        canonical.to_string()
    }
}
