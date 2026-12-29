use crate::model::RoutingStatus;

/// Parsed canonical identity of a model string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelIdentity {
    pub canonical_name: String,
    pub family: String,
    pub effort: Option<String>,
}

/// Known Antigravity numeric `modelEnum` mappings to canonical human display names.
pub fn resolve_model_enum(model_enum: u32) -> Option<&'static str> {
    match model_enum {
        // Gemini Carbon family
        1424 => Some("Gemini Carbon (Minimal)"),
        1425 => Some("Gemini Carbon (Low)"),
        1426 => Some("Gemini Carbon (Medium)"),
        1427 => Some("Gemini Carbon (High)"),
        1428 => Some("Gemini Carbon (XHigh)"),
        // Gemini Neon family
        1531 => Some("Gemini Neon (Minimal)"),
        1532 => Some("Gemini Neon (Low)"),
        1533 => Some("Gemini Neon (Medium)"),
        1534 => Some("Gemini Neon (High)"),
        1535 => Some("Gemini Neon (XHigh)"),
        // Gemini Helium family
        1554 => Some("Gemini Helium (Low)"),
        1555 => Some("Gemini Helium (Medium)"),
        1556 => Some("Gemini Helium (High)"),
        1559 | 1562 => Some("Gemini Helium (XHigh)"),
        // Gemini Hydrogen family
        1570 => Some("Gemini Hydrogen (Low)"),
        1571 => Some("Gemini Hydrogen (Medium)"),
        1572 => Some("Gemini Hydrogen (High)"),
        1573 => Some("Gemini Hydrogen (XHigh)"),
        // Gemini 2.5 / 3.x / Claude / GPT common Antigravity enums
        1018 => Some("Gemini 3 Pro (High)"),
        1019 => Some("Gemini 3 Pro (Low)"),
        1026 => Some("Claude Sonnet 4.5 (Thinking)"),
        1027 => Some("Claude Opus 4.5 (Thinking)"),
        1028 => Some("Claude Sonnet 4.6 (Thinking)"),
        1029 => Some("Claude Opus 4.6 (Thinking)"),
        1030 => Some("Gemini 3 Flash"),
        1035 => Some("GPT-OSS 120B (Medium)"),
        _ => None,
    }
}

/// Normalizes Antigravity and generic model strings into a unified canonical display name.
///
/// Specifically merges legacy `"Gemini 4 <Codename> (<Effort>)"` into `"Gemini <Codename> (<Effort>)"`.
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

/// Canonicalizes a non-empty model string.
pub fn canonicalize_model_string(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Unknown Model".to_string();
    }

    // Merge "Gemini 4 <Codename>..." -> "Gemini <Codename>..." for codenames (Neon, Carbon, Helium, Hydrogen).
    let lower = trimmed.to_ascii_lowercase();
    for codename in ["neon", "carbon", "helium", "hydrogen"] {
        let prefix = format!("gemini 4 {codename}");
        if lower.starts_with(&prefix) {
            let rest = &trimmed["gemini 4 ".len()..];
            // Title-case codename while preserving effort suffix
            let cap_codename = title_case_first(codename);
            let suffix = &rest[codename.len()..];
            return format!("Gemini {cap_codename}{suffix}");
        }
        let prefix_hyphen = format!("gemini-4-{codename}");
        if lower == prefix_hyphen {
            return format!("Gemini {}", title_case_first(codename));
        }
    }

    // Strip redundant whitespace
    trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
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
        let known_effort = matches!(
            inner.to_ascii_lowercase().as_str(),
            "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "thinking"
        );
        if known_effort {
            (base, Some(inner.to_string()))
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

    // Standard Gemini numbered families
    if lower.contains("gemini") {
        if lower.contains("3.5") && lower.contains("flash") {
            return "Gemini 3.5 Flash".to_string();
        }
        if lower.contains("3.5") && lower.contains("pro") {
            return "Gemini 3.5 Pro".to_string();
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
        if lower.contains("2.5") && lower.contains("flash-lite") {
            return "Gemini 2.5 Flash Lite".to_string();
        }
        if lower.contains("2.5") && lower.contains("flash") {
            return "Gemini 2.5 Flash".to_string();
        }
        if lower.contains("2.5") && lower.contains("pro") {
            return "Gemini 2.5 Pro".to_string();
        }
        if lower.contains("2.0") && lower.contains("flash") {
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
            let ver = if lower.contains("4.6") || lower.contains("4-6") {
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

/// Classifies routing alignment between the requested canonical model and actual `responseModel`.
pub fn classify_routing(requested_model: &str, response_model: Option<&str>) -> RoutingStatus {
    let Some(resp_raw) = response_model.map(str::trim).filter(|s| !s.is_empty()) else {
        return RoutingStatus::Matched;
    };

    let req_id = parse_model_identity(requested_model);
    let resp_id = parse_model_identity(resp_raw);

    if req_id
        .canonical_name
        .eq_ignore_ascii_case(&resp_id.canonical_name)
    {
        return RoutingStatus::Matched;
    }

    // Also treat exact normalized slug equality (ignoring spaces/hyphens/parentheses) as Matched
    if compact_slug(&req_id.canonical_name) == compact_slug(&resp_id.canonical_name) {
        return RoutingStatus::Matched;
    }

    // If the requested model was unknown/enum-only fallback, do not falsely report Mismatch
    if req_id.canonical_name.starts_with("Model #") || req_id.canonical_name == "Unknown Model" {
        return RoutingStatus::Variant;
    }

    if req_id.family.eq_ignore_ascii_case(&resp_id.family) {
        RoutingStatus::Variant
    } else {
        RoutingStatus::Mismatch
    }
}

fn compact_slug(s: &str) -> String {
    let raw: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    // Treat `gemini4<codename>...` and `gemini<codename>...` as canonical equivalents
    for codename in ["neon", "carbon", "helium", "hydrogen"] {
        let prefix = format!("gemini4{codename}");
        if let Some(rest) = raw.strip_prefix(&prefix) {
            return format!("gemini{codename}{rest}");
        }
    }
    raw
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
}
