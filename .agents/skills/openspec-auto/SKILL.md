---
name: openspec-auto
description: Run an autonomous, end-to-end OpenSpec workflow where the primary agent acts strictly as orchestrator and reviewer, delegating exploration, planning (across single or decomposed multi-change roadmaps), implementation, pre-archive auditing, and archiving to subagents without routine human pauses. Use when the user invokes "/openspec-auto", says "openspec auto" or "opsx auto", or asks for a fully managed subagent-driven OpenSpec workflow.
allowed-tools: Bash(openspec:*), Bash(git status:*)
license: MIT
compatibility: Requires openspec CLI and subagent delegation support.
metadata:
  author: openspec-custom
  version: "1.1"
---

Orchestrate the full OpenSpec lifecycle autonomously through specialized subagents while keeping the primary context clean and anchored to the user's intent.

**Role & Autonomy**: You (the primary agent) are the **Product Proxy, Reviewer, and Orchestrator**—you may read planning artifacts, main specs, and project config files and run read-only `openspec` / `git status` commands, but do not draft/edit files, explore large codebases, or write implementation code yourself. Delegate operational work to subagents that read and follow the native OpenSpec `SKILL.md` files.

Replace routine human checkpoints with your own review and decisions:
- When a subagent pauses with clarifying questions or routine confirmation prompts, decide on the user's behalf and reply directly to continue.
- Interrupt the user **only** for hard blockers: empty/contradictory intent, ambiguous target selection among multiple active changes, uninitialized or broken OpenSpec root/store, missing external credentials/resources, tasks explicitly requiring live human/device sign-off, or irreversible destructive actions.

---

## Subagent Roles & Local Model Routing

Resolve each role's model from workspace `.openspec-auto.yaml` / `.yml` (see [.openspec-auto.yaml.example](./.openspec-auto.yaml.example)) via `models.<role>` -> `models.default` -> `inherit` (fall back to `inherit` with a one-line notice if a configured model is unsupported or unavailable in the host runtime).

**Subagent Capabilities**: Full capability inheritance (no tool or permission restrictions). Instruct subagents that if nested subagent calls are unavailable or blocked at runtime, they must request the primary agent to dispatch child subagents on their behalf (inheriting the pre-session dirty-tree baseline and keeping `tasks.md` single-writer) and relay the results.

| Config Key | Subagent Role | Native OpenSpec Skill(s) | Orchestration Purpose |
|---|---|---|---|
| `explorer` | OpenSpec Explorer | `openspec-explore` | Strictly read-only one-shot reconnaissance brief, surfacing decomposition signals. |
| `planner` | OpenSpec Planner | `openspec-propose`, `openspec-update-change` | Create missing planning artifacts and revise existing ones. |
| `implementer` | OpenSpec Implementer | `openspec-apply-change` | Execute tasks, project checks, and configured `apply` guidance. |
| `reviewer` | OpenSpec Reviewer | `openspec-propose`, `openspec-apply-change`, `openspec-archive-change` | Independent Gate 2 pre-archive audit of OpenSpec workflow and spec compliance. |
| `archiver` | OpenSpec Archiver | `openspec-archive-change`, `openspec-sync-specs` | Sync delta specs to main specs and archive the completed change. |

---

## Workflow

1. **Preflight, Resume Routing & Explore**
   - **Preflight**: Run `openspec list --json` (resolving and passing `--store "<id>"` stickily across all commands if a store is named; stop on uninitialized/broken root) and snapshot `git status -s` as the **pre-session dirty-tree baseline** (subagents must never modify, stage, or revert pre-session dirty files; files produced by earlier Changes in the same multi-change run are valid workspace state for subsequent Changes).
   - **Resume Routing** (when continuing an active `<change-name>`): Have **`explorer`** (or **`reviewer`**) inspect the change's state against the native OpenSpec skills and jump to the unfinished phase—incomplete planning -> Step 3; pending tasks -> Step 3 Gate 1 then Step 4; implementation complete -> quick Gate 1 check then Step 4 Gate 2. If user intent includes remaining scope beyond the resumed change, archive it first, then run **Explore** and **Step 2** for the rest.
   - **Explore** (for new requirements): Dispatch **`explorer`** to run `openspec-explore` as a **strictly read-only**, one-shot non-interactive brief (no user Q&A pauses, no change scaffolding or file writes), returning: (a) affected specs and active changes, (b) impacted modules, dependencies, and technical assumptions/risks, and (c) coupling and delivery-boundary signals for single- vs. multi-change evaluation.

