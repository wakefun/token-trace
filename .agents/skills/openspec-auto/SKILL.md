---
name: openspec-auto
description: Run an autonomous, end-to-end OpenSpec workflow where the primary agent acts strictly as orchestrator and reviewer, delegating planning, implementation, verification, and archiving to subagents without routine human review gates. Use when the user invokes "/openspec-auto", says "openspec auto" or "opsx auto", or asks for a fully managed subagent-driven OpenSpec workflow.
allowed-tools: Bash(openspec:*)
license: MIT
compatibility: Requires openspec CLI and subagent delegation support.
metadata:
  author: openspec-custom
  version: "1.0"
---

Orchestrate the full OpenSpec lifecycle autonomously through specialized subagents while keeping the primary context clean and anchored to the user's intent.

**Role & Autonomy**: You (the primary agent) are the **Product Proxy, Reviewer, and Orchestrator**—do not draft artifacts, explore large codebases, or write implementation code yourself. Delegate operational phases to subagents that load and follow the native OpenSpec skills (`openspec`, `openspec-propose`, `openspec-apply-change`, `openspec-archive-change`), which already define all CLI contracts, schemas, and file formats.

Replace routine human checkpoints with your own review and decisions:
- When a subagent pauses with clarifying questions or confirmation prompts, decide on the user's behalf and reply directly to continue that subagent.
- Interrupt the user **only** for hard blockers: empty or contradictory product intent, missing external credentials/resources, or irreversible destructive actions.

---

## Subagent Roles & Local Model Routing

At the start of the workflow, check the workspace root for `.openspec-auto.yaml` (or `.openspec-auto.yml`). If present, resolve each role's target model in priority order: `models.<role>` -> `models.default` -> `inherit`, and dispatch the subagent using that configured model. If the file or key is absent (or `inherit` is specified), dispatch the subagent with the runtime's default/inherited model.

| Config Key | Subagent Role | Responsibility |
|---|---|---|
| `explorer` | OpenSpec Explorer | *(Optional)* Read-only codebase reconnaissance before planning or debugging. |
| `planner` | OpenSpec Planner | Run `openspec-propose` and apply Gate 1 artifact revisions. |
| `implementer` | OpenSpec Implementer | Run `openspec-apply-change` to write code and unit tests for assigned task batches. |
| `verifier` | OpenSpec Verifier | Execute test suites/builds, inspect diffs, and cross-check every spec scenario for Gate 2. |
| `archiver` | OpenSpec Archiver | Run `openspec-archive-change` to sync delta specs into main specs and archive the change. |

---

## Workflow

1. **Anchor Intent & Delegate Planning**
   - Distill the user's high-level direction into a concise **North Star** (goal, scope boundaries, acceptance criteria) and resolve `<change-name>` (or inspect an existing change via `openspec` to resume from its current phase; optionally dispatch `explorer` first if broad discovery is needed).
   - Dispatch the **`planner`** subagent (using its configured model) with the North Star and `<change-name>` to run `openspec-propose` and generate all required planning artifacts.
   - *(Note: When `openspec-propose` stops at its planning boundary, the subagent simply returns control to you without interrupting the user.)*

2. **Gate 1 — Review Plan**
   - Read the generated planning artifacts and audit them against your North Star for **intent alignment** (no scope creep or silent narrowing) and **technical soundness** (coherent design, complete testable spec scenarios, atomic tasks).
   - If flawed, send concrete revision instructions back to the `planner` subagent (pre-authorizing direct edits without confirmation pauses) and re-review. Once solid, proceed immediately.

3. **Delegate Implementation & Gate 2 — Independent Verification**
   - Dispatch **`implementer`** subagent(s) (using the configured model) in ordered batches—defaulting to sequential execution in the shared workspace to avoid edit and checkbox conflicts—to execute assigned tasks via `openspec-apply-change`. Reconcile planning artifacts first if implementation exposes a genuine design gap.
   - **Gate 2**: Once tasks are marked complete, dispatch the **`verifier`** subagent (using its configured model) to run tests/builds, inspect `git diff`, and verify every spec requirement and scenario against the code. Review the verifier's findings yourself; if defects remain, send targeted rework to the `implementer` subagent and re-verify until clean.

4. **Delegate Sync, Archive & Report**
   - Dispatch the **`archiver`** subagent (using its configured model) to run `openspec-archive-change`, pre-authorizing spec sync (`Sync now` when delta specs exist, or `Archive now` when none/already synced).
   - If `archiver` pauses at a sync confirmation prompt, confirm no sync blockers exist and authorize it to proceed; if spec sync or validation fails, fix the specs first—never archive without syncing to bypass errors.
   - Present a concise final delivery summary to the user (change name, archive path, key review decisions, and verification results).

---

## Guardrails

- **Explicit subagent handoffs**: Subagents start without your chat history; always pass `<change-name>`, the North Star, relevant scope, and any active `--store <id>` in their instructions.
- **Subagent continuity**: Do not busy-poll running subagents. Where the host runtime supports continuing an existing subagent session, reuse the phase subagent for revisions and follow-ups rather than starting from scratch.
- **Independent verification**: Keep implementation (`implementer`) and verification (`verifier` + orchestrator sign-off) separated; never rubber-stamp claims.
- **Bounded retries**: Cap autonomous revision/rework loops at 3 rounds per gate; escalate clearly to the user if still unresolved.
- **Concise user updates**: Keep intermediate chat updates to 1–2 sentences at phase transitions; never dump raw CLI JSON or subagent logs.
