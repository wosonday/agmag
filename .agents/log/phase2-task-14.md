# Phase 2 Task 14

Added `agm_workflow_submit` and `agm_workflow_status`, bringing the MCP tool list to ten. Submit queues a run through the workflow engine and refuses worker callers. The manager defaults to the calling terminal when available. Status lists active runs or fetches one run by task ID.

Added test-first coverage for queued submission, manager handling, worker refusal, absolute repo paths, and status lookups. Extended the tool-order, unknown-argument, and no-kill checks. All 34 MCP tests passed after implementation.

`cargo fmt`, `cargo fmt --check`, and strict offline Clippy passed. The sandboxed offline suite passed 873 tests, with five excluded under the no-process-kill constraint. The exclusions were four process-termination tests and the MCP stdio test's watchdog. The edited Rust files retain LF endings.
