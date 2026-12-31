use crate::model::RoutingStatus;

/// Parsed canonical identity of a model string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelIdentity {
    pub canonical_name: String,
    pub family: String,
    pub effort: Option<String>,
}

/// Known Antigravity numeric `modelEnum` mappings to canonical human display names.
///
/// Includes verified Antigravity 2.31.0 descriptor mappings (`KNOWN_MODEL_ENUMS`) while preserving
/// non-colliding legacy Carbon/Helium/Hydrogen/Gemini-3/Claude enum fallbacks.
pub fn resolve_model_enum(model_enum: u32) -> Option<&'static str> {
    match model_enum {
        // Verified Antigravity 2.31.0 descriptor mappings
        342 => Some("GPT-OSS 120B (Medium)"),
        1016 => Some("Gemini 3.1 Pro (High)"),
        1026 => Some("Claude Opus 4.6 (Thinking)"),
        1035 => Some("Claude Sonnet 4.6 (Thinking)"),
        1071 => Some("Gemini 3.6 Flash (High)"),
        1132 => Some("Gemini 3.5 Flash (High)"),
        1298 => Some("Gemini 3.7 Flash"),
        1318 => Some("Gemini 3.8 Flash (High)"),
        1319 => Some("Gemini 3.8 Flash (Medium)"),
        1320 => Some("Gemini 3.8 Flash"),
        1401 => Some("Claude Opus 5.5 (Medium)"),
        1402 => Some("Claude Opus 5.5 (High)"),
        1417 => Some("Gemini Argon (High)"),
        1418 => Some("Gemini Argon (Medium)"),
        1419 => Some("Gemini Argon (Low)"),
        1427 => Some("Gemini Carbon (High)"),
        1437 => Some("Gemini Carbon (Medium)"),
        1525 => Some("Gemini Hydrogen (High)"),
        1526 => Some("Gemini Hydrogen (Medium)"),
        1527 => Some("Gemini Hydrogen (Low)"),
        1528 => Some("Gemini Hydrogen (XHigh)"),
        1530 => Some("Gemini Hydrogen (High)"),
        1531 => Some("Gemini Hydrogen (XHigh)"),
        1532 => Some("Gemini Neon (High)"),
        1533 => Some("Gemini Neon (Medium)"),
        1535 => Some("Gemini Neon (XHigh)"),
        1537 => Some("Orchestrator (Neon)"),
        1667 => Some("Orchestrator (Carbon)"),
        1668 => Some("Orchestrator (Argon)"),
        1669 => Some("Gemini Hydrogen (Orchestrator)"),
        // Preserved non-colliding legacy Antigravity enum fallbacks
        1018 => Some("Gemini 3 Pro (High)"),
        1019 => Some("Gemini 3 Pro (Low)"),
        1027 => Some("Claude Opus 4.5 (Thinking)"),
        1028 => Some("Claude Sonnet 4.6 (Thinking)"),
        1029 => Some("Claude Opus 4.6 (Thinking)"),
        1030 => Some("Gemini 3 Flash"),
        1424 => Some("Gemini Carbon (Minimal)"),
        1425 => Some("Gemini Carbon (Low)"),
        1426 => Some("Gemini Carbon (Medium)"),
        1428 => Some("Gemini Carbon (XHigh)"),
        1534 => Some("Gemini Neon (High)"),
        1554 => Some("Gemini Helium (Low)"),
        1555 => Some("Gemini Helium (Medium)"),
        1556 => Some("Gemini Helium (High)"),
        1559 | 1562 => Some("Gemini Helium (XHigh)"),
        1570 => Some("Gemini Hydrogen (Low)"),
        1571 => Some("Gemini Hydrogen (Medium)"),
        1572 => Some("Gemini Hydrogen (High)"),
        1573 => Some("Gemini Hydrogen (XHigh)"),
        _ => None,
    }
}

/// Normalizes Antigravity and generic model strings into a unified canonical display name.
///
/// Specifically merges legacy `"Gemini 4 <Codename> (<Effort>)"` into `"Gemini <Codename> (<Effort>)"`
/// and folds `(Extra High)` effort labels to `(XHigh)`.
pub fn normalize_model_name(
    raw_name: Option<&str>,
    model_enum: Option<u32>,
    response_model: Option<&str>,
) -> String {
    let candidate = raw_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| model_enum.and_then(resolve_model_enum))
        .or_else(|| response_model.map(str::trim).filter(|s| !s.is_empty()));

    match candidate {
        Some(name) => canonicalize_model_string(name),
        None => match model_enum {
            Some(e) if e > 0 => format!("Model #{e}"),
            _ => "Unknown Model".to_string(),
        },
    }
}

