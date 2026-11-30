# Phase 4 Task 11

Managed Claude Code and Codex rotations now wait when fresh quota reaches a provider's hard block limit. The check runs before the handoff request and again before successor launch. Each unchanged block reason logs one `rotation_wait` action. Rotation resumes when the block lifts. Existing template-block messages are preserved.

Added tests for app mapping and stale quota, extended the Codex precheck test, and covered waiting and resuming from both rotation states. Both rotation tests verify that the fake terminal receives zero kill or interrupt calls.

`cargo fmt`, `cargo fmt --check`, and `cargo clippy --offline --all-targets -- -D warnings` passed. All 123 focused tests passed. The isolated `cargo test --offline` run passed 1,072 tests with seven process-termination tests filtered out to honor the no-kill instruction.
