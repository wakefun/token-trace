# analytics-engine Specification

## Purpose

Defines exact non-double-counted token accounting, local-timezone time bucketing, gated cache hit rate math, cache-drop anomaly detection, buffered-tail-guarded generation speed and TTFT statistics, model routing classification, and offline API-equivalent cost estimation.

## Requirements

### Requirement: Non-double-counted token accounting invariants
The analytics engine MUST compute `total_input = uncached_input + cache_read + cache_write` and `total_tokens = total_input + output_tokens`, treating `thinking_tokens` as a component already included inside `output_tokens` (`output_tokens >= thinking_tokens + visible_output_tokens`) and NEVER adding `thinking_tokens` a second time.

#### Scenario: Thinking tokens are not double-counted in request or aggregate totals
- **WHEN** a request reports `uncached_input = 1000`, `cache_read = 4000`, `cache_write = 0`, `output_tokens = 800`, `thinking_tokens = 500`, and `visible_output_tokens = 300`
- **THEN** `total_input` equals `5000`, `output_tokens` equals `800`, and `total_tokens` equals `5800`

### Requirement: Local wall-clock time-window filtering and bucketing
The analytics engine MUST evaluate calendar time ranges (`今日`, `昨日`, `7天`, `30天`), hourly/daily trend buckets, and 371-cell daily activity heatmap cells using the host system's local wall-clock timezone midnight boundaries rather than UTC midnight, alongside rolling `24小时` (`now - 24h`) and unbounded `全部` presets.

#### Scenario: Late-evening local request lands on the local calendar day
- **WHEN** the host timezone is `UTC+08:00` and a request occurs at `2026-05-10 01:30:00 +08:00` (`2026-05-09 17:30:00Z`)
- **THEN** `今日` on `2026-05-10` includes the request and `昨日` (`2026-05-09`) excludes it

### Requirement: Gated per-request and aggregate cache hit rate
The analytics engine SHALL compute cache hit rate as `cache_read / total_input` strictly for cache-eligible requests with `total_input > 0`, returning `None` (`—`) when cache metrics are unreported or `total_input == 0`, formatting `0.0%` when `cache_read == 0`, formatting `<1%` when `0% < rate < 1%`, and aggregating solely over cache-eligible requests.

#### Scenario: Zero-cache, sub-percent, and unreported requests format distinctly
- **WHEN** Request A has `cache_read = 0, total_input = 2000`, Request B has `cache_read = 10, total_input = 5000`, and Request C comes from a fallback record with unreported cache metrics
- **THEN** Request A formats as `0.0%`, Request B formats as `<1%`, Request C formats as `—`, and the aggregate hit rate sums only Requests A and B (`10 / 7000`)

### Requirement: Chronological cache-drop anomaly detection
Within each conversation ordered chronologically (resetting baseline state across context compactions and skipping checkpoint steps), the engine SHALL compare consecutive same-`(model_family, effort)` requests separated by `<= 180s` where `total_input >= 4000` and `>= 60%` of the previous request's input, flagging regressions as `Cleared`, `Dropped`, or `Missed`.

#### Scenario: Warm prompt cache suddenly drops to zero on immediate follow-up
- **WHEN** Turn 1 on `Gemini Neon (XHigh)` has `total_input = 20000, cache_read = 16000` and Turn 2 occurs `45s` later on `Gemini Neon (XHigh)` with `total_input = 21500, cache_read = 0` without an intervening compaction
- **THEN** Turn 2 is flagged with a `Cleared` (`缓存清空`) cache anomaly and diagnostic context

#### Scenario: Compaction resets cache baseline without false anomaly
- **WHEN** a `Compaction` event occurs between Turn 1 and Turn 2 in the same conversation
- **THEN** Turn 2 establishes a fresh post-compaction cache baseline and is not falsely flagged as an unexpected cache drop against Turn 1

### Requirement: Per-request `Tokens/s` and buffered-tail flush guard
The engine SHALL detect buffered-tail flushes when `duration_ms > 0 && streaming_ms < 1500 && (streaming_ms / duration_ms) < 0.06 && output_tokens >= 500`, computing per-request speed in `Stream` mode (`output_tokens * 1000 / streaming_ms`) when `streaming_ms >= 500 && output_tokens >= 20 && !buffered_tail`, and otherwise falling back to `Whole` mode (`output_tokens * 1000 / duration_ms`).

#### Scenario: Artificial buffered-tail spike falls back to whole-request duration
- **WHEN** a request generates `1200` output tokens with `duration_ms = 15000` (`ttft_ms = 14800`, `streaming_ms = 200`)
- **THEN** the engine flags `buffered_tail = true` and computes `Whole` speed (`80.0 tok/s`) instead of an inflated `6000.0 tok/s` stream spike

