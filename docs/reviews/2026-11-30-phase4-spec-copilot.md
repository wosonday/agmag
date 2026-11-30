# Phase 4 spec review — Copilot (2026-11-30)

## Round 1 (a7ca96a, branch behind main)

- Major on `terminal_is_gone`: false positive — the branch predated the fix merged from `chore/ci-techdebt` (1d147fa); main was merged into the branch.

## Round 2 (d4c1abf)

- Blocker: Task 13 lets agm kill a `codex app-server` process. **Rejected — explicit user decision (2026-11-30).** The user was asked whether agm may stop the `codex app-server --stdio` child that `codex_quota::fetch_usage` spawned itself, with exact identity only, and answered yes. The invariant now names this as its sole exception in both the design and the plan. Scope stays narrow: own `Child` handle, exact cmd, parent = agm, matching start time; any descendant that is a Claude/Codex agent refuses the whole plan; general `plan_kill` keeps refusing the same process. Do not re-report.