/// Resolves legacy `"Model #<enum>"` placeholders when `resolve_model_enum` knows the enum
/// and canonicalizes non-empty model strings (e.g. `"Gemini 4 Argon ..."` / `"(Extra High)"`).
pub fn resolve_canonical_requested_model(requested_model: &str, model_enum: Option<u32>) -> String {
    if requested_model.starts_with("Model #") {
        let enum_id = model_enum.or_else(|| {
            requested_model
                .strip_prefix("Model #")
                .and_then(|s| s.trim().parse::<u32>().ok())
        });
        if let Some(resolved) = enum_id.and_then(resolve_model_enum) {
            return canonicalize_model_string(resolved);
        }
        requested_model.to_string()
    } else if !requested_model.trim().is_empty() {
        canonicalize_model_string(requested_model)
    } else {
        requested_model.to_string()
    }
}

/// Canonicalizes a non-empty model string.
pub fn canonicalize_model_string(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Unknown Model".to_string();
    }

    // Strip redundant whitespace and fold trailing `(Extra High)` effort labels to `(XHigh)`.
    let mut normalized = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    const EXTRA_HIGH_PAREN: &str = "(extra high)";
    if normalized.len() >= EXTRA_HIGH_PAREN.len()
        && normalized[normalized.len() - EXTRA_HIGH_PAREN.len()..]
            .eq_ignore_ascii_case(EXTRA_HIGH_PAREN)
    {
        let cut = normalized.len() - EXTRA_HIGH_PAREN.len();
        normalized.truncate(cut);
        normalized.push_str("(XHigh)");
    }

    // Merge "Gemini 4 <Codename>..." -> "Gemini <Codename>..." for codenames
    // (Neon, Carbon, Helium, Hydrogen, Argon).
    let lower = normalized.to_ascii_lowercase();
    for codename in ["neon", "carbon", "helium", "hydrogen", "argon"] {
        let prefix = format!("gemini 4 {codename}");
        if lower.starts_with(&prefix) {
            let suffix = &normalized[prefix.len()..];
            if suffix.is_empty() || suffix.starts_with([' ', '(', '-', '_']) {
                let cap_codename = title_case_first(codename);
                return format!("Gemini {cap_codename}{suffix}");
            }
        }
        let prefix_hyphen = format!("gemini-4-{codename}");
        if lower == prefix_hyphen {
            return format!("Gemini {}", title_case_first(codename));
        }
    }

    normalized
}

fn title_case_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Parses canonical name, model family, and optional reasoning effort tier.
pub fn parse_model_identity(name: &str) -> ModelIdentity {
    let canonical = canonicalize_model_string(name);
    let lower = canonical.to_ascii_lowercase();

    // Extract parenthetical effort suffix if present, e.g., "(XHigh)", "(High)", "(Medium)", "(Low)", "(Thinking)".
    let (base_part, effort) = if let Some(open_idx) = canonical.rfind('(')
        && canonical.ends_with(')')
        && open_idx + 1 < canonical.len() - 1
    {
        let inner = canonical[open_idx + 1..canonical.len() - 1].trim();
        let base = canonical[..open_idx].trim();
        let inner_norm = inner
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let effort_label = match inner_norm.as_str() {
            "minimal" => Some("Minimal".to_string()),
            "low" => Some("Low".to_string()),
            "medium" => Some("Medium".to_string()),
            "high" => Some("High".to_string()),
            "xhigh" | "extra high" => Some("XHigh".to_string()),
            "max" => Some("Max".to_string()),
            "thinking" => Some("Thinking".to_string()),
            _ => None,
        };
        if let Some(eff) = effort_label {
            (base, Some(eff))
        } else {
            (canonical.as_str(), None)
        }
    } else {
        (canonical.as_str(), extract_inline_effort(&lower))
    };

    let family = extract_model_family(&lower, base_part);

    ModelIdentity {
        canonical_name: canonical,
        family,
        effort,
    }
}

