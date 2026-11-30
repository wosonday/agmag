Task 5 (Git trait additions) complete.

Changed: `src/git.rs` gains four `Git` trait methods with default `bail!` bodies (existing fakes compile unchanged) and `GitCli` implementations: `rev_parse` (`rev-parse --verify <rev>^{commit}`), `current_branch` (`--abbrev-ref HEAD`), `worktree_add` (reuses an existing `refs/heads/<branch>`, otherwise `worktree add -b` from the base), and `diff_since` (`--no-ext-diff --no-color --unified=0 <base> HEAD`).

Tests added to `tests/git_test.rs`: `rev_parse_and_current_branch`, `worktree_add_creates_branch_then_reuses_existing_branch`, `diff_since_shows_added_lines`, `current_branch_of_missing_dir_errs`, plus a `git_out` helper. Written first; confirmed they failed to compile before implementing.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`, `cargo fmt --check` all pass; `git_test` 8/8. `git ls-files --eol` confirms both files remain LF; diff is 111 insertions only.
