# Phase 2 Task 12

The daemon now keeps one `ShellGate`-backed workflow engine and ticks it after rotation on each interval. `agm done --source workflow` accepts the workflow source case-insensitively.

Added `daemon_loop_ticks_workflow_after_rotation` and `done_source_accepts_workflow`. Both failed before implementation and passed afterward.

`cargo fmt`, `cargo fmt --check`, strict offline Clippy, and `git diff --check` passed. The isolated offline suite passed 866 tests using a temporary Windows worker template. Five existing fixtures capable of terminating processes were filtered to honor the no-kill requirement. Existing file endings were verified. The CLI help still lists the preexisting sources.
