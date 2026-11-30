# Phase 2b Task 1

Added shared process-tree planning and cleanup. The planner orders descendants before their parents, rejects missing or reused roots, and refuses any tree containing Claude Code or Codex. Codex quota, OpenCode quota, and OpenCode model lookup now use the guarded child cleanup. Windows uses identity-checked process handles because sysinfo 0.40.4 delegates termination to a shell command there.

Added six tests before implementation. They cover ordering, cycles, missing roots, PID reuse, protected agents, and a shell with a sleeping grandchild.

Passed `cargo fmt`, `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, and `cargo test --offline` in an isolated Windows environment. All 896 tests passed.
