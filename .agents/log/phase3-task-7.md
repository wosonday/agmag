# Phase 3 Task 7

Moved budget validation from `ops::budget_set` into the library as
`policy::validate_budget(scope, soft, hard, action) -> Result<&'static str>`.
It keeps the existing scope/threshold messages, accepts `block` only for
`provider:` scopes, and rejects it for task scopes with an error mentioning
`block`. `ops::budget_set` now calls it and keeps the human success line.
`src/main.rs` (CRLF preserved) carries the design's `--action` help text.

Tests added first: `validate_budget_units_and_actions` (units tokens/percent,
block rules, bogus scope, NaN, negative, soft > hard, unknown action) and CLI
`cli_budget_block_provider_only` (provider block stored and shown in
`budget ls --json`; task block exits 1). Both failed before implementation and
pass now; existing budget tests stay green.

Gates: `cargo fmt`, `cargo fmt --check`, `cargo clippy --offline --all-targets
-- -D warnings`, `cargo test --offline` all pass. `git ls-files --eol` confirms
CRLF/LF preserved with no whole-file rewrites.

Not done here: spawn-time block enforcement and budget tick text (Task 8).
