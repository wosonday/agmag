# Phase 4 Task 9 — Built-in `agm-*` skills

Added three embedded protocol skills (`agm-worker-protocol`, `agm-reviewer-protocol`,
`agm-branch-ready-protocol`) under `assets/skills/`, LF and lint-clean.

`skills::Skill` gained `builtin: Option<&'static str>`; new `BUILTIN_SKILLS`, `builtin_skills()`,
`catalog(&SkillsCfg)`, `materialize_builtins()`. Disk skills with a built-in name are shadowed
with a warning; built-in reads serve only `SKILL.md`; `index.json` shows `builtin`/empty `dir`.
`SkillsCfg.builtin` defaults true via a manual `Default`. MCP uses `catalog`; `agm skills ls`
marks `(built-in)` and JSON adds `builtin`; `agm skills resolve` materializes under
`AGM_HOME/skills/builtin-<version>` (main.rs passes `&home`).

Tests: built-in front matter/names, catalog merge and shadowing, embedded read, materialize
write-once, config default, MCP list/read by a worker role, CLI resolve/ls. Existing exact
resource lists now disable built-ins.

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`,
`cargo test --offline` all pass; `python scripts/lint_harness.py` reports 0 errors.

Skipped: MCP prompts (Task 10).
