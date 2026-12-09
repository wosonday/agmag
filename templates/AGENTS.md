# Project Agent Instructions (Starter Template)

Copy to a target repository root as `AGENTS.md` (keep strictly `<= 80` lines).

## Runtime Context (Preload) vs Reference Manuals (On-Demand)

- **Worker / Reviewer runtime budget (`< 3k` tok overhead):** Preload **only** this `AGENTS.md`, `.agents/tasks/<ID>.md`, `1–2` `SKILL.md` files listed in `skill_refs:`, target `files_allowed`, and exact items cited in `refs:`.
- **On-demand reference manuals (DO NOT preload in worker/reviewer turns):** `AGENTS-TUTORIAL.md` (global rules), `docs/VERIFICATION-LAYERS.md` (7 layers, ratchet, TLA+ playbook), `docs/ESLINT-CI-GUARDRAILS.md` (lint specs), and `docs/SKILL-ROUTING.md` (skill matrix). Consult only when authoring briefs, configs, or resolving a specific rule.
- **Project memory (CEO-published only):** `.agents/memory/published/decisions.md`, `.agents/memory/published/invariants.md`, `.agents/memory/published/gotchas.md`; session handoff (`<= 30` lines): `.agents/memory/HANDOFF.md`.

## Coordination (`agm` + `hc`) & Permissions

- Send short signals only (`1-3` lines, no chat history): `agm send <target> --type <KIND> --task <ID> "<summary; see file>"`.
- Escalate user decisions via `agm send user --type QUESTION --task <ID> "<question>"`.
- Update `BRANCHES.md` **only** via `agm branch set` / `agm_branch_update` (never manual lock `mkdir`).
- **Write boundaries:** workers edit only `files_allowed` + `.agents/log/<ID>.md`. Only Claude CEO may edit `.agents/memory/published/` or `.ua/`.
- **Never** run `agm kill` on Claude Code or Codex sessions (user-only TTY confirmation).
- **Ponytail:** CEO `off`/`lite`; Codex & `agy` implementation/review `full`; workers compact inline rules; **never `ultra` by default**.

## Deterministic Gates & Residual Judgment

- **Run before reporting done:** `<PROJECT_LINT_CMD>`, `<PROJECT_TYPECHECK_CMD>`, `<PROJECT_TEST_CMD>`, and `scripts/check_guardrails.py`. Treat gate failures (`file:line` diagnostics) as authoritative; **never** suppress lint/type/test checks or edit lint/CI configs on feature branches (enforced deterministically by the gate).
- **Boundary `try/except` (`try/catch`) & naming (Layer 7):** Limit `try/except` to I/O, external parsing, orchestrator isolation, OS cleanup, and UI edges (forbidden in pure domain logic and tests); use English verb-first semantic names (`get`, `create`, `calculate`, `validate`, `is`/`has`/`can`/`should`) and reuse existing helpers over speculative wrappers.
- **Layer 4 (TLA+ / TLC):** opt-in ONLY for event-ordering, retry, payment, queue, workflow, or lock risks (skip for CRUD/UI); reproduce every counterexample as a failing test before fixing.
