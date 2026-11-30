# Phase 2b Task 4

Spawn now uses an injectable health probe. RAM or disk pressure records `spawn_busy` and blocks spawning. Only an interactive user can override it with `--ignore-health`. CPU pressure remains advisory and records one `spawn_cpu_warn` per spawn. Workflows retry in their existing state and deduplicate `resource_wait` across daemon restarts. Both rotation paths check health before opening a successor, and OpenCode checks before retiring its current worker.

Fake-probe tests cover MCP refusal, the user-only override, advisory warnings, queued and spawning recovery, and both rotation paths.

`cargo fmt`, `cargo fmt --check`, and strict offline Clippy passed. The isolated offline test suite passed with seven existing process-termination tests filtered out.
