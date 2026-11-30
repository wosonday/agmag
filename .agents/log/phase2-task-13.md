# Phase 2 Task 13

Added the `agm workflow` CLI: `Cmd::Workflow`/`WorkflowCmd` in `src/main.rs` (submit, ls, show, resume, cancel) with English help, and five `ops::workflow_*` functions that call the existing engine API and print JSON via `print_json` or a `comfy_table` (reusing `crate::table`/`hhmm`, made `pub(crate)`). `table()`/`hhmm()` visibility changed only. `SubmitReq` is built from the flagged args; actor is `hc_terminal()` or `"user"`; `submit` uses `GitCli`. A one-line `#[allow(clippy::large_enum_variant)]` keeps the clap-owned arg enum under strict clippy.

Tests added to `tests/cli_test.rs` (all failed first, then passed): `cli_workflow_submit_ls_show_cancel`, `cli_workflow_resume_rejects_queued`, `cli_workflow_submit_rejects_prose_gate`, plus six workflow paths in `cli_help_is_english_for_every_command`.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`, `cargo fmt --check` all pass. Line endings verified: `src/main.rs` remains `i/crlf w/crlf`; ops and tests remain LF.
