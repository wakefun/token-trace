# analytics-engine Spec Delta

## MODIFIED Requirements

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
