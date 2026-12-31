# antigravity-provider Specification

## Purpose

Specifies zero-intrusion discovery, SQLite and Protobuf extraction, JSONL fallback rules, deduplication, subagent/compaction attribution, and model normalization for the Google Antigravity local AI Harness provider.

## Requirements

### Requirement: Multi-root Antigravity discovery and sub-source attribution
The provider SHALL auto-discover local Google Antigravity installations across `~/.gemini/antigravity` (`Desktop`), `~/.gemini/antigravity-cli` (`CLI`), `~/.gemini/antigravity-ide` and `insiders` (`IDE`), `ANTIGRAVITY_HOME` and `GEMINI_CLI_HOME` environment overrides, static `~/.t3` and `%APPDATA%\orca` ACP roots when present, and user-configured custom scan paths, tagging every extracted record with its originating sub-source.

#### Scenario: Desktop and CLI roots coexist on the same machine
- **WHEN** both `~/.gemini/antigravity` and `~/.gemini/antigravity-cli` exist with conversation databases
- **THEN** the provider indexes both roots and attributes each session and request to `Desktop` or `CLI` respectively

#### Scenario: Custom path configured when default roots are absent
- **WHEN** default Antigravity directories do not exist and the user adds a custom Antigravity root path
- **THEN** the provider discovers and indexes conversations from the custom root without requiring default directories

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

### Requirement: Request timestamp resolution and sentinel filtering
The provider SHALL resolve each request's timestamp from the earliest valid `steps.metadata.1` (`createdMs`) referenced by `stepIndices`, falling back in order to `gen_metadata.1.9.4`, `trajectory_metadata_blob.2`, and the file's modification timestamp, while rejecting any sentinel timestamp earlier than `2020-01-01T00:00:00Z` or later than `now + 24h`.

#### Scenario: Valid step timestamp takes precedence
- **WHEN** a request's referenced `steps` rows contain valid `createdMs` values after `2020-01-01`
- **THEN** the request timestamp is set to the minimum valid `createdMs` across those referenced steps

#### Scenario: Sentinel epoch or zero timestamp falls back cleanly
- **WHEN** `steps.metadata.1` contains `0` or a pre-2020 sentinel timestamp
- **THEN** the provider rejects the sentinel value and resolves the first valid timestamp from the fallback chain (`gen_metadata.1.9.4` -> `trajectory_metadata_blob.2` -> file `mtime`)

### Requirement: Context compaction and checkpoint step ingestion
The provider SHALL inspect `steps` rows with `step_type == 23` (`CHECKPOINT` / compaction calls), extracting token and timing usage from `steps.metadata.9` and `.28.2`, classifying compaction execution via `step_payload.30.5` or `status == 5`, and deduplicating against `gen_metadata` so compaction LLM calls are counted once.

#### Scenario: Standalone compaction step is captured without double-counting
- **WHEN** a conversation database records a `step_type == 23` compaction call in `steps` that is not already emitted as a duplicate `gen_metadata` request
- **THEN** the provider emits a request record tagged with the `Compaction` (`上下文压缩`) scope and its extracted token usage

### Requirement: Session title, `/btw` side-question, and workspace provenance enrichment
The provider SHALL enrich sessions with workspace folder URI, git root, repository name, and git branch from `trajectory_metadata_blob`, and resolve session titles from `agyhub_summaries_proto.pb`, `conversation_summaries.db`, and `annotations/*.pbtxt`, including `/btw` side-question titles linked via `conversation_parents` and parent `raw_summary.#15.#18`.

#### Scenario: `/btw` side-question conversation resolves its prompt title
- **WHEN** a child conversation is linked via `conversation_parents` to a parent whose `raw_summary.#15.#18` stores the `/btw` question text
- **THEN** the child session's resolved title displays the `/btw` side-question summary rather than an untitled UUID

#### Scenario: Workspace provenance extracts repository and git branch
- **WHEN** `trajectory_metadata_blob` contains a workspace URI, git root, and branch name
- **THEN** the session metadata exposes the normalized workspace path, disambiguated `parent/repo` project label, and git branch

### Requirement: Fallback-only `transcript.jsonl` parsing without double-counting
The provider SHALL parse `brain/<uuid>/.system_generated/logs/transcript.jsonl` for request telemetry ONLY when `conversations/<uuid>.db` is absent or unreadable (and as a title fallback from the first `USER_INPUT` entry when summary sources lack a title), and MUST NEVER aggregate `transcript_full.jsonl`.

