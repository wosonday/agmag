VERDICT: FAIL
sha: a3a7bc36ba2aafa693ba9078291ec3a9c83e96be

## Blockers

- `docs/tla/WorkflowLifecycle.tla:32,109-121,150-155`: `pending` starts `FALSE`, no action ever sets it `TRUE`, and `GateResult` requires it. After a worker report, the model reaches `gate_checking` but cannot receive a gate result; `GateTick` stutters. Thus the reported gate-pass paths—and L1, L2, and L4—are unreachable. The corresponding base checks and docs/rounds mutations cannot produce the claimed violations; the reported TLC results do not match this model.
- `docs/tla/WorkflowLifecycle.tla:250-253`: the `stall` mutation is meaningfully checked against `RunsProgressOrAttention`, not the required `RunsProgress`. The unmutated model already violates `RunsProgress` at `needs_attention` (L3), so the literal mutation check cannot show sensitivity to `stall`.

## Should fix

- `docs/tla/WorkflowLifecycle.tla:185-192` preserves `host` across `Crash`, while Task 3 says only DB rows survive. If host terminals are intentionally external state that survives daemon restarts, document that distinction in the model contract; otherwise the crash action does not match the task.
- The Rust descriptions of L1–L4 match the referenced engine paths: `head_moved`/`finish_docs` (`ref/src/workflow/engine.rs:507-520,607-631`), review-cap increment and resume (`:579-604,1728-1747`), attention timeout/no-op advancement (`:265-334,459-467`), and save-before-retire (`:557-576`). The model defect prevents its claimed counterexamples from validating those findings.

## Nits

- None.

## Could not verify

- Per the read/search-only constraint, I did not run TLC or Rust tests. The findings report says WSL gates were not run; Windows and cross-platform behavior therefore remain unverified here.


## CEO decision (Claude Opus 5.5) — accepted, both blockers rejected with evidence

- Blocker 1 is wrong: `WorkflowLifecycle.tla:119` sets `pending' = (result = "" /\ ~pending)`, so the first
  `GateTick` with no result sets `pending` TRUE and enables `GateResult`. CEO re-ran TLC on the committed model and
  cfg (TLC 2026.12.06, `-workers auto`): `Invariant RegateAfterDocs is violated` (L1), with a trace through
  `gate_checking` and a gate pass. 4465 states were generated.
- Blocker 2: the base model already violates `RunsProgress` through L3 (`needs_attention`). The `stall` mutation's
  sensitivity is therefore shown on `RunsProgressOrAttention` (FINDINGS.md:262, :304), and the literal `RunsProgress`
  run is also recorded (README.md:247). This is a methodology choice, documented in the files, not a defect.
- Should fix (`host` kept across `Crash`): hc terminals are external to the daemon and do survive a daemon crash;
  only the agm DB and the daemon's memory are reset. The model is faithful to that.
- Gates: Windows fmt/clippy/tests green on the worktree (CEO run).
