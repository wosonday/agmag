verdict: FAIL
sha: 8b48300868fea18b62989e48bb04fb75c354cf45

## Blockers

- **Submodule scope bypass via `diff.submodule` / `diff.ignoreSubmodules` and fail-open `out_of_scope_paths`** — [git.rs:239-257](src/git.rs#L239-L257), [gate.rs:238-249](src/workflow/gate.rs#L238-L249), [gate.rs:298-319](src/workflow/gate.rs#L298-L319).
  `GitCli::diff_since` overrides seven git config options (`core.quotePath`, `--no-color`, `--no-ext-diff`, `--no-textconv`, `--src-prefix=a/`, `--dst-prefix=b/`, `--no-renames`) so repo/user git config cannot alter diff parsing, but it does **not** pass `--submodule=short` or `--ignore-submodules=none`. Meanwhile `out_of_scope_paths` silently drops any non-empty diff chunk for which `read_diff_paths` returns `(None, None)` instead of failing closed.
  - **Failing input (unit):** `out_of_scope_paths("Submodule vendor/sub 1111111..2222222:\n  > bump\n", &["src/a.rs".into()])` returns `[]` instead of blocking `vendor/sub`.
  - **Failing input (end-to-end):** A worker with `files_allowed: src/a.rs` runs `git config diff.submodule log` or `git config diff.ignoreSubmodules all` in its worktree (or inherits `diff.submodule = log` from `~/.gitconfig`) and commits a change to out-of-scope submodule `vendor/sub`. `GitCli::diff_since` emits `Submodule vendor/sub ...` without a `diff --git` header (or `""` with `ignoreSubmodules=all`), `out_of_scope_paths` returns `[]`, and the gate passes.
  - **Fix:** Pass `--submodule=short` and `--ignore-submodules=none` in `GitCli::diff_since`, and make `out_of_scope_paths` fail closed (e.g. flag any non-empty diff chunk where `(old, new) == (None, None)` or parse `Submodule <path> ...`).
class: security

- **Duplicate `skills:` line overrides first-occurrence-wins in `parse_brief`** — [brief.rs:73-85](src/workflow/brief.rs#L73-L85).
  Task 1 specifies that `Brief` follows `parse_task_file` ("first occurrence wins") and Rule 1 fires when `skills:` has an empty value followed by `^\s+-\s+\S`. However, `parse_brief` evaluates `key == "skills" && value.is_empty()` and sets `brief.yaml_skills |= ...` on **every** `skills:` line in the file rather than only the first occurrence.
  - **Failing input:**
    ```text
    tier: mid
    gate: cargo test
    skills: a, b

    Example to avoid:
    skills:
      - tdd
    ```
    `brief.get("skills")` is `Some("a, b")` (first occurrence wins, non-empty), yet `validate_brief(&brief, Tier::Mid, "abc", false)` returns `["skills: must be one CSV line, not a YAML list"]`, rejecting a valid (and 0.10.0-style) brief whose body quotes a YAML-list example at column 0.
  - **Fix:** Guard the check with `&& brief.get("skills").is_none()` before pushing to `brief.fields`.
class: spec

## Should fix

- **Missing scope-check tests for deletions, `.agents` prefix tricks, and symlink/submodule entries** — [workflow_meta_test.rs:1023-1098](tests/workflow_meta_test.rs#L1023-L1098).
  - No negative/positive test covers deleting an out-of-scope file (`--- a/secret.rs` / `+++ /dev/null`) in `out_of_scope_paths`.
  - `agents_dir_is_always_allowed` ([workflow_meta_test.rs:1054-1057](tests/workflow_meta_test.rs#L1054-L1057)) tests `.agents/tasks/a.md` and `.agents-other/a.md`, but does not test nested `x/.agents/a.md` or bare `.agents` (file/symlink at repo root).
  - No test covers symlink (`120000`) or submodule (`160000`) diff entries (including `diff.submodule=log` / `diff.ignoreSubmodules=all`).
- **`path_allowed` permits `..` traversal under `.agents/`** — [gate.rs:182-185](src/workflow/gate.rs#L182-L185).
  `path_allowed(&["src/a.rs".into()], ".agents/../Cargo.toml")` returns `true`. Real git tree paths cannot contain `..`, so this is not exploitable through normal `git diff`, but as a `pub fn` it should reject `..` segments in `.agents/` paths (`path.starts_with(".agents/") && !path.split('/').any(|s| s == "..")`).
- **`read_diff_paths` does not handle `copy from ` / `copy to ` headers** — [gate.rs:304-319](src/workflow/gate.rs#L304-L319).
  While `GitCli::diff_since` passes `--no-renames` (which disables copy detection), `out_of_scope_paths` is a `pub fn` that can receive diffs generated with `-C`. For a copy diff whose destination contains `" b/"` (e.g., `diff --git a/src/a.rs b/evil b/src/a.rs\ncopy from src/a.rs\ncopy to evil b/src/a.rs\n`), `diff_header_paths` splits via `rsplit_once(" b/")` into `old = "src/a.rs b/evil"` and `new = "src/a.rs"`, both of which match `files_allowed: src/**` and miss `evil b/src/a.rs`. Adding `copy from ` / `copy to ` alongside `rename from ` / `rename to ` closes this.

## Nits

- **`files_allowed: ,` (commas/spaces only) passes `validate_brief` and stores `Some("")`** — [brief.rs:90-108](src/workflow/brief.rs#L90-L108), [brief.rs:212-216](src/workflow/brief.rs#L212-L216), [engine.rs:1526](src/workflow/engine.rs#L1526). It fails closed at gate time (blocking all paths outside `.agents/`) and is explicitly tested in [workflow_brief_test.rs:704-707](tests/workflow_brief_test.rs#L704-L707), so it is safe, though rejecting comma-only values at submit would give clearer feedback.
- **Windows drive-relative patterns like `C:src/a.rs`** — [brief.rs:96-97](src/workflow/brief.rs#L96-L97). `drive_absolute` only checks `[drive, b':', b'/', ..]`, so `C:src/a.rs` is accepted (fails closed in `path_allowed` since git paths have no drive prefix).
- **`parse_snc` KV branch accepts unanchored word suffixes and multi-digit prefixes** — [brief.rs:140-156](src/workflow/brief.rs#L140-L156). Inputs like `"S=10 N=10 C=20"` (explicitly asserted in [workflow_brief_test.rs:741](tests/workflow_brief_test.rs#L741)) and `"tasks=0, plan=0, doc=0"` parse as `Some(Snc { .. })` instead of `None`. If that matches `check_brief.py`'s `SNC_KV_RE` verbatim, it is intentional parity; otherwise adding boundary checks would prevent false parses.

## Could not verify

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --offline` (shell execution was forbidden for this review).
- Verbatim parity of `REQUIRED_FIELDS`, `VALID_PHASES`, `SNC_SLASH_RE`, `SNC_KV_RE`, and `get_tier` against the external harness reference files under `D:\.harnessing\agent-tutorial` (`templates/check_brief.py` and its `scripts/harness_routing.py`), which are outside this workspace.
