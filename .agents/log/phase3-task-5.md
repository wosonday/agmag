# Phase 3 Task 5

Added `agm skills ls|resolve` to the CLI. `src/main.rs` (CRLF preserved) gains
`Cmd::Skills` / `SkillsCmd` and two dispatch arms; `src/ops.rs` scans the
configured skill roots, prints a name/dir/description table or the JSON
catalog (`skills`, `shadowed`, `warnings`), and resolves comma-separated names
to absolute `SKILL.md` paths in input order. Scan warnings go to stderr with
`agm: skills: `. Unknown names exit 1 with empty stdout. Output follows the
explicit `--json` flag so piped sessions get plain paths from `resolve`.

Added four CLI tests plus three help cases; all five failed before
implementation and pass now (43/43 CLI tests).

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, and
`cargo test --offline` all pass. `git ls-files --eol` confirms CRLF/LF
preserved with no whole-file rewrites.
