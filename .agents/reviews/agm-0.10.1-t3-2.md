verdict: FAIL
sha: d137ce1eca428528f0f1c9c394ba6ebc4f870a4c

## Blockers

- **Non-LF/CR Python `str.splitlines()` line breaks (`\x0b`, `\x0c`, `\x1c`, `\x1d`, `\x1e`, `\u{0085}`, `\u{2028}`, `\u{2029}`) bypass `protected_ini_sections` for `pytest` (`iniconfig`)** at [gate.rs:418-427](src/workflow/gate.rs#L418-L427), [gate.rs:451](src/workflow/gate.rs#L451), and [gate.rs:456-458](src/workflow/gate.rs#L456-L458): `protected_ini_sections` only normalizes `\r\n` and `\r` to `\n` and splits on `\n`. However, `pytest` parses `setup.cfg` (`[tool:pytest]`) and `tox.ini` (`[pytest]`) via `iniconfig`, which calls Python's `data.splitlines(True)` and splits on all Unicode line boundaries (`\x0b`, `\x0c`, `\x1c`, `\x1d`, `\x1e`, `\u{0085}`, `\u{2028}`, `\u{2029}`) — all valid UTF-8, so none trigger the `\u{fffd}` check.
  - **Failing input 1 (smuggling a protected section inside an unprotected section, `setup.cfg`):** base `"[metadata]\nname = app\n"`, head `"[metadata]\nname = app\x0c[tool:pytest]\x0caddopts = -k nonexistent\n"` (same for `tox.ini`: base `"[tox]\nenvlist = py312\n"`, head `"[tox]\nenvlist = py312\x0c[pytest]\x0caddopts = -k nonexistent\n"`). `protected_ini_sections` keeps `"name = app\x0c[tool:pytest]\x0caddopts = -k nonexistent"` as a single line in `[metadata]` whose `trim_start()` starts with `'n'` (not `'['`), drops `[metadata]`, and returns `Some([[""]]) == Some([[""]])` (no violation), while `pytest`/`iniconfig` splits on `\x0c`, strips trailing `\x0c`, parses `[tool:pytest]`/`[pytest]`, and applies `addopts = -k nonexistent`.
  - **Failing input 2 (hiding an option override behind a comment inside a protected section, `setup.cfg`):** base `"[tool:pytest]\naddopts = --strict-markers\n"`, head `"[tool:pytest]\naddopts = --strict-markers\n# note\x0caddopts = -k nonexistent\n"` (same for `tox.ini` under `[pytest]`). `protected_ini_sections` drops `"# note\x0caddopts = -k nonexistent"` at [gate.rs:457](src/workflow/gate.rs#L457) because `line.trim_start().starts_with(['#', ';'])` is true, returning `base == head` (no violation), while `pytest`/`iniconfig` splits on `\x0c`, skips `"# note\x0c"`, and overwrites `addopts`.
  - **Fix:** Fail closed (return `None`, matching `\u{fffd}` at [gate.rs:418-420](src/workflow/gate.rs#L418-L420)) if `text` contains any non-`\n`/`\r` Python `str.splitlines()` separator (`'\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{0085}' | '\u{2028}' | '\u{2029}'`), rather than normalizing them to `\n` (which would create a reverse differential with `configparser`). Add negative + boundary positive tests.
class: security

## Should fix

- None. All six round-1 blockers (`[name] [x]` trailing text, indented `[...]` continuation lines, leading-whitespace preservation, UTF-8 BOM, bare `\r`, and `[DEFAULT]`), the lost-CAS test ([workflow_test.rs:1546-1578](tests/workflow_test.rs#L1546-L1578)), and the `package.json` 0 ↔ 1 non-verification `"scripts"` equivalence ([gate.rs:494-499](src/workflow/gate.rs#L494-L499)) are closed, and legitimate edits to unprotected `[metadata]`, `[options]`, and `[isort]` sections pass.

## Nits

- [workflow_meta_test.rs:889-893](tests/workflow_meta_test.rs#L889-L893): `setup_cfg_metadata_change_passes` covers `[metadata]` and `[mypyx]`; adding `[options]` (including a multi-line `install_requires` item with extras like `pkg[extra]>=1`) and `[isort]` would directly exercise those common unprotected sections.
- [workflow_meta_test.rs:1488-1489](tests/workflow_meta_test.rs#L1488-L1489): `lint_bypass_allows_non_verification_scripts` still includes `"scripts":{}` in the last two `head` cases from round 1; now that 0 ↔ 1 empty projections are allowed again, removing `"scripts":{}` from those two cases restores coverage of 0 ↔ 0 alongside the 0 ↔ 1 cases above them.

## Could not verify

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --offline` could not be executed because shell commands are prohibited in this review.
- Exact per-commit hunk boundaries of `d137ce1` vs `8a664d3` and Tasks 1–2 could not be queried via `git show`; review used [.review-diff.patch](.review-diff.patch), [agm-0.10.1-t3-1.md](.agents/reviews/agm-0.10.1-t3-1.md), [2026-12-08-agm-0.10.1-plan.md](docs/superpowers/plans/2026-12-08-agm-0.10.1-plan.md#L162-L194), and the changed working-tree files.

## CEO decision (after round 2)

The single round-2 blocker is accepted and fixed by the CEO in the following commit: `protected_ini_sections` now fails closed (unparseable) on any Python `splitlines()` separator other than LF/CR (`  - U+0085 U+2028 U+2029`). Test `ini_python_line_separators_fail_closed` (negatives for setup.cfg and tox.ini, tab boundary positive). Both nits applied. Task 3 accepted; no round 3.
