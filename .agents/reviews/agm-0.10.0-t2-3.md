verdict: PASS
sha: 288f206b4032

Reviewer: Claude CEO (round 3 after two Neon FAIL rounds; max_review_rounds = 2 reached).

## Checked
- src/workflow/gate.rs scoped_config_violation / protected_toml_changed / toml_subtree: whole-file parse with toml 1.2,
  subtree equality for tool.{ruff,mypy,pyright,pytest}, lints, workspace.lints. Inline tables, dotted and quoted keys,
  array-of-tables order: handled by the parser (round 2 Blockers 1-2).
- package_scripts_changed / PackageJson visitor: order-keeping members, duplicate top-level scripts and duplicate
  protected keys flagged on head; parse errors (1e400, recursion limit, non-object root) return None and are reported
  "(unparseable)" when the file changed (round 2 Blocker 3). Adding a scripts object without protected keys passes.
- Gates at this commit: cargo fmt --check, clippy -D warnings, cargo test --offline all green, 1316 #[test].

## Should fix (later, not blocking)
- class: other — a pre-existing duplicate "scripts" in an unchanged-scripts package.json is flagged on any edit of
  that file (fail closed, rare).
- class: spec — mypy.ini, pytest.ini, setup.cfg, tox.ini, .flake8 are not in the protected config list.

## Not verified
- Linux build (WSL gate runs before merge).
