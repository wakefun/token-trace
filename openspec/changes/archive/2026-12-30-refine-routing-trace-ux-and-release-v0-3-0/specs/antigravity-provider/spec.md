# antigravity-provider Spec Delta

## MODIFIED Requirements

### Requirement: Model codename and enum normalization
The provider SHALL normalize `"Gemini 4 <Codename> (<Effort>)"` and `"Gemini <Codename> (<Effort>)"` strings across `Neon`, `Carbon`, `Helium`, `Hydrogen`, and `Argon` (folding `(Extra High)` to `XHigh` and preserving `Orchestrator` codename variants) into a unified canonical display format, and SHALL resolve numeric `modelEnum` fallbacks via `KNOWN_MODEL_ENUMS` across verified Antigravity 2.31.0 descriptors while preserving `1427`, `1535`, `1556`, and `1559`/`1562`.

#### Scenario: Equivalent `"Gemini 4"` and `"Gemini"` codenames merge cleanly
- **WHEN** one request reports `"Gemini 4 Neon (XHigh)"` (or `modelEnum = 1535` with no string) and another reports `"Gemini Neon (XHigh)"`, or one request reports `"Gemini 4 Argon (Medium)"` and another reports `"Gemini Argon (Medium)"`
- **THEN** each pair normalizes to the same canonical model identity, family (`Gemini Neon` or `Gemini Argon`), and effort tier (`XHigh` or `Medium`)

#### Scenario: Verified Antigravity descriptor enums resolve Argon, Hydrogen, Flash 3.8, Claude 5.5, and Orchestrator fallbacks
- **WHEN** requests omit explicit model strings and report numeric `modelEnum` values `1417`, `1667`, `1668`, `1669`, `1537`, `1318`, `1402`, `1427`, `1535`, `1556`, or `1559`/`1562`
- **THEN** the provider resolves them to `Gemini Argon (High)`, `Orchestrator (Carbon)`, `Orchestrator (Argon)`, `Gemini Hydrogen (Orchestrator)`, `Orchestrator (Neon)`, `Gemini 3.8 Flash (High)`, `Claude Opus 5.5 (High)`, `Gemini Carbon (High)`, `Gemini Neon (XHigh)`, `Gemini Helium (High)`, and `Gemini Helium (XHigh)` respectively
