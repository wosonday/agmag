# Phase 3 Task 11

Added ratatui overview tests for the `workflows` panel to `tests/global_view_test.rs`: a titled panel at 110 columns showing task id and state, an ASCII-mode no-box-drawing check, a three-panel (Terminals/Inbox/Workflows) fit check at 110x40 and 60x20, and `Section::Workflows` in the bridged-section title/body test.

No production change was needed: task 10 already added `Section::Workflows` to the bridged arms of `section_desired_rows`/`draw_section` and to `section_title` in `src/board/global_view.rs`, so the tests passed once written. LF endings preserved; MCP role filtering untouched.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass (50/50 in `global_view_test`).

Risk: ASCII mode does not sanitize the text renderer's `└` in a `last_error` row; not covered here.