### Requirement: Duration-weighted aggregate throughput and Tukey IQR outlier fencing
Aggregate throughput (`Avg TPS`, `P50 TPS`, `Peak TPS`) MUST exclude compaction/checkpoint and untimed rows, prefer sustained streamed samples (`streaming_ms >= 3000 && output_tokens >= 100`) when present, apply a Tukey IQR upper fence (`max(Q3 + 1.5 * (Q3 - Q1), Q3 * 1.25)`) when `n >= 5` unless `whole_tps >= tps * 0.5`, and compute `Avg TPS = sum(output_tokens) * 1000 / sum(duration_ms)`.

#### Scenario: Aggregate average speed uses duration-weighted sum rather than ratio mean
- **WHEN** two valid streamed requests produce `(100 tokens in 1000ms = 100 tok/s)` and `(900 tokens in 3000ms = 300 tok/s)`
- **THEN** `Avg TPS` equals `(100 + 900) * 1000 / (1000 + 3000) = 250.0 tok/s` rather than the unweighted arithmetic mean `200.0 tok/s`

#### Scenario: Extreme streaming outlier is fenced out of Peak TPS
- **WHEN** `6` timed requests include five normal runs around `90–110 tok/s` and one anomalous burst at `950 tok/s` whose `whole_tps` is `70 tok/s` (`< 475 tok/s`)
- **THEN** the Tukey IQR upper fence excludes the `950 tok/s` outlier from `Peak TPS` and `Avg TPS`

### Requirement: TTFT latency mean and percentile aggregation
The engine SHALL compute `Avg TTFT`, `P50 TTFT`, and `P90 TTFT` in milliseconds across non-compaction requests with positive `ttft_ms` within the active filter scope, returning `None` (`—`) when no valid TTFT measurements exist.

#### Scenario: Valid TTFT samples produce mean, P50, and P90 metrics
- **WHEN** the filtered request set contains timed requests with positive `ttft_ms` values
- **THEN** the engine outputs deterministic `Avg`, `P50`, and `P90` TTFT values in milliseconds and excludes zero/missing TTFT rows

### Requirement: Model routing variant and consecutive switch classification
The engine SHALL compare each request's normalized requested model (and optional `modelEnum`) against canonicalized `responseModel` (stripping `models/` and normalizing `d.d` to `d-d`) to classify routing as `Matched` (empty `responseModel`, or official alias base with or without `-<effort>`), `Variant` (longest-first `{base}-*` suffix or placeholder fallback), or `Mismatch` (`异族返回`, cross-family substitution), and flag `Switched` (`⇄`) on consecutive model changes.

#### Scenario: Official backend alias or omitted effort suffix classifies as Matched
- **WHEN** a request specifies `Gemini Helium (XHigh)` with `responseModel = "gemini-4-helium"`, `Orchestrator (Argon)` with `responseModel = "gemini-pro-orchestrator-g1-pro"`, `Gemini Hydrogen (Orchestrator)` (or `modelEnum = 1669`) with `responseModel = "gemini-flash-worker-agy"`, `Gemini 3.8 Flash (High)` with `responseModel = "models/gemini-3-8-flash"`, or has an empty `responseModel`
- **THEN** the engine classifies routing as `Matched` without raising a routing anomaly

#### Scenario: Same-family backend variant or effort-differing suffix classifies as Variant
- **WHEN** a request specifies `Gemini Neon (XHigh)` with `responseModel = "gemini-4-neon-control"`, `Gemini Helium (XHigh)` with `responseModel = "gemini-helium-tiered-xhigh"`, `Claude Opus 5.5 (Medium)` with `responseModel = "claude-opus-5-5-low"`, or an unresolved `Model #9999` placeholder with a recorded `responseModel`
- **THEN** the engine classifies routing as `Variant` and exposes `↳ <responseModel>` for trace and breakdown inspection

#### Scenario: Cross-family response model flags routing mismatch
- **WHEN** a request specifies `Gemini Neon (XHigh)` but `responseModel` resolves to a different model family (e.g., `gemini-helium`, `Gemini Helium (High)`, or `gemini-hydrogen`)
- **THEN** the request is classified as `Mismatch` (`异族返回`) and preserves both requested and response model labels for grouping and filtering

### Requirement: Offline API-equivalent USD cost and cache savings estimation
The engine SHALL estimate API-equivalent USD cost and prompt-cache savings (`cache_read * max(0, input_rate - cache_read_rate) / 1_000_000`) from a bundled static pricing table keyed by normalized model family/tier, returning `None` (`—`) for unmapped models and summing known-model estimates separately from unknown-model counts.

#### Scenario: Known model computes equivalent cost and cache savings while unknown model yields None
- **WHEN** a mapped model request consumes `100,000` `cache_read` tokens and `10,000` `uncached_input` tokens alongside a second request from an unpriced custom model
- **THEN** the mapped request reports positive estimated USD cost and positive USD cache savings while the unpriced request reports `None` (`—`) instead of `$0.00`