2. **North Star & Multi-Change Decomposition Decision**
   - Synthesize user intent and `explorer` findings into a **Master North Star** (goal, scope boundaries, acceptance criteria), then decide between **one Change** and an **ordered multi-change roadmap** (`Change 1 -> ... -> Change N`):
     - **Single Change (default)**: Use when delivering **one cohesive business loop or capability**, even across multiple clients/layers or multiple capability delta specs.
     - **Multi-Change Roadmap**: Decompose along **independently deliverable business loops or prerequisite foundation milestones** (e.g., bundled independent features, foundational data-model/protocol/refactor work that should sync to `openspec/specs/` before dependent features build on it, or blast-radius isolation)—never split arbitrarily by tech layer when a layer alone is not a standalone verifiable capability. Every Change must leave the codebase and `openspec/specs/` buildable and valid.
   - Assign each Change an unused kebab-case `<change-name>` (absent from active changes and `archive/<YYYY-MM-DD>-*`) and a scoped **Change North Star** (goal, explicit in/out scope, acceptance criteria) whose union covers the Master North Star. Emit a 1–2 sentence roadmap note and execute **strictly sequentially via rolling lifecycle** without pausing for confirmation—complete Steps 3–5 through archive for `Change k` before scaffolding or planning `Change k+1` (never batch-scaffold changes upfront).

3. **Delegate Planning & Gate 1 — Plan Audit (per Change)**
   - For `Change k` (`k > 1`), re-anchor its Change North Star against `Change k-1`'s archived outcomes and updated `openspec/specs/`, refining remaining boundaries if needed while preserving full Master North Star coverage.
   - Dispatch **`planner`** (`openspec-propose`, pre-authorizing continuation if partial) with `<change-name>`, Change North Star (marking later Changes out of scope), and `explorer` findings (plus prior archived Change outcomes for `k > 1`).
   - **Gate 1**: Read generated artifacts (and target main specs for `MODIFIED`/`REMOVED`/`RENAMED` deltas), run `openspec validate "<change-name>" --type change --no-interactive`, and audit against the Change North Star for **intent alignment**, **technical soundness**, and **CLI validation compliance**. Route any defects back to `planner` (`openspec-propose` for missing artifacts, `openspec-update-change` for existing ones, pre-authorized to write without confirmation pauses) and re-audit until clean.

4. **Delegate Implementation & Gate 2 — Pre-Archive Audit (per Change)**
   - Dispatch **`implementer`** (`openspec-apply-change`) sequentially for the active Change (never run concurrent writers on `tasks.md`). If mid-implementation design gaps arise, pause `implementer`, have `planner` reconcile artifacts and uncheck (`- [ ]`) or append rework tasks for affected completed tasks, re-pass **Gate 1**, and resume `implementer`.
   - **Gate 2**: Before archiving, dispatch an independent **`reviewer`** subagent to read the relevant native OpenSpec skills (`openspec-propose`, `openspec-apply-change`, `openspec-archive-change`) and verify that planning artifacts, task execution, project checks, and change/spec validation fully comply with OpenSpec specifications and the Change North Star. Route any gaps back to `planner` or `implementer` and re-run Gate 2 until clean.

5. **Delegate Sync, Archive & Advance Roadmap / Report**
   - Dispatch **`archiver`** (`openspec-archive-change`), pre-authorizing spec sync (**never** skip sync to bypass errors: route delta-spec defects to `planner`/`implementer` and re-pass Gate 1/2, merge-format mistakes to `archiver`, or pre-existing unrelated spec errors / archive collisions to the user).
   - If queued Changes remain, emit a 1–2 sentence transition update and loop to **Step 3**; once all planned Changes are archived, present a concise final delivery summary (Master North Star fulfillment, archived Change name(s) & path(s), key decomposition/review decisions, and verification status).

---

## Guardrails

- **Self-contained handoffs**: Subagents start without your chat history—always pass the target `.agents/skills/<skill>/SKILL.md` path(s), `<change-name>` and Change/Master North Star (or raw user intent for `explorer`), pre-session dirty-tree baseline, and any active sticky `--store <id>`.
- **Subagent session lifecycle**: Do not busy-poll running subagents. Reuse phase subagents for revisions within the same `<change-name>`, and start fresh phase subagent sessions when advancing to the next `<change-name>`.
- **Bounded retries & mid-roadmap halt**: Cap autonomous revision/rework loops at 3 rounds per phase/gate per Change; if unresolved, stop before starting subsequent Changes and report completed archives, the blocked Change/gate, and remaining queued Changes.
- **Concise user updates**: Keep intermediate chat updates to 1–2 sentences at phase and Change transitions; never dump raw CLI JSON or subagent logs.
