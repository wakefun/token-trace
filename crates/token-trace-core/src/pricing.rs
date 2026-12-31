use crate::model::NormalizedTokenUsage;
use crate::models_norm::parse_model_identity;

/// Offline API-equivalent reference pricing rates in USD per 1,000,000 tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPricingRate {
    pub input_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
    pub output_per_m: f64,
}

/// Result of offline API-equivalent USD cost and prompt-cache savings estimation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostEstimate {
    pub total_cost_usd: f64,
    pub cache_savings_usd: f64,
}

/// Looks up bundled offline API-equivalent reference pricing for a normalized model family name
/// (e.g. `"Gemini Neon"`, `"Claude Opus 4.6"`).
///
/// Returns `None` for unmapped / custom models so callers display `—` rather than `$0.00`.
pub fn lookup_pricing_by_family(family: &str) -> Option<ModelPricingRate> {
    let family = family.to_ascii_lowercase();

    match family.as_str() {
        // Antigravity Gemini 4 codename families (API-equivalent reference tiers)
        "gemini neon" | "orchestrator (neon)" => Some(ModelPricingRate {
            input_per_m: 2.50,
            cache_read_per_m: 0.25,
            cache_write_per_m: 2.50,
            output_per_m: 15.00,
        }),
        "gemini carbon"
        | "orchestrator (carbon)"
        | "gemini argon"
        | "orchestrator (argon)"
        | "orchestrator" => Some(ModelPricingRate {
            input_per_m: 1.25,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
            output_per_m: 10.00,
        }),
        "gemini helium" => Some(ModelPricingRate {
            input_per_m: 0.50,
            cache_read_per_m: 0.05,
            cache_write_per_m: 0.50,
            output_per_m: 3.00,
        }),
        "gemini hydrogen" => Some(ModelPricingRate {
            input_per_m: 0.15,
            cache_read_per_m: 0.015,
            cache_write_per_m: 0.15,
            output_per_m: 0.60,
        }),
        // Gemini 2.x / 3.x API reference rates
        "gemini 3.5 pro" | "gemini 3.1 pro" | "gemini 3 pro" => Some(ModelPricingRate {
            input_per_m: 2.00,
            cache_read_per_m: 0.20,
            cache_write_per_m: 2.00,
            output_per_m: 12.00,
        }),
        "gemini 3.8 flash" | "gemini 3.7 flash" | "gemini 3.6 flash" | "gemini 3.5 flash"
        | "gemini 3 flash" => Some(ModelPricingRate {
            input_per_m: 0.50,
            cache_read_per_m: 0.05,
            cache_write_per_m: 0.50,
            output_per_m: 3.00,
        }),
        "gemini 2.5 pro" => Some(ModelPricingRate {
            input_per_m: 1.25,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
            output_per_m: 10.00,
        }),
        "gemini 2.5 flash" => Some(ModelPricingRate {
            input_per_m: 0.30,
            cache_read_per_m: 0.03,
            cache_write_per_m: 0.30,
            output_per_m: 2.50,
        }),
        "gemini 2.5 flash lite" | "gemini 2.0 flash" => Some(ModelPricingRate {
            input_per_m: 0.10,
            cache_read_per_m: 0.01,
            cache_write_per_m: 0.10,
            output_per_m: 0.40,
        }),
        // Anthropic Claude API reference rates
        "claude opus 5.5" => Some(ModelPricingRate {
            input_per_m: 4.00,
            cache_read_per_m: 0.20,
            cache_write_per_m: 5.00,
            output_per_m: 20.00,
        }),
        "claude sonnet 5.5" => Some(ModelPricingRate {
            input_per_m: 2.00,
            cache_read_per_m: 0.10,
            cache_write_per_m: 2.50,
            output_per_m: 10.00,
        }),
        "claude opus 4.6" | "claude opus 4.5" | "claude opus 4.1" | "claude opus 4" => {
            Some(ModelPricingRate {
                input_per_m: 15.00,
                cache_read_per_m: 1.50,
                cache_write_per_m: 18.75,
                output_per_m: 75.00,
            })
        }
        "claude sonnet 4.6" | "claude sonnet 4.5" | "claude sonnet 4" | "claude sonnet 3.7"
        | "claude sonnet 3.5" => Some(ModelPricingRate {
            input_per_m: 3.00,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
            output_per_m: 15.00,
        }),
        "claude haiku 4.5" | "claude haiku 3.5" | "claude haiku" => Some(ModelPricingRate {
            input_per_m: 0.80,
            cache_read_per_m: 0.08,
            cache_write_per_m: 1.00,
            output_per_m: 4.00,
        }),
        // OpenAI reference rates
        "gpt-5" => Some(ModelPricingRate {
            input_per_m: 1.25,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
            output_per_m: 10.00,
        }),
        "gpt-4.1" => Some(ModelPricingRate {
            input_per_m: 2.00,
            cache_read_per_m: 0.50,
            cache_write_per_m: 2.00,
            output_per_m: 8.00,
        }),
        "gpt-4o" => Some(ModelPricingRate {
            input_per_m: 2.50,
            cache_read_per_m: 1.25,
            cache_write_per_m: 2.50,
            output_per_m: 10.00,
        }),
        "gpt-oss 120b" => Some(ModelPricingRate {
            input_per_m: 0.15,
            cache_read_per_m: 0.075,
            cache_write_per_m: 0.15,
            output_per_m: 0.60,
        }),
        _ => None,
    }
}