fn extract_inline_effort(lower: &str) -> Option<String> {
    if lower.contains("extra-high") || lower.contains("extra_high") || lower.contains("extra high")
    {
        return Some("XHigh".to_string());
    }
    // Check hyphen/space-delimited tokens for effort hints on backend IDs
    for token in lower.split(['-', '_', ' ', '/']) {
        match token {
            "xhigh" => return Some("XHigh".to_string()),
            "high" => return Some("High".to_string()),
            "medium" => return Some("Medium".to_string()),
            "low" => return Some("Low".to_string()),
            "minimal" => return Some("Minimal".to_string()),
            _ => {}
        }
    }
    None
}

fn extract_model_family(lower: &str, base_part: &str) -> String {
    // Orchestrator variants
    if lower.starts_with("orchestrator") {
        if lower.contains("neon") {
            return "Orchestrator (Neon)".to_string();
        }
        if lower.contains("carbon") {
            return "Orchestrator (Carbon)".to_string();
        }
        if lower.contains("argon") {
            return "Orchestrator (Argon)".to_string();
        }
        return "Orchestrator".to_string();
    }

    // Gemini codename families (covers both human names and backend slugs like `gemini-4-neon-control`)
    if lower.contains("neon") {
        return "Gemini Neon".to_string();
    }
    if lower.contains("carbon") {
        return "Gemini Carbon".to_string();
    }
    if lower.contains("helium") {
        return "Gemini Helium".to_string();
    }
    if lower.contains("hydrogen") {
        return "Gemini Hydrogen".to_string();
    }
    if lower.contains("argon") {
        return "Gemini Argon".to_string();
    }

    // Standard Gemini numbered families
    if lower.contains("gemini") {
        if (lower.contains("3.8") || lower.contains("3-8")) && lower.contains("flash") {
            return "Gemini 3.8 Flash".to_string();
        }
        if (lower.contains("3.7") || lower.contains("3-7")) && lower.contains("flash") {
            return "Gemini 3.7 Flash".to_string();
        }
        if (lower.contains("3.6") || lower.contains("3-6")) && lower.contains("flash") {
            return "Gemini 3.6 Flash".to_string();
        }
        if (lower.contains("3.5") || lower.contains("3-5")) && lower.contains("flash") {
            return "Gemini 3.5 Flash".to_string();
        }
        if (lower.contains("3.5") || lower.contains("3-5")) && lower.contains("pro") {
            return "Gemini 3.5 Pro".to_string();
        }
        if (lower.contains("3.1") || lower.contains("3-1")) && lower.contains("pro") {
            return "Gemini 3.1 Pro".to_string();
        }
        if (lower.contains("3.0") || lower.contains("gemini 3") || lower.contains("gemini-3"))
            && lower.contains("flash")
        {
            return "Gemini 3 Flash".to_string();
        }
        if (lower.contains("3.0") || lower.contains("gemini 3") || lower.contains("gemini-3"))
            && lower.contains("pro")
        {
            return "Gemini 3 Pro".to_string();
        }
        if (lower.contains("2.5") || lower.contains("2-5")) && lower.contains("flash-lite") {
            return "Gemini 2.5 Flash Lite".to_string();
        }
        if (lower.contains("2.5") || lower.contains("2-5")) && lower.contains("flash") {
            return "Gemini 2.5 Flash".to_string();
        }
        if (lower.contains("2.5") || lower.contains("2-5")) && lower.contains("pro") {
            return "Gemini 2.5 Pro".to_string();
        }
        if (lower.contains("2.0") || lower.contains("2-0")) && lower.contains("flash") {
            return "Gemini 2.0 Flash".to_string();
        }
    }

    // Claude families
    if lower.contains("claude")
        || lower.contains("opus")
        || lower.contains("sonnet")
        || lower.contains("haiku")
    {
        let tier = if lower.contains("opus") {
            "Opus"
        } else if lower.contains("sonnet") {
            "Sonnet"
        } else if lower.contains("haiku") {
            "Haiku"
        } else {
            ""
        };
        if !tier.is_empty() {
            let ver = if lower.contains("5.5") || lower.contains("5-5") {
                " 5.5"
            } else if lower.contains("4.6") || lower.contains("4-6") {
                " 4.6"
            } else if lower.contains("4.5") || lower.contains("4-5") {
                " 4.5"
            } else if lower.contains("4.1") || lower.contains("4-1") {
                " 4.1"
            } else if lower.contains("4") {
                " 4"
            } else if lower.contains("3.7") || lower.contains("3-7") {
                " 3.7"
            } else if lower.contains("3.5") || lower.contains("3-5") {
                " 3.5"
            } else {
                ""
            };
            return format!("Claude {tier}{ver}");
        }
    }

    // OpenAI / GPT families
    if lower.contains("gpt-oss") {
        return "GPT-OSS 120B".to_string();
    }
    if lower.contains("gpt-5") {
        return "GPT-5".to_string();
    }
    if lower.contains("gpt-4.1") {
        return "GPT-4.1".to_string();
    }
    if lower.contains("gpt-4o") {
        return "GPT-4o".to_string();
    }

    // Fallback: strip trailing version suffixes from base_part
    base_part.to_string()
}

