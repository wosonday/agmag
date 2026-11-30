# Phase 2b Task 7

Agent `kill`/`interrupt` authorization now uses only a fresh `hc get`. In `src/actions.rs`, `current_app` was split into `fresh_app` (hc only, no stored fallback) and `stored_app` (display/user hint). Agent callers are allowed only when the fresh app is `opencode`; an hc error, missing app, `codex`, `claude-code`, or any other app is refused with a clear error and no `hc.kill`/`hc.interrupt`. User behavior is unchanged.

Tests: added `agent_cannot_kill_opencode_worker_without_fresh_app` and `agent_kill_and_interrupt_require_fresh_opencode_app` (hc error with stored opencode, fresh codex over stored opencode, fresh opencode allowed) in `tests/actions_test.rs`. Updated policy/rotation fakes to report fresh opencode where a kill is expected.

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass.
