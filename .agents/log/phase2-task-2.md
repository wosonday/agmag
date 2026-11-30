# Phase 2 Task 2 — schema v6

- Added `src/store/schema_v6.sql` verbatim from the design: durable `task_runs` and the three workflow/history indexes.
- Advanced `SCHEMA_VERSION` to 6 and applied the forward-only migration inside the existing initialization transaction.
- Added test-first regressions for hand-built v5 migration with preserved session, action, and approval-grant data, required table/index creation, and idempotent reopening. Observed the expected failures before implementation.
- Updated latest-version assertions (including older v1/v2 migration tests), renamed the v4 migration test, and added `task_runs` to the exact table list.
- Gates passed: targeted store tests (28), `cargo fmt`, `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, and `cargo test --offline`.
- Existing edited files retain LF; new files use LF. No design/plan edits, dependencies, commits, branches, or real-environment `hc`/`agm` commands.

Skipped later tasks and live-environment smoke tests; migration validation used temporary databases.
