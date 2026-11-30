# Phase 2 Task 15

Added `src/history.rs` with `LogQuery`, `LogHit`, `like_pattern` and a single `UNION ALL` `search` over actions, messages and `task_runs.last_error`. Grep, task and kind filters are ANDed; English message kinds map to stored codes via `kind_from_english`.

`agm log` now takes an optional session positional plus `--grep`, `--task`, `--kind`. A search requires at least one filter and skips the log-file scan entirely; session-only form is unchanged.

Test-first additions: 7 tests in `tests/history_test.rs` (escaping, three sources, task/kind/combined filters, limit, 10k-row <200 ms timing) and 3 in `tests/cli_test.rs` (JSON grep, session/filter rejection, no-scan assertion).

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, and `cargo test --offline` all pass. `src/main.rs` retains CRLF; new files are LF.