/// Routing identity aligned with `agy-powertools`'s `computeModelIdentity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingModelIdentity {
    pub id: String,
    pub effort: Option<String>,
}

const KNOWN_RESPONSE_MODEL_ALIASES: &[(&str, &[&str])] = &[
    ("gemini-pro-orchestrator", &["gemini-pro-orchestrator"]),
    (
        "gemini-pro-orchestrator-argon",
        &[
            "gemini-pro-orchestrator-argon",
            "gemini-pro-orchestrator-g1-pro",
        ],
    ),
    (
        "gemini-pro-orchestrator-neon",
        &["gemini-pro-orchestrator-neon"],
    ),
    ("gemini-neon", &["gemini-4-neon"]),
    ("gemini-carbon", &["gemini-4-carbon"]),
    ("gemini-helium", &["gemini-4-helium"]),
    ("gemini-hydrogen", &["gemini-4-hydrogen"]),
    ("gemini-argon", &["gemini-4-argon"]),
    ("gemini-4-neon", &["gemini-neon"]),
    ("gemini-4-carbon", &["gemini-carbon"]),
    ("gemini-4-helium", &["gemini-helium"]),
    ("gemini-4-hydrogen", &["gemini-hydrogen"]),
    ("gemini-4-argon", &["gemini-argon"]),
];

fn known_response_model_aliases(id: &str) -> &'static [&'static str] {
    for &(key, aliases) in KNOWN_RESPONSE_MODEL_ALIASES {
        if key == id {
            return aliases;
        }
    }
    &[]
}

/// Canonicalizes a model token for routing comparisons (`agy-powertools` `canonicalModelToken`):
/// trims, lowercases, strips a leading `models/` prefix, and replaces `(\d+)\.(\d+)` with `$1-$2`.
pub fn canonical_model_token(value: &str) -> String {
    let lower = value.trim().to_ascii_lowercase();
    let stripped = lower.strip_prefix("models/").unwrap_or(&lower);
    replace_dot_versions(stripped)
}

