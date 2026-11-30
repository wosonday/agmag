# Phase 3 — Task 1

Task 1 was already implemented at HEAD (commit `0ed23f6`); no new source
changes were needed. Verified against plan/design: `src/config.rs` defines
`SkillsCfg { paths }` and `TemplateCfg { provider }` with
`#[serde(default, deny_unknown_fields)]`, `Config.skills` / `Config.templates`
with `#[serde(default)]`, and `Config::load` validation with
`Invalid [skills] in <path>` / `Invalid [templates] in <path>` context.
Missing sections and `Config::builtin()` stay empty, so 0.6.0 configs load
unchanged.

Five tests are present in `tests/config_test.rs`:
`skills_and_templates_default_empty`, `skills_and_templates_parse`,
`skills_unknown_key_rejected`, `template_unknown_key_rejected`,
`blank_values_rejected`.

Gates re-run green: `cargo fmt`, `cargo clippy --offline --all-targets --
-D warnings`, `cargo test --offline` (30/30 config tests; all suites pass).
Edited files remain LF. No docs/superpowers, workflow, daemon, commits or
real hc/agm invocations.
