# Phase 4 Task 13

Quota fetch now verifies the owned Codex app-server's executable identity, exact argv, parent PID, and start time. It uses the existing checked path for descendants, then stops and reaps the root through its Child handle. The Unix fallback reaper remains available when cleanup returns no report. The general planner still refuses Codex and Claude.

Added seven planner tests and a native fake app-server test that verifies reaping after stdin EOF. The fake reproduced the leak before implementation. Bounded the existing timeout fixture so it exits on its own.

Windows gates passed with isolated test fixtures. `cargo fmt`, `cargo fmt --check`, strict offline Clippy, and `cargo test --offline` passed. The suite reported 1,087 passed and one existing fixture ignored.
