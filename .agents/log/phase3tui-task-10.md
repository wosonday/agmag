# Phase 3 Task 10

Added the `workflows` text dashboard section. `src/dashboard.rs` gains
`WorkflowView`, `Snapshot.workflows`, and a `snapshot()` query over
`store.task_runs(false)` (non-final runs plus final ones under 24 h, attention
first, ≤50 rows). `Section::Workflows` joins `ALL` before `Messages` and
`SELECTABLE`, with a bounded renderer (60/110 columns), state colors, terminal
name resolution, first-line `last_error` under `└`, and a `… N more` cap at 20
rows. Added `workflows: Vec::new()` to test `Snapshot` literals and the minimum
`Section` match arms in `src/board/global_view.rs` needed to compile; no ratatui
panel tests were added (Task 11).

Added six `tests/dashboard_test.rs` tests (collection, width bounds, empty
hint, row cap, `view` parsing) and extended the ANSI roundtrip list. All
failed before implementation; 35/35 dashboard tests now pass.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`,
`cargo test --offline`, `cargo fmt --check` all pass; LF endings preserved.
