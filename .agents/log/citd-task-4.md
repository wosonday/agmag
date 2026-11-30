Task 4 fixes `agm sys --check` text output. `src/main.rs` previously enabled JSON whenever stdout was not a terminal, so piped/captured `--check` always printed JSON. Now only an explicit `--json` selects JSON on the health-check path; plain `--check` prints `ok`, `ok (warn: …)` or `busy: …` even when piped. All other commands keep the prior TTY-based default.

Added test-first `cli_sys_check_human_output_without_json` in `tests/cli_test.rs`: with `--samples 1`, exit is 0 or 7 and stdout starts with `ok` or `busy:`; it failed before the fix (JSON). The existing `cli_sys_check_json_shape` still verifies `--check --json` parses with `status` and matches the exit code.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, and the full `cargo test --offline` all passed. CRLF in `src/main.rs` and LF in `tests/cli_test.rs` were preserved.
