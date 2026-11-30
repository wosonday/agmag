# Phase 3 Task 9

Workflow spawns wait on blocked template providers before calling `hc.ls`. The engine stores the reason and logs one `workflow_wait` per distinct reason without opening an inbox item. Adoption clears the recorded provider wait. A typed refusal from the shared spawn precheck covers quota updates between checks. Agent spawns still enforce machine health.

Four tests failed before implementation and passed afterward. They cover worker wait deduplication, recovery with the health gate, reviewer waits, and a quota update during spawn.

`cargo fmt`, `cargo fmt --check`, and offline Clippy passed. All 71 workflow tests passed. The final isolated offline run passed 999 tests, with one ignored and eight filtered to avoid process termination. The first run inadvertently included three tests that terminate their own fixtures. The unfiltered suite was not run.
