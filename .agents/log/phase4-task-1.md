# Phase 4 Task 1 — schema v7, TaskRun columns, [workflow] keys, SubmitReq: Default

- `SCHEMA_VERSION` is now `pub const = 7`; `Store::initialize` adds `gate_shell`, `docs_done`,
  `review_ref`, `branch_entry` to `task_runs` via `add_column_if_missing`.
- `TaskRun` carries the four fields (appended after `updated_ms`); `TASK_RUN_COLS`, `task_run_from`,
  `insert_task_run` (32 placeholders) and `cas_task_run` include them.
- `WorkflowCfg` gains `gate_shell` (""), `regate_after_docs` (true), `update_branches` (false),
  `auto_resume` ("off"); `validate` rejects bad values case-insensitively after trimming.
- `SubmitReq` derives `Debug, Clone, Default`.

Tests: v6→v7 migration keeps rows; new columns round-trip and CAS; phase 4 config defaults and
value validation; schema-version literals replaced with `SCHEMA_VERSION`.

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`,
`cargo test --offline` (all suites) pass. All touched files remain LF.
