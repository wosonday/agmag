verdict: FAIL
sha: 70d7a95

## Blocker

- `class: security` — [src/workflow/gate.rs:294-332](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L294-L332): Inserting or deleting an unprotected TOML table header bypasses `scoped_config_changed` on both sides.
  - **Eviction via pure insertion:** Inserting `[package.metadata.x]` at line 2 inside `[lints.clippy]\nall = "deny"` (diff `@@ -1,0 +2 @@\n+[package.metadata.x]`) yields no `-` lines for `Side::Base`, and on `Side::Head` line 2 resets `*protected = false` before emitting `protected[1] = false`. Result: 0 violations while every subsequent lint rule is moved out of `[lints.clippy]` (valid `Cargo.toml`; same with `[tool.x]` inside `[tool.ruff.lint]`).
  - **Injection via pure deletion (`+0` count hunk):** Deleting `[package.metadata.x]` from `[lints.clippy]\n[package.metadata.x]\nall = "allow"` (diff `@@ -2 +1,0 @@\n-[package.metadata.x]`) sees `protected[1] = false` on `Side::Base` and no `+` lines on `Side::Head`, silently moving `all = "allow"` into `[lints.clippy]` with 0 violations.
- `class: security` — [src/workflow/gate.rs:296-298](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L296-L298): Valid column-0 TOML table headers using quoted segments or spaces around `.` (e.g., `["lints".clippy]`, `[workspace . lints]`, `[tool."ruff".lint]`, `[tool . mypy]`) do not match `table.starts_with(prefix)` and bypass section-scoped detection. Normalize/unquote dotted key segments before prefix matching.
- `class: security` — [src/workflow/gate.rs:342-355](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L342-L355): Appending a duplicate `"scripts": {}` (or `"scripts": {"build": "tsc"}`) member in `package.json` overrides and disables an earlier `"scripts"` block's `lint`/`typecheck`/`test`/`verify`/`check` entries (JSON/npm last-key-wins). Because the new `"scripts"` object has no protected child keys, `package_script_lines` never marks its line `true`, so the edit passes with 0 violations. Mark all `"scripts"` spans/keys protected when duplicate `"scripts"` members exist.

## Should fix

- [src/workflow/gate.rs:296](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L296): Indented TOML headers (`  [lints.clippy]`) and inline/dotted-key overrides under parent/root tables (e.g., `[workspace]\nlints.clippy.all = "allow"` or `[tool]\nruff.lint.ignore = ["ALL"]`) are valid TOML outside column-0 `[...]` matching; also, checking that only whitespace or `#` follows `]`/`]]` prevents column-0 multiline array elements like `["a"],` from resetting `*protected`.
- [src/workflow/gate.rs:361](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L361): `json_members` does not strip a UTF-8 BOM (`\u{feff}`), so a BOM-prefixed `package.json` (accepted by Node/npm) skips all `"scripts"` checks.
- [src/git.rs:97-116](file:///D:/Project/agmag.wt/review-t2/src/git.rs#L97-L116): `GitCli::file_at_rev` checks `ls-tree --name-only` without verifying blob type, so a directory path returns `Ok(Some("tree ..."))` instead of `Ok(None)` and a submodule/gitlink errors on `git show`.
- [tests/workflow_meta_test.rs:629-672](file:///D:/Project/agmag.wt/review-t2/tests/workflow_meta_test.rs#L629-L672): Add unit tests for `[[...]]` array-of-tables (e.g. `[[tool.mypy.overrides]]` and a non-protected `[[bin]]` closing `[lints.clippy]`), bare `[lints]`/`[workspace.lints]`, and regression tests for the three blockers above.
- [src/workflow/gate.rs:455-464](file:///D:/Project/agmag.wt/review-t2/src/workflow/gate.rs#L455-L464): `diff_header_paths` returns `new = None` if `old` is C-quoted and `new` is unquoted (currently masked by `---`/`+++` and `rename to`, but latent for header-only diffs).

## Not verified

- Build, formatting, lint, and test execution (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline`) — shell commands disallowed.
- Exact commit file list, `git diff 1f80d12..70d7a95` (including `Cargo.lock` and file line endings via `git ls-files --eol`), and live `GitCli` execution — shell/git commands disallowed (`Cargo.toml` itself was read and contains no new crates).
