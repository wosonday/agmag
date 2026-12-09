VERDICT: FAIL
sha: adfe860a17f1609e7cbb2d95fe8db2f43b0c3dc4

## Blockers
- `scripts/agm-run.sh:281,301-307`: `check_untracked_paths` checks only `git ls-files --others`. If a failing gate creates `gate-output.txt` and stages it, it is no longer listed as “other”; `git reset --hard "$1"` then deletes it when that path is absent from the runner commit. This violates Task 6’s no-untracked-file-deletion rule. Add a regression test for a gate that stages a new file and fails, and preserve it during restore.

## Should fix
- None.

## Nits
- None. No `git clean` invocation appears in the changed runner script.

## Could not verify
- Windows execution: the Task 6 tests in `tests/run_script_test.rs` are `#[cfg(unix)]`; this file-only review cannot establish runtime behavior on Windows.

