# Task 3 — lint-bypass scanner hardening

Changed `src/git.rs` `diff_since` to emit a deterministic diff: `-c core.quotePath=false`, explicit `a/`/`b/` prefixes, `--no-renames`, plus existing `--no-color/--no-ext-diff/--unified=0` (renames become delete+add, non-ASCII paths stay raw).

Reworked `lint_bypass_violations` in `src/workflow/gate.rs`: structural header parsing (state resets at `diff --git`, headers end at first `@@`), both old and new paths checked for ESLint config changes, C-quoted path unquoting (octal escapes), and `+++`/`---` inside hunks treated as content so they cannot retarget later added lines.

Tests added: `tests/workflow_meta_test.rs` — config rename, config deletion, non-ASCII path (quoted + unquoted), `+++` hunk-content lookalike; `tests/git_test.rs` — non-ASCII unquoted and rename split under `diff_since`.

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass (59 workflow tests included).