/// Looks up bundled offline API-equivalent reference pricing for a normalized model name.
///
/// Returns `None` for unmapped / custom models so callers display `—` rather than `$0.00`.
pub fn lookup_pricing(model_name: &str) -> Option<ModelPricingRate> {
    let id = parse_model_identity(model_name);
    lookup_pricing_by_family(&id.family)
}

/// Computes API-equivalent USD cost and prompt-cache savings using a pre-resolved [`ModelPricingRate`].
///
/// Cache savings formula: `cache_read * max(0, input_rate - cache_read_rate) / 1_000_000`.
pub fn estimate_cost_with_rate(
    rate: ModelPricingRate,
    tokens: &NormalizedTokenUsage,
) -> CostEstimate {
    let total_cost_usd = (tokens.uncached_input as f64 * rate.input_per_m
        + tokens.cache_read as f64 * rate.cache_read_per_m
        + tokens.cache_write as f64 * rate.cache_write_per_m
        + tokens.output_tokens as f64 * rate.output_per_m)
        / 1_000_000.0;
    let cache_savings_usd = (tokens.cache_read as f64)
        * (rate.input_per_m - rate.cache_read_per_m).max(0.0)
        / 1_000_000.0;

    CostEstimate {
        total_cost_usd,
        cache_savings_usd,
    }
}

/// Estimates API-equivalent USD cost and prompt-cache savings for a request.
///
/// Cache savings formula: `cache_read * max(0, input_rate - cache_read_rate) / 1_000_000`.
pub fn estimate_cost(model_name: &str, tokens: &NormalizedTokenUsage) -> Option<CostEstimate> {
    let rate = lookup_pricing(model_name)?;
    Some(estimate_cost_with_rate(rate, tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_model_computes_cost_and_cache_savings_unmapped_returns_none() {
        let tokens = NormalizedTokenUsage::from_raw(10_000, 100_000, 0, 2_000, 1_000, 1_000, true);
        let est = estimate_cost("Gemini Neon (XHigh)", &tokens).expect("mapped model");
        // input: 10k * 2.50 / 1M = 0.025
        // cache: 100k * 0.25 / 1M = 0.025
        // output: 2k * 15.00 / 1M = 0.030
        // total = 0.080
        assert!((est.total_cost_usd - 0.080).abs() < 1e-9);
        // savings: 100k * (2.50 - 0.25) / 1M = 0.225
        assert!((est.cache_savings_usd - 0.225).abs() < 1e-9);

        assert!(estimate_cost("my-unmapped-local-llm-7b", &tokens).is_none());
        assert!(lookup_pricing("Gemini Argon (High)").is_some());
        assert!(lookup_pricing("Gemini 4 Argon (Extra High)").is_some());
        assert!(lookup_pricing("Orchestrator (Argon)").is_some());
        assert!(lookup_pricing("Orchestrator (Carbon)").is_some());
        assert!(lookup_pricing("Orchestrator (Neon)").is_some());
        assert!(lookup_pricing("Claude Opus 5.5 (Medium)").is_some());
        assert!(lookup_pricing("Gemini 3.8 Flash (High)").is_some());
    }
}