#### Scenario: Conversation with readable `.db` and `transcript.jsonl` is counted once
- **WHEN** both `conversations/<uuid>.db` and `brain/<uuid>/.system_generated/logs/transcript.jsonl` exist for the same conversation UUID
- **THEN** request metrics are ingested exclusively from `conversations/<uuid>.db` and zero duplicate requests are added from `transcript.jsonl` or `transcript_full.jsonl`

#### Scenario: DB-less conversation falls back to `transcript.jsonl`
- **WHEN** `conversations/<uuid>.db` does not exist for a conversation that has `brain/<uuid>/.system_generated/logs/transcript.jsonl`
- **THEN** the provider ingests available records and the initial `USER_INPUT` title from `transcript.jsonl` while ignoring `transcript_full.jsonl`

### Requirement: Cross-copy and fork request deduplication
The provider SHALL deduplicate requests within a database and across copied roots using canonical `request_id` or provider `response_id` (falling back to `conv_id:exec_id:gen_idx`), and SHALL suppress archived parent conversation requests whose non-empty provider response IDs are a subset of a live forked conversation.

#### Scenario: Archived parent fork subset does not inflate totals
- **WHEN** a live forked conversation inherits historical requests whose non-empty response IDs match all non-empty response IDs of an archived parent snapshot
- **THEN** each shared historical request is counted once in aggregate analytics and trace listings

### Requirement: Subagent cascade attribution
The provider SHALL classify each request's execution scope (`Primary`, `Subagent`, or `Compaction`) using `gen_metadata` `.1.20[]` KV attributes (`subagent_type`, `cascade_id`, `parent_cascade_id`, `root_cascade_id`, `fork_source_cascade_id`), preserving parent linkage for drill-down filtering.

#### Scenario: Subagent invocation carries type and parent linkage
- **WHEN** a request's `.1.20[]` KV metadata includes `subagent_type` (e.g., `research` or `browser`) and `parent_cascade_id`
- **THEN** the normalized record is marked as a `Subagent` request with its `subagent_type` and linked parent conversation/cascade ID

### Requirement: Model codename and enum normalization
The provider SHALL normalize `"Gemini 4 <Codename> (<Effort>)"` and `"Gemini <Codename> (<Effort>)"` strings across `Neon`, `Carbon`, `Helium`, `Hydrogen`, and `Argon` (folding `(Extra High)` to `XHigh` and preserving `Orchestrator` codename variants) into a unified canonical display format, and SHALL resolve numeric `modelEnum` fallbacks via `KNOWN_MODEL_ENUMS` across verified Antigravity 2.31.0 descriptors while preserving `1427`, `1535`, `1556`, and `1559`/`1562`.

#### Scenario: Equivalent `"Gemini 4"` and `"Gemini"` codenames merge cleanly
- **WHEN** one request reports `"Gemini 4 Neon (XHigh)"` (or `modelEnum = 1535` with no string) and another reports `"Gemini Neon (XHigh)"`, or one request reports `"Gemini 4 Argon (Medium)"` and another reports `"Gemini Argon (Medium)"`
- **THEN** each pair normalizes to the same canonical model identity, family (`Gemini Neon` or `Gemini Argon`), and effort tier (`XHigh` or `Medium`)

#### Scenario: Verified Antigravity descriptor enums resolve Argon, Hydrogen, Flash 3.8, Claude 5.5, and Orchestrator fallbacks
- **WHEN** requests omit explicit model strings and report numeric `modelEnum` values `1417`, `1667`, `1668`, `1669`, `1537`, `1318`, `1402`, `1427`, `1535`, `1556`, or `1559`/`1562`
- **THEN** the provider resolves them to `Gemini Argon (High)`, `Orchestrator (Carbon)`, `Orchestrator (Argon)`, `Gemini Hydrogen (Orchestrator)`, `Orchestrator (Neon)`, `Gemini 3.8 Flash (High)`, `Claude Opus 5.5 (High)`, `Gemini Carbon (High)`, `Gemini Neon (XHigh)`, `Gemini Helium (High)`, and `Gemini Helium (XHigh)` respectively