fn replace_dot_versions(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.'
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
        {
            out.push('-');
            i += 1;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn strip_parentheticals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'('
            && let Some(rel_close) = s[i + 1..].find(')')
        {
            i += 1 + rel_close + 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_ws_to_hyphen(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join("-")
}

fn normalize_claude_dot_version(s: &str) -> String {
    for prefix in ["claude-opus-", "claude-sonnet-", "claude-haiku-"] {
        if let Some(pos) = s.find(prefix) {
            let ver_start = pos + prefix.len();
            let bytes = s.as_bytes();
            let mut j = ver_start;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > ver_start
                && j + 1 < bytes.len()
                && bytes[j] == b'.'
                && bytes[j + 1].is_ascii_digit()
            {
                let mut out = String::with_capacity(s.len());
                out.push_str(&s[..j]);
                out.push('-');
                out.push_str(&s[j + 1..]);
                return out;
            }
        }
    }
    s.to_string()
}

fn extract_routing_effort(raw: &str) -> Option<String> {
    // 1. Parenthetical effort: `(low|medium|high|xhigh|extra\s+high|max|minimal|thinking)`
    let mut rest = raw;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let inner = &after_open[..close];
        if !inner.is_empty()
            && !inner.starts_with(char::is_whitespace)
            && !inner.ends_with(char::is_whitespace)
        {
            let norm = inner
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            let matched = match norm.as_str() {
                "low" => Some("low"),
                "medium" => Some("medium"),
                "high" => Some("high"),
                "xhigh" | "extra high" => Some("xhigh"),
                "max" => Some("max"),
                "minimal" => Some("minimal"),
                "thinking" => Some("thinking"),
                _ => None,
            };
            if let Some(eff) = matched {
                return Some(eff.to_string());
            }
        }
        rest = &after_open[close + 1..];
    }

    // 2. Trailing `[-_\s](low|medium|high|xhigh|extra\s+high|max|minimal)$` (note: excludes `thinking`)
    let lower = raw.to_ascii_lowercase();
    if let Some(before_high) = lower.strip_suffix("high") {
        let trimmed_ws = before_high.trim_end_matches(|c: char| c.is_ascii_whitespace());
        if trimmed_ws.len() < before_high.len()
            && let Some(before_extra) = trimmed_ws.strip_suffix("extra")
            && before_extra
                .chars()
                .next_back()
                .is_some_and(|c| c == '-' || c == '_' || c.is_ascii_whitespace())
        {
            return Some("xhigh".to_string());
        }
    }
    for (suffix, normalized) in [
        ("extra-high", "xhigh"),
        ("extra_high", "xhigh"),
        ("xhigh", "xhigh"),
        ("medium", "medium"),
        ("minimal", "minimal"),
        ("high", "high"),
        ("low", "low"),
        ("max", "max"),
    ] {
        if let Some(prefix) = lower.strip_suffix(suffix)
            && prefix
                .chars()
                .next_back()
                .is_some_and(|c| c == '-' || c == '_' || c.is_ascii_whitespace())
        {
            return Some(normalized.to_string());
        }
    }
    None
}

fn strip_trailing_ws_effort(s: &str) -> &str {
    let lower = s.to_ascii_lowercase();
    if let Some(before_high) = lower.strip_suffix("high") {
        let trimmed_ws = before_high.trim_end_matches(|c: char| c.is_ascii_whitespace());
        if trimmed_ws.len() < before_high.len()
            && let Some(before_extra) = trimmed_ws.strip_suffix("extra")
        {
            let before_sep = before_extra.trim_end_matches(|c: char| c.is_ascii_whitespace());
            if before_sep.len() < before_extra.len() {
                return &s[..before_sep.len()];
            }
        }
    }
    for suffix in [
        "thinking", "minimal", "medium", "xhigh", "high", "low", "max",
    ] {
        if let Some(before) = lower.strip_suffix(suffix) {
            let trimmed = before.trim_end_matches(|c: char| c.is_ascii_whitespace());
            if trimmed.len() < before.len() {
                return &s[..trimmed.len()];
            }
        }
    }
    s
}

fn has_parenthetical_orchestrator(raw: &str) -> bool {
    let mut rest = raw;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        if after_open[..close]
            .trim()
            .eq_ignore_ascii_case("orchestrator")
        {
            return true;
        }
        rest = &after_open[close + 1..];
    }
    false
}

/// Computes the canonical backend routing identity `(id, effort)` aligned with `agy-powertools`.
pub fn routing_model_identity(label: &str) -> RoutingModelIdentity {
    let raw = label.trim();
    if raw.is_empty() {
        return RoutingModelIdentity {
            id: String::new(),
            effort: None,
        };
    }

    let effort = extract_routing_effort(raw);

    // Match `^orchestrator(?:\s*\(([^)]+)\)|\s+(.+))?$` (case-insensitive)
    if raw.len() >= "orchestrator".len()
        && raw[.."orchestrator".len()].eq_ignore_ascii_case("orchestrator")
    {
        let rest = &raw["orchestrator".len()..];
        let rest_ts = rest.trim_start();
        let orch_tail = if rest.is_empty() {
            Some("")
        } else if rest_ts.starts_with('(')
            && rest_ts.ends_with(')')
            && !rest_ts[1..rest_ts.len() - 1].contains(')')
        {
            Some(&rest_ts[1..rest_ts.len() - 1])
        } else if rest.starts_with(|c: char| c.is_ascii_whitespace()) && !rest_ts.is_empty() {
            Some(rest_ts)
        } else {
            None
        };

        if let Some(raw_tail) = orch_tail {
            let without_parens = strip_parentheticals(raw_tail);
            let tail = strip_trailing_ws_effort(&without_parens)
                .trim()
                .to_ascii_lowercase();
            if tail.contains("claude") {
                let norm = normalize_claude_dot_version(&collapse_ws_to_hyphen(&tail));
                return RoutingModelIdentity {
                    id: format!("orchestrator-{norm}"),
                    effort,
                };
            }
            let variant = ["neon", "carbon", "argon", "hydrogen", "helium"]
                .into_iter()
                .find(|c| tail.ends_with(c))
                .map(str::to_string)
                .unwrap_or_else(|| collapse_ws_to_hyphen(&tail));
            let id = if variant.is_empty() || variant == "carbon" {
                "gemini-pro-orchestrator".to_string()
            } else {
                format!("gemini-pro-orchestrator-{variant}")
            };
            return RoutingModelIdentity { id, effort };
        }
    }

    let lower = raw.to_ascii_lowercase();
    let mut id = collapse_ws_to_hyphen(strip_parentheticals(&lower).trim());
    for suffix in [
        "-extra-high",
        "-xhigh",
        "-medium",
        "-minimal",
        "-high",
        "-low",
        "-max",
    ] {
        if let Some(stripped) = id.strip_suffix(suffix) {
            id = stripped.to_string();
            break;
        }
    }
    id = normalize_claude_dot_version(&id);
    if let Some(rest) = id.strip_prefix("gemini-4-")
        && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    {
        id = format!("gemini-{rest}");
    }

    RoutingModelIdentity { id, effort }
}

/// Classifies routing alignment between the requested model, optional `modelEnum`,
/// and actual `responseModel`, aligned 1-to-1 with `agy-powertools`'s `classifyModelRouting`.
pub fn classify_routing_with_enum(
    requested_model: &str,
    model_enum: Option<u32>,
    response_model: Option<&str>,
) -> RoutingStatus {
    let Some(raw_response) = response_model.map(str::trim).filter(|s| !s.is_empty()) else {
        return RoutingStatus::Matched;
    };

    let raw_model = requested_model.trim();
    let identity = routing_model_identity(raw_model);
    if identity.id.is_empty() {
        return RoutingStatus::Matched;
    }

    let is_placeholder =
        raw_model.starts_with("Model #") || raw_model.eq_ignore_ascii_case("Unknown Model");

    // Preserve exact human-formatted canonical equality (e.g. "Gemini Neon (XHigh)" vs "Gemini 4 Neon (XHigh)")
    if !is_placeholder
        && canonicalize_model_string(raw_model)
            .eq_ignore_ascii_case(&canonicalize_model_string(raw_response))
    {
        return RoutingStatus::Matched;
    }

    let resp_canon = canonical_model_token(raw_response);
    let id_canon = canonical_model_token(&identity.id);

    let mut bases: Vec<String> = Vec::with_capacity(4);
    let mut push_unique = |tok: String| {
        if !tok.is_empty() && !bases.contains(&tok) {
            bases.push(tok);
        }
    };
    push_unique(id_canon);
    for &alias in known_response_model_aliases(&identity.id) {
        push_unique(canonical_model_token(alias));
    }
    if model_enum == Some(1669)
        || ((identity.id == "gemini-4-hydrogen" || identity.id == "gemini-hydrogen")
            && has_parenthetical_orchestrator(raw_model))
    {
        push_unique("gemini-flash-worker-agy".to_string());
    }

    // Exact match against official base aliases with or without `-<effort>`
    if bases.iter().any(|b| b == &resp_canon) {
        return RoutingStatus::Matched;
    }
    if let Some(ref eff) = identity.effort
        && bases.iter().any(|b| {
            resp_canon.len() == b.len() + 1 + eff.len()
                && resp_canon.starts_with(b.as_str())
                && resp_canon.as_bytes()[b.len()] == b'-'
                && &resp_canon[b.len() + 1..] == eff.as_str()
        })
    {
        return RoutingStatus::Matched;
    }

    // Longest-first `{base}-*` suffix classification -> Variant
    bases.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    for base in &bases {
        if resp_canon.len() > base.len()
            && resp_canon.starts_with(base.as_str())
            && resp_canon.as_bytes()[base.len()] == b'-'
        {
            return RoutingStatus::Variant;
        }
    }

    // Safe placeholder fallback for unresolved enum-only or unknown requested labels
    if is_placeholder {
        return RoutingStatus::Variant;
    }

    RoutingStatus::Mismatch
}

/// Classifies routing alignment between the requested canonical model and actual `responseModel`.
pub fn classify_routing(requested_model: &str, response_model: Option<&str>) -> RoutingStatus {
    classify_routing_with_enum(requested_model, None, response_model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_gemini_4_and_enum_equivalents() {
        let a = normalize_model_name(Some("Gemini 4 Neon (XHigh)"), None, None);
        let b = normalize_model_name(Some("Gemini Neon (XHigh)"), None, None);
        let c = normalize_model_name(None, Some(1535), None);
        assert_eq!(a, "Gemini Neon (XHigh)");
        assert_eq!(b, "Gemini Neon (XHigh)");
        assert_eq!(c, "Gemini Neon (XHigh)");

        let id_a = parse_model_identity(&a);
        assert_eq!(id_a.family, "Gemini Neon");
        assert_eq!(id_a.effort.as_deref(), Some("XHigh"));

        assert_eq!(resolve_model_enum(1427), Some("Gemini Carbon (High)"));
        assert_eq!(resolve_model_enum(1556), Some("Gemini Helium (High)"));
        assert_eq!(resolve_model_enum(1559), Some("Gemini Helium (XHigh)"));
        assert_eq!(resolve_model_enum(1562), Some("Gemini Helium (XHigh)"));

        // Argon normalization, (Extra High) -> (XHigh) folding, and Orchestrator/Claude 5.5 families
        assert_eq!(
            normalize_model_name(Some("Gemini 4 Argon (Medium)"), None, None),
            "Gemini Argon (Medium)"
        );
        assert_eq!(
            normalize_model_name(Some("Gemini 4 Argon (Extra High)"), None, None),
            "Gemini Argon (XHigh)"
        );
        let argon = parse_model_identity("Gemini 4 Argon (Extra High)");
        assert_eq!(argon.canonical_name, "Gemini Argon (XHigh)");
        assert_eq!(argon.family, "Gemini Argon");
        assert_eq!(argon.effort.as_deref(), Some("XHigh"));

        let orch_argon = parse_model_identity("Orchestrator (Argon)");
        assert_eq!(orch_argon.family, "Orchestrator (Argon)");
        assert_eq!(orch_argon.effort, None);

        let opus55 = parse_model_identity("Claude Opus 5.5 (Medium)");
        assert_eq!(opus55.family, "Claude Opus 5.5");
        assert_eq!(opus55.effort.as_deref(), Some("Medium"));

        // Verified Antigravity 2.31.0 descriptor mappings
        let verified_enums = [
            (342, "GPT-OSS 120B (Medium)"),
            (1016, "Gemini 3.1 Pro (High)"),
            (1026, "Claude Opus 4.6 (Thinking)"),
            (1035, "Claude Sonnet 4.6 (Thinking)"),
            (1071, "Gemini 3.6 Flash (High)"),
            (1132, "Gemini 3.5 Flash (High)"),
            (1298, "Gemini 3.7 Flash"),
            (1318, "Gemini 3.8 Flash (High)"),
            (1319, "Gemini 3.8 Flash (Medium)"),
            (1320, "Gemini 3.8 Flash"),
            (1401, "Claude Opus 5.5 (Medium)"),
            (1402, "Claude Opus 5.5 (High)"),
            (1417, "Gemini Argon (High)"),
            (1418, "Gemini Argon (Medium)"),
            (1419, "Gemini Argon (Low)"),
            (1427, "Gemini Carbon (High)"),
            (1437, "Gemini Carbon (Medium)"),
            (1525, "Gemini Hydrogen (High)"),
            (1526, "Gemini Hydrogen (Medium)"),
            (1527, "Gemini Hydrogen (Low)"),
            (1528, "Gemini Hydrogen (XHigh)"),
            (1530, "Gemini Hydrogen (High)"),
            (1531, "Gemini Hydrogen (XHigh)"),
            (1532, "Gemini Neon (High)"),
            (1533, "Gemini Neon (Medium)"),
            (1535, "Gemini Neon (XHigh)"),
            (1537, "Orchestrator (Neon)"),
            (1667, "Orchestrator (Carbon)"),
            (1668, "Orchestrator (Argon)"),
            (1669, "Gemini Hydrogen (Orchestrator)"),
        ];
        for (enum_id, expected) in verified_enums {
            assert_eq!(
                resolve_model_enum(enum_id),
                Some(expected),
                "enum {enum_id} mismatch"
            );
        }
    }

    #[test]
    fn classifies_matched_variant_and_mismatch() {
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", None),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("Gemini 4 Neon (XHigh)")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-4-neon-xhigh")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Carbon (High)", Some("gemini-4-carbon-high")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-4-neon-control")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini Helium (XHigh)", Some("gemini-helium-tiered-xhigh")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("Gemini Helium (High)")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing(
                "Claude Opus 4.6 (Thinking)",
                Some("claude-sonnet-4-6-20260201")
            ),
            RoutingStatus::Mismatch
        );
    }

    #[test]
    fn agy_powertools_aligned_routing_classification_matrix() {
        // Omitted effort suffixes & official backend aliases -> Matched
        assert_eq!(
            classify_routing("Gemini Helium (XHigh)", Some("gemini-4-helium")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Helium (XHigh)", Some("gemini-helium")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini 4 Neon (XHigh)", Some("gemini-neon")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-neon")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Carbon (High)", Some("gemini-carbon")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Hydrogen (High)", Some("gemini-hydrogen")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Argon (Medium)", Some("gemini-argon")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini Argon (Extra High)", Some("gemini-4-argon-xhigh")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Claude Opus 5.5 (Medium)", Some("claude-opus-5-5-medium")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing(
                "Orchestrator (Argon)",
                Some("gemini-pro-orchestrator-g1-pro")
            ),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Orchestrator (Carbon)", Some("gemini-pro-orchestrator")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Orchestrator (Neon)", Some("gemini-pro-orchestrator-neon")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing(
                "Gemini Hydrogen (Orchestrator)",
                Some("gemini-flash-worker-agy")
            ),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing(
                "Gemini 4 Hydrogen (Orchestrator)",
                Some("gemini-flash-worker-agy")
            ),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing_with_enum(
                "Gemini 4 Hydrogen (High)",
                Some(1669),
                Some("gemini-flash-worker-agy")
            ),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini 3.8 Flash (High)", Some("models/gemini-3-8-flash")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("Gemini 4 Neon (High)", Some("")),
            RoutingStatus::Matched
        );
        assert_eq!(
            classify_routing("", Some("gemini-neon")),
            RoutingStatus::Matched
        );

        // Longest-first `{base}-*` suffixes & effort differences -> Variant
        assert_eq!(
            classify_routing("Gemini 4 Neon (XHigh)", Some("gemini-neon-a")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-neon-control")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-4-neon-control")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini 3.8 Flash (High)", Some("gemini-3.8-flash-n")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing(
                "Gemini 4 Hydrogen (XHigh)",
                Some("gemini-hydrogen-tiered-xhigh")
            ),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Gemini 4 Argon (Medium)", Some("gemini-argon-trial")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Claude Opus 5.5 (Medium)", Some("claude-opus-5-5-low")),
            RoutingStatus::Variant
        );

        // Unresolved placeholder fallback -> Variant (never false Mismatch)
        assert_eq!(
            classify_routing_with_enum("Model #9999", Some(9999), Some("gemini-4-neon")),
            RoutingStatus::Variant
        );
        assert_eq!(
            classify_routing("Unknown Model", Some("gemini-4-neon")),
            RoutingStatus::Variant
        );

        // Cross-family substitutions -> Mismatch
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-4-helium")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-helium")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing("Gemini Neon (XHigh)", Some("gemini-carbon")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing("Gemini 4 Neon (XHigh)", Some("gemini-hydrogen")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing("Claude Opus 5.5 (Medium)", Some("gemini-neon")),
            RoutingStatus::Mismatch
        );
        assert_eq!(
            classify_routing("Gemini Helium (XHigh)", Some("gemini-neon-control")),
            RoutingStatus::Mismatch
        );
    }
}
