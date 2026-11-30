# Phase 2 fixes review (Copilot)

**Major** — `src/workflow/engine.rs:1090`\
Cancel retires reviewer stage terminals but explicitly skips `docs` terminals. Cancelling a `docs_updating` run leaves the OpenCode docs terminal live, allowing it to continue modifying the worktree after cancellation. Fix: retire every live stage terminal, with `retire` providing the OpenCode/fresh-status guard.
**Major** — `src/workflow/engine.rs:571`\
Worker feedback is sent before confirming the run still belongs to the CAS winner. A cancel can win between the gate CAS commit and `deliver_worker_feedback`, yet `actions::send` and `hc.send` still run before the queued-state transaction detects the mismatch. Fix: perform a fresh CAS/re-read immediately before sending and send only if the run remains in the expected state.
VERDICT: FAIL
