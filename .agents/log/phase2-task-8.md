# Phase 2 — Task 8

Implemented only engine part A: policy-aware ticks, per-run error isolation, worktree creation/reuse and task-file copying, durable spawning CAS, deterministic names, worker-slot limits, reviewer/docs spawning, store/Hc adoption, guarded retirement, and needs-attention notifications. Spawn failures use the public classifier; undelivered briefs retain the opened terminal and resume stage.

Added the listed spawn/recovery tests plus CAS-loss, per-run isolation, retirement guards, and manager-notification coverage. The Windows fallback test isolates template overrides in a child process. Confirmed initial failures before implementation and a notification regression before its fix.

Gates passed:
- `cargo fmt`
- `cargo clippy --offline --all-targets -- -D warnings`
- `cargo test --offline`
- `git diff --check`

Existing LF/CRLF endings preserved. No dependencies, plan/spec edits, commits, branches, or real-environment Hc/agm commands. Engine tests use fakes and temporary directories; live-runtime smoke testing was intentionally skipped. Later workflow transitions remain deferred.
