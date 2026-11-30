# Phase 4 Task 2 — Gate shell choice

`agm workflow submit --gate-shell` and `[workflow].gate_shell` select the shell.
Only user callers can override the configured value. The engine stores explicit
choices and resolves the selected executable once per job. Windows excludes
SystemRoot candidates for sh and bash. PowerShell preflight accepts cmdlet
names, and gate execution propagates cmdlet errors and native exit codes.

Added tests first for parsing, arguments, preflight, Windows PATH fallback,
PowerShell and Bash execution, missing shells, submission rules, engine
dispatch, and ASCII CLI help. The CLI assertion failed before implementation,
and the new Rust tests reached the expected missing-API compile failures.

The four targeted suites, `cargo fmt`, `cargo fmt --check`, and
`cargo clippy --offline --all-targets -- -D warnings` passed.
`cargo test --offline` passed 1,029 tests with one ignored fixture.
Verified CRLF for `src/main.rs` and LF for the other edited files.
