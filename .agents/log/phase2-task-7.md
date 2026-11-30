# Phase 2 — Task 7

Implemented only `SubmitReq`, `submit`, `list`, `resume`, and `cancel` in
`src/workflow/engine.rs`, exported through `src/workflow/mod.rs`.
Submission validates inputs before writes, resolves metadata/defaults, and
atomically replaces final runs with audit records. Resume/cancel use CAS,
silently return the winning row on contention, and never contact terminals.

Added `tests/workflow_test.rs` with local `WfHc`, `WfGit`, and `FakeGate`.
Six tests cover the five planned scenarios plus deterministic CAS losers:
metadata/defaults, gate precedence, invalid inputs without writes, active
duplicates/final resubmission, resume/cancel rules, listing, and audit records.
Observed the initial test failure from the missing public API before implementation.

Gates passed: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`,
and `cargo test --offline` (including all six new tests).
Existing line endings preserved; new files use LF.
No docs/superpowers edits, commits, branches, or real hc/agm invocations.
