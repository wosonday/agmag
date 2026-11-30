# Phase 2 review fixes · Task 5

Workflow resubmission checks the previous worker and stage terminal before replacing a final run. CLI and MCP use fresh `hc get` when the store has not confirmed that a terminal is gone. Live or inconclusive results leave the run, terminal records, and action log unchanged. Successful replacement carries forward `spawn_seq`.

Six tests cover live workers, live reviewer and docs stages, disabled retirement, a finished worker, and fresh status or lookup failures. The refusal regressions failed before the fix.

`cargo fmt`, `cargo fmt --check`, strict offline Clippy, and `git diff --check` passed. Offline tests passed 907 cases with five exclusions under the no-kill instruction. The exclusions cover four subprocess-termination tests and the MCP stdio watchdog test.
