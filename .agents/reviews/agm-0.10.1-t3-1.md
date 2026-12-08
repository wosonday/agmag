verdict: FAIL
sha: 8a664d3f70c3ac466a4c03c507943b33b7fe2b1c

## Blockers

- **INI header trailing-text bypass (`[name] [x]`)** at [gate.rs:408-414](src/workflow/gate.rs#L408-L414): `header.strip_suffix(']')` strips only the *last* `]` on the line instead of splitting at the *first* `]` or rejecting interior `]`. Python `configparser` (`SECTCRE = r"\[(?P<header>[^]]+)\]"`, matched with `re.match`) stops at the first `]` and ignores trailing text, so `mypy` and `flake8` parse `[mypy] [x]` as `[mypy]` and `[flake8] [x]` as `[flake8]`.
  - Failing input (`setup.cfg`): base `[metadata]\nname = app\n`, head `[metadata]\nname = app\n[mypy] [x]\nignore_errors = True\n` (same for `[flake8] [x]` or `[tool:pytest] [x]` in `setup.cfg`, and `[flake8] [x]` / `[pytest] [x]` in `tox.ini`). `protected_ini_sections` computes `section = "mypy] [x"`, marks it unprotected, and returns `Some([]) == Some([])` (no violation).
class: security

- **Indented `[...]` continuation line drops protection for the remainder of the section** at [gate.rs:404-418](src/workflow/gate.rs#L404-L418): calling `.map(str::trim)` *before* checking `line.strip_prefix('[')` misparses an indented continuation line (which `configparser` treats as part of the current option value, not a section header) as a new section.
  - Failing input (`tox.ini`): base `[testenv]\ndescription =\n    [note]\ncommands = pytest\n`, head `[testenv]\ndescription =\n    [note]\ncommands = true\n` (or `setup.cfg` with `[mypy]\nexclude =\n    [a-z]\nstrict = True\n` → `strict = False`). `    [note]` is trimmed to `[note]`, flipping `protected = false`, so the `commands` / `strict` modification is ignored (no violation). Conversely, any indented continuation line starting with `[` without a trailing `]` (e.g., `    [ -f foo ] && pytest` in `tox.ini` or `    [a-z]+` in `setup.cfg`) fails `strip_suffix(']')?` and falsely marks unrelated edits unparseable.
class: security

- **Leading-whitespace trimming lets an option be silently turned into a continuation line** at [gate.rs:404](src/workflow/gate.rs#L404): `text.lines().map(str::trim)` discards leading indentation, which is semantically significant in INI (`configparser`). Indenting an option line absorbs it into the previous key's value and deletes the option. (Note: the Task 3 plan wording "trim each line" led to this, so the rule should preserve indentation/continuation status rather than stripping leading spaces.)
  - Failing input (`tox.ini`): base `[testenv]\ndescription = run tests\ncommands = pytest\n`, head `[testenv]\ndescription = run tests\n    commands = pytest\n` (or `setup.cfg`: base `[mypy]\nfiles = src\nstrict = True\n`, head `[mypy]\nfiles = src\n    strict = True\n`). Both sides normalize to the exact same trimmed lines and pass with no violation while `commands` / `strict` is erased.
class: security

- **UTF-8 BOM (`\u{feff}`) on line 1 hides a leading protected INI section** at [gate.rs:397-408](src/workflow/gate.rs#L397-L408): unlike `parse_package_json` ([gate.rs:457](src/workflow/gate.rs#L457)), `protected_ini_sections` does not strip a leading `\u{feff}`, and `str::trim()` does not strip BOM. A leading `\u{feff}[tool:pytest]` (or `\u{feff}[mypy]`) fails `line.strip_prefix('[')` and stays unprotected.
  - Failing input (`setup.cfg`): base `""`, head `"\u{feff}[tool:pytest]\naddopts = -k nonexistent\n"` (or base `"\u{feff}[tool:pytest]\naddopts = --strict-markers\n"`, head `"\u{feff}[tool:pytest]\naddopts = -k nonexistent\n"`). `pytest` (`iniconfig`) strips BOM and applies the setting, while `protected_ini_sections` returns `Some([]) == Some([])` (no violation).
class: security

- **Bare `\r` line breaks bypass `str::lines()` in INI files** at [gate.rs:404](src/workflow/gate.rs#L404): Rust's `str::lines()` splits only on `\n` and `\r\n`, whereas Python `open()` uses universal newlines and splits on bare `\r`.
  - Failing input (`setup.cfg`): base `[metadata]\nname = app\n`, head `[metadata]\nname = app\r[mypy]\rignore_errors = True\n`. `protected_ini_sections` sees one unprotected line `"name = app\r[mypy]\rignore_errors = True"` and returns `Some([]) == Some([])` (no violation), while Python `configparser` parses `[mypy]` with `ignore_errors = True`.
class: security

- **`[DEFAULT]` section in `setup.cfg` and `tox.ini` injects options into protected sections** at [gate.rs:410-414](src/workflow/gate.rs#L410-L414): Python `configparser` (used by `mypy`, `flake8`, and `tox`) inherits every option in `[DEFAULT]` into all other sections that do not explicitly override that key.
  - Failing input (`setup.cfg`): base `[mypy]\nstrict = True\n`, head `[DEFAULT]\nignore_errors = True\n[mypy]\nstrict = True\n` (or `[flake8]\nmax-line-length = 88\n` with added `[DEFAULT]\nignore = E,W,F\n`). `protected_ini_sections` ignores `[DEFAULT]` and returns identical `[mypy]`/`[flake8]` sections (no violation), disabling the linter/typechecker.
class: security

## Should fix

- **Lost-CAS test rolls back the winning transition and does not check for `workflow_error`** at [workflow_test.rs:1541-1566](tests/workflow_test.rs#L1541-L1566): the `BEFORE UPDATE` trigger runs inside `apply_gate_outcome`'s `IMMEDIATE` transaction ([engine.rs:759-765](src/workflow/engine.rs#L759-L765)); when `!save_stage(...)` returns early, `tx` drops and rolls back the trigger's `UPDATE task_runs SET state = 'cancelled'`, leaving `row.state == "gate_checking"` rather than verifying that a winning `"cancelled"` state survives. Additionally, because `Engine::tick` swallows errors into `workflow_error` actions and returns `Ok(())` ([engine.rs:68-82](src/workflow/engine.rs#L68-L82)), an error thrown before CAS would still satisfy every assertion in this test. Assert that no `workflow_error` or `workflow_gate` action was logged, and drive the concurrent state change outside `apply_gate_outcome`'s transaction (e.g., via a hook on `Git`/`GateExec`) so `row.state == "cancelled"` can be asserted.
- **Behavioral regression for adding a non-verification `"scripts"` object to `package.json`** at [gate.rs:470-489](src/workflow/gate.rs#L470-L489) and [workflow_meta_test.rs:1301-1339](tests/workflow_meta_test.rs#L1301-L1339): going from 0 to 1 `"scripts"` member with no protected keys (e.g., `{"name":"app"}` → `{"name":"app","scripts":{"build":"tsc"}}`, or adding a new `package.json` with `{"scripts":{"build":"tsc"}}`) now changes projection length from `0` to `1` and is blocked, requiring two pre-existing tests (`lint_bypass_allows_non_verification_scripts` and `lint_bypass_compares_added_or_deleted_package_json_to_an_empty_object`) to be modified. This matches Task 3 item 3's literal wording ("and so is a list whose length changed"), so it is not a spec violation, but worth confirming whether 0 ↔ 1 with an empty protected projection should remain allowed while still blocking any `len >= 2` mismatch.
- **Missing INI edge-case tests** in [workflow_meta_test.rs:801-859](tests/workflow_meta_test.rs#L801-L859): add negative + boundary positive tests for duplicate protected INI sections (unchanged preexisting duplicate vs added/edited duplicate), renamed/deleted section headers while keeping body lines (e.g., `[mypy]` → `[MYPY]`, removing `[mypy]` or removing `[metadata]` after `[mypy]`), continuation lines, BOM, `[DEFAULT]`, and a mode-only change on an unparseable INI (`base == head`).

## Nits

- [gate.rs:409](src/workflow/gate.rs#L409): `header.strip_suffix(']')?.trim()` trims whitespace inside `[...]`, whereas `configparser` treats `[ mypy ]` as section name `" mypy "`. Fail-closing on it is harmless, just inconsistent with `configparser` if header parsing is tightened.
- [receipt.rs:60](src/workflow/receipt.rs#L60): `u64::try_from(field.len())` (or `field.len() as u64` with a comment) is marginally cleaner than `as u64`; the length-prefixed FNV-1a framing and `is_config` coverage themselves are correct and match the spec.
- [workflow_meta_test.rs:832-833](tests/workflow_meta_test.rs#L832-L833): `tox_comment_only_change_passes` indents `  commands = pytest ` without a preceding option (invalid in `configparser`); once continuation-line indentation is preserved, keep `commands = pytest` at column 0 and test trailing whitespace/comments/blank lines instead.

## Could not verify

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --offline` could not be run because shell commands are prohibited in this review.
- Exact per-commit hunk boundaries of `8a664d3` vs Tasks 1 and 2 could not be queried via `git show 8a664d3`; Task 3 hunks were identified from [.review-diff.patch](.review-diff.patch) and [2026-12-08-agm-0.10.1-plan.md](docs/superpowers/plans/2026-12-08-agm-0.10.1-plan.md#L162-L194).
