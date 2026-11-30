# Phase 3 Task 8

Added the provider hard block to the shared spawn precheck for templates with an explicit provider mapping. The check uses fresh quota data and the configured hard threshold. OpenCode rotation checks the provider before stopping the current worker. Existing machine-health and task-budget checks still apply. Hard provider block alerts now explain which spawns are blocked.

Added six tests covering the block reason, threshold equality, quota and mapping exceptions, spawn refusal, MCP refusal, rotation before kill, and the inbox text.

`cargo fmt`, `cargo fmt --check`, and offline Clippy with warnings denied passed. The four focused suites passed all 178 tests. `cargo test --offline` passed with 1,003 tests and one ignored fixture, using a temporary AGM home and Windows template fixture.
