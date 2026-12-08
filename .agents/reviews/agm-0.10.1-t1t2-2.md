verdict: PASS
sha: 35d2948ab3fd8ceee21369be80100f28d58e97a1

## Blockers

None.

All round-1 blockers and should-fix items are resolved:
- `GitCli::diff_since` passes `--submodule=short` and `--ignore-submodules=none` ([git.rs](src/git.rs#L239-L259)), with an end-to-end gitlink test under `diff.submodule=log` and `diff.ignoreSubmodules=all` ([git_test.rs](tests/git_test.rs#L330-L378)).
- `out_of_scope_paths` fails closed on unreadable non-empty diff chunks ([gate.rs](src/workflow/gate.rs#L241-L255)) without blocking legitimate `git diff` entries: binary files, mode-only changes, and empty new/deleted files all populate `(Some(p), Some(p))` from `diff --git a/<p> b/<p>`; non-empty deleted files populate `(Some(p), None)` and non-empty new files populate `(None, Some(p))`; empty/whitespace diffs are ignored via `!file.trim().is_empty()`.
- `parse_brief` guards YAML-list `skills:` detection with `brief.get("skills").is_none()` ([brief.rs](src/workflow/brief.rs#L73-L86)), `path_allowed` rejects `..` segments before `.agents/` ([gate.rs](src/workflow/gate.rs#L182-L193)), `read_diff_paths` handles `copy from`/`copy to` ([gate.rs](src/workflow/gate.rs#L318-L327)), and `files_allowed_patterns` rejects comma-only and Windows drive-relative (`C:src/a.rs`) values ([brief.rs](src/workflow/brief.rs#L91-L113)).

## Should fix

- **Multi-entry and suffixed `--submodule=log` inputs in `pub fn out_of_scope_paths`** — [gate.rs:241-255](src/workflow/gate.rs#L241-L255), [gate.rs:304-336](src/workflow/gate.rs#L304-L336).
  Not exploitable via `GitCli::diff_since` (which forces `--submodule=short`), so this does not bypass the engine gate. However, because `read_diff_paths` now explicitly parses `Submodule ` lines, direct callers passing `git diff --submodule=log` output hit three edge cases:
  - Mixed file + submodule diff: `diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\nSubmodule vendor/sub 1111111..2222222:\n  > bump\n` stays in one chunk (`diff_files` only splits on `\ndiff --git `) and `read_diff_paths` breaks at `+++ `, so `out_of_scope_paths(diff, &["src/a.rs".into()])` returns `[]` instead of `["vendor/sub"]`.
  - Multiple submodules: `Submodule vendor/evil 1111111..2222222:\n  > a\nSubmodule vendor/ok 3333333..4444444:\n  > b\n` stays in one chunk and overwrites `old_path`/`new_path` with `vendor/ok`, so `out_of_scope_paths(diff, &["vendor/ok".into()])` returns `[]` instead of `["vendor/evil"]`.
  - Status suffixes such as `Submodule vendor/sub 2222222...1111111 (rewind):` or `Submodule vendor/sub 0000000...2222222 (new submodule)`: `rest.rsplit_once(' ')` splits at the final space and extracts `"vendor/sub 2222222...1111111"`, falsely failing `out_of_scope_paths(diff, &["vendor/sub".into()])`.

## Nits

- **No direct unit tests for binary, mode-only, and empty new file diffs under the fail-closed check** — [workflow_meta_test.rs:402-465](tests/workflow_meta_test.rs#L402-L465). The implementation handles all three cleanly via `diff_header_paths`, and `deleted_files_obey_scope` covers deleted files; adding explicit cases for `Binary files /dev/null and b/... differ`, `old mode 100644\nnew mode 100755`, and `new file mode 100644\nindex 0000000..e69de29` would guard against regressions.
- **Stored `files_allowed` delimiter assumption at gate time** — [engine.rs:125-129](src/workflow/engine.rs#L125-L129). Splitting `run.files_allowed` on `','` with `.map(str::trim)` instead of `", "` matches `files_allowed_patterns` while also tolerating any manually edited DB rows without spaces after commas.

## Could not verify

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --offline` (shell execution was forbidden for this review).
- Verbatim parity of `REQUIRED_FIELDS`, `VALID_PHASES`, `SNC_SLASH_RE`, `SNC_KV_RE`, and `get_tier` against the external harness reference files under `D:\.harnessing\agent-tutorial` (`templates/check_brief.py` and `scripts/harness_routing.py`), which are outside this workspace.
