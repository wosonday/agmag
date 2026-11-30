# agm — make the test suite pass on Linux (branch `chore/linux-tests`, base agm 0.8.0)

GitHub CI (`.github/workflows/ci.yml`) runs `cargo test` on `ubuntu-latest`. On Linux (verified in WSL Ubuntu, rust 1.100) nine integration tests fail on `main`; all lib tests pass. Linux is available through WSL: `wsl.exe -d Ubuntu-D -- bash -lc 'cd /mnt/d/Project/agmag.wt/linux-tests && CARGO_TARGET_DIR=$HOME/agm-target-lt cargo test --no-fail-fast -q --test <name>'` (use it to reproduce and verify; the build directory must stay `$HOME/agm-target-lt`). The Windows suite must stay green too.

## Global constraints (every task)

- Synchronous crate, no new dependencies. Gates on Windows: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`.
- Do not delete tests and do not weaken what they check on Windows. When a test encodes Windows-only semantics (drive letters, case-insensitive paths, `cmd` scripts, `.exe`), keep it as `#[cfg(windows)]` and add a Unix counterpart that checks the same rule with Unix paths/scripts — unless the product code itself is wrong on Unix, then fix the code.
- Keep line endings (`git ls-files --eol`). Hard invariants unchanged: MCP-reached actions run as `Caller::Agent` and fail closed; nothing kills or interrupts Claude Code or Codex.

### Task 1: make all nine Linux failures pass

Done when the Windows gates are green AND `cargo test --no-fail-fast` plus `cargo clippy --all-targets -- -D warnings` pass in WSL (the runner checks this). Group A — path- and fixture-dependent tests:

Failures on Linux (`cargo test --no-fail-fast`):
- `tests/project_test.rs` `roots_are_normalized_and_worktrees_join_main` (line ~97): left `"D:\PROJECT\SHOP"`, right `"D:\Project\shop"` — Windows-path case normalisation assumed.
- `tests/project_test.rs` `load_project_view_joins_snapshot_and_store` (~762) and `load_project_view_stage_falls_back_to_live_termview_cwd` (~1001): stage `None`, expected `Some("wip")` — fixture cwd uses Windows paths that do not match on Unix.
- `tests/correlate_test.rs` `unique_cwd_time_match_links` (~65): 0 links, expected 1 — same cwd/path issue likely.
- `tests/hook_test.rs` `sets_ctx_window_for_transcript_and_links_terminal` (~54): 2 vs 1.
- `tests/model_test.rs` `sanitizer_removes_private_data_and_preserves_structure` (~23): `NotFound` reading a file — probably a fixture path with `\` separators or case mismatch.
Decide per test: Windows-only semantics → `#[cfg(windows)]` + Unix counterpart; otherwise fix the code/fixture so both platforms pass.

Group B — process / script tests:

- `tests/cli_test.rs` `approval_emit_failure_exits_1_not_swallowed` (~1384): exit code 0, expected 1 on Linux — find how the emit failure is provoked (likely a Windows-only trick such as an invalid handle or a locked file) and give Unix an equivalent (e.g. stdout closed / `/dev/full`).
- `tests/rotation_test.rs` `rotation_listed_template_with_bad_disk_fallback` (~501, panics `missing-command`) and its `_child` (~539, `failed` vs `done`): the fake agent command is probably a `.cmd`/Windows script; give Unix a `#!/bin/sh` fake with the executable bit (pattern already used in `tests/opencode_models_test.rs`).
