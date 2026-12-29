use serde::{Deserialize, Serialize};

/// Compact unit formatting mode toggled in the UI (`K/M` vs `万/亿`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UnitMode {
    #[default]
    Km,
    WanYi,
}

impl UnitMode {
    pub fn label(self) -> &'static str {
        match self {
            UnitMode::Km => "K/M",
            UnitMode::WanYi => "万/亿",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            UnitMode::Km => UnitMode::WanYi,
            UnitMode::WanYi => UnitMode::Km,
        }
    }
}

/// Formats an integer count using the selected compact unit mode (`K/M` or `万/亿`).
pub fn format_compact_count(value: u64, mode: UnitMode) -> String {
    match mode {
        UnitMode::Km => {
            if value < 1_000 {
                value.to_string()
            } else if value < 1_000_000 {
                format!("{:.1}K", value as f64 / 1_000.0)
            } else if value < 1_000_000_000 {
                format!("{:.2}M", value as f64 / 1_000_000.0)
            } else {
                format!("{:.2}B", value as f64 / 1_000_000_000.0)
            }
        }
        UnitMode::WanYi => {
            if value < 10_000 {
                value.to_string()
            } else if value < 100_000_000 {
                format!("{:.1}万", value as f64 / 10_000.0)
            } else {
                format!("{:.2}亿", value as f64 / 100_000_000.0)
            }
        }
    }
}

/// Formats an exact raw integer with ASCII thousands commas (e.g., `1,234,567`).
pub fn format_comma_u64(value: u64) -> String {
    let s = value.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Formats a gated cache hit rate (`None` -> `—`, `0` -> `0.0%`, `(0, 1%)` -> `<1%`, else `XX.X%`).
pub fn format_cache_hit_rate(rate: Option<f64>) -> String {
    let Some(r) = rate else {
        return "—".to_string();
    };
    if !r.is_finite() || r <= 0.0 {
        "0.0%".to_string()
    } else if r < 0.01 {
        "<1%".to_string()
    } else {
        format!("{:.1}%", (r * 100.0).min(100.0))
    }
}

/// Formats USD estimate (`None` -> `—`).
pub fn format_usd(usd: Option<f64>) -> String {
    let Some(v) = usd else {
        return "—".to_string();
    };
    if !v.is_finite() {
        return "—".to_string();
    }
    if v == 0.0 {
        "$0.00".to_string()
    } else if v < 0.01 {
        format!("${v:.4}")
    } else {
        format!("${v:.2}")
    }
}

/// Formats throughput in `tok/s` (`None` -> `—`).
pub fn format_tps(tps: Option<f64>) -> String {
    match tps {
        Some(v) if v.is_finite() && v > 0.0 => format!("{v:.1} tok/s"),
        _ => "—".to_string(),
    }
}

/// Formats duration in ms/s (`None` -> `—`).
pub fn format_duration_ms(ms: Option<u64>) -> String {
    let Some(v) = ms else {
        return "—".to_string();
    };
    if v == 0 {
        return "0ms".to_string();
    }
    if v < 1_000 {
        format!("{v}ms")
    } else if v < 60_000 {
        format!("{:.2}s", v as f64 / 1_000.0)
    } else {
        let mins = v / 60_000;
        let secs = (v % 60_000) as f64 / 1_000.0;
        format!("{mins}m {secs:.1}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_compact_units_and_commas() {
        assert_eq!(format_compact_count(850, UnitMode::Km), "850");
        assert_eq!(format_compact_count(12_345, UnitMode::Km), "12.3K");
        assert_eq!(format_compact_count(1_250_000, UnitMode::Km), "1.25M");
        assert_eq!(format_compact_count(2_500_000_000, UnitMode::Km), "2.50B");

        assert_eq!(format_compact_count(9_999, UnitMode::WanYi), "9999");
        assert_eq!(format_compact_count(12_345, UnitMode::WanYi), "1.2万");
        assert_eq!(format_compact_count(125_000_000, UnitMode::WanYi), "1.25亿");

        assert_eq!(format_comma_u64(0), "0");
        assert_eq!(format_comma_u64(999), "999");
        assert_eq!(format_comma_u64(1_000), "1,000");
        assert_eq!(format_comma_u64(12_345_678), "12,345,678");
    }

    #[test]
    fn formats_cache_hit_rate_distinctly() {
        assert_eq!(format_cache_hit_rate(None), "—");
        assert_eq!(format_cache_hit_rate(Some(0.0)), "0.0%");
        assert_eq!(format_cache_hit_rate(Some(0.002)), "<1%");
        assert_eq!(format_cache_hit_rate(Some(0.842)), "84.2%");
    }

    #[test]
    fn formats_usd_none_as_dash() {
        assert_eq!(format_usd(None), "—");
        assert_eq!(format_usd(Some(0.0042)), "$0.0042");
        assert_eq!(format_usd(Some(12.345)), "$12.35");
    }
}
