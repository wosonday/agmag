VERDICT: FAIL
sha: 337195aab087b884018d7ac0bdd19f36c1bf9496

### Blockers
- `src/workflow/engine.rs:1318, 1392, 707-710`: If a pending OpenCode reviewer is live and `hc.get` or `hc.kill` fails, `retire_for_replacement` returns `Ok(Some(reason))`; `retire` discards that reason. `drain_retire` then clears `retire_pending`, so the next tick cannot retry and the reviewer remains live. Propagate the unsuccessful retirement or retain the intent. There is no failure-path test.

### Should fix
- `src/workflow/engine.rs:703`: A live non-OpenCode reviewer creates a `retire_manual` inbox item even when `retire_workers = false`. This follows Task 1’s literal algorithm, but the config behavior is ambiguous; add a boundary test or clarify that the flag disables automatic retirement only.
- `src/workflow/engine.rs:620-667`, `ref/src/config.rs:369`, `ref/docs/tla/FINDINGS.md:433`: The new gate-coverage rule correctly regates non-`.agents/` changes even when `regate_after_docs = false`, as Task 2 requires. But the setting remains in config, and the reference findings still describe `false` as making the check vacuous. Remove/deprecate the knob or update the documentation. A root README was not supplied.
- `src/workflow/engine.rs:1798`: No in-tree caller invokes `resume` inside a transaction, but it is public and `Store::conn()` is public (`src/store/mod.rs:469`). A caller with an open transaction will fail on the nested `BEGIN IMMEDIATE`; document that restriction or support nesting.
- `tests/workflow_test.rs:2593`: The legacy `gate_sha = NULL` regression test covers `docs_updating`, not `reviewing`. The code appears to regate both states, but the reviewing path lacks a regression test.

### Nits
- `task_runs_for_tick` includes terminal runs with pending retirement; after draining, `advance` safely no-ops for `ready`/`cancelled`. No issue found there.

### Could not verify
- Windows/Linux test runs were not performed; the source changes appear platform-neutral, but cross-platform behavior remains unverified.
- The supplied files omit the root README, so its description of `regate_after_docs` could not be checked.


## CEO decision
- Blocker accepted, fixed in acf4a80: `retire()` returns the failure reason and `drain_retire` opens a
  `retire_manual` item before clearing the intent (`failed_retirement_opens_inbox_then_clears_intent`).
- `retire_workers = false`: fixed in acf4a80, no manual-retire item (`retire_workers_off_claude_reviewer_opens_no_inbox`).
- `regate_after_docs` now a no-op: matches Task 2; documenting it is added to Tasks 7 and 8 (plan d72b1b4).
- `resume` nested transaction: documented on the function; no caller is inside a transaction.
- Legacy `gate_sha = NULL` in `reviewing`: same `finalize_ready` path as `docs_updating`; not blocking.
