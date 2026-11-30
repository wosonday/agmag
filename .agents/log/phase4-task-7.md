# Phase 4 — Task 7

Schema v8: FTS5 trigram search for `agm log --grep`.

Changed: `SCHEMA_VERSION` is now 8; `Store::initialize` runs the new
`src/store/schema_v8.sql` (external-content `actions_fts`/`messages_fts`,
six sync triggers, `rebuild`) inside the existing `BEGIN IMMEDIATE` block, so
older DBs are indexed on first open. `src/history.rs` gains `fts_phrase` and
`search` uses `…_fts MATCH` for patterns of 3+ characters (Unicode
case-insensitive); shorter patterns and `task_runs.last_error` keep `LIKE`.

Tests: `fts_phrase_quotes`, trigram Unicode case-insensitivity, literal
wildcards/quotes, short-pattern LIKE, FTS-vs-LIKE equivalence over 400 seed
rows, `migrates_v7_to_v8_indexes_existing_rows`, and the exact table list in
`store_test` now includes the FTS shadow tables.

Gates: `cargo fmt` clean, `cargo clippy --offline --all-targets -- -D warnings`
clean, `cargo test --offline` all green. All touched files LF.
