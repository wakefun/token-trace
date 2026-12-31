# antigravity-provider Spec Delta

## MODIFIED Requirements

### Requirement: Authoritative `gen_metadata` request extraction
The provider SHALL parse `conversations/<uuid>.db` as the authoritative request source, decoding `gen_metadata.data` models (`.1.3`, `.1.19`, `.1.21`, `.1.22`), `ModelUsage` (`.1.4`), context usage (`.1.9.10`, pruning zero-token empty leaves), durations (`.1.11`, `.1.12`), retries (`.1.14`, `.1.17[].3`), cascade KV (`.1.20[]`), `stepIndices` (`.2`), `executionId` (`.4`), and errors (`.5`), projecting `steps.step_payload` only for `step_type == 23` or missing `metadata`.

#### Scenario: Packed and unpacked `stepIndices` both decode accurately
- **WHEN** `gen_metadata.data` encodes `.2` (`stepIndices`) either as repeated individual varints or as a length-delimited packed varint buffer
- **THEN** the decoder extracts the complete list of step indices without dropping steps or failing wire validation

#### Scenario: Effective output tokens reconcile total and split fields
- **WHEN** `ModelUsage` (`.1.4`) reports `.3` (`outputTokens`), `.9` (`thinkingTokens`), and `.10` (`responseTokens`)
- **THEN** the provider computes `effective_output = max(outputTokens, thinkingTokens + responseTokens)` and preserves uncached input (`.2`), optional cache write (`.4`), and cache read (`.5`) separately

#### Scenario: Conditional step payload projection skips ordinary non-compaction payloads while preserving fallbacks
- **WHEN** a conversation database contains ordinary non-compaction `steps` rows with populated `metadata` alongside large `step_payload` blobs, rows with missing or empty `metadata` whose timestamps live in `step_payload`, and `step_type == 23` compaction rows
- **THEN** the provider skips reading `step_payload` blobs for ordinary rows with populated `metadata` while still extracting fallback step timestamps from `step_payload` when `metadata` is missing or empty and still inspecting `step_payload` for `step_type == 23` compaction markers

#### Scenario: Zero-token empty context window leaf categories are pruned during decoding
- **WHEN** `gen_metadata` `.1.9.10` encodes context window categories containing both positive-token categories (or parent categories with positive-token children) and zero-token leaf categories (`tokens == 0` with no positive children)
- **THEN** the decoded context window breakdown retains `used_tokens`, `max_tokens`, and all positive-token category branches in order while omitting zero-token empty leaf nodes
