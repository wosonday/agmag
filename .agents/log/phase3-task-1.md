# Phase 3 — Task 1

Test-first: added five failing tests to `tests/config_test.rs`, confirmed they
failed to compile, then implemented.

`src/config.rs` gains `SkillsCfg { paths }` and `TemplateCfg { provider }`
(both `#[serde(default, deny_unknown_fields)]`), plus `Config.skills` and
`Config.templates` (`#[serde(default)]`). `Config::load` now validates after
`[workflow]`: blank skill paths are rejected with `Invalid [skills] in <path>`;
template providers must be non-blank and whitespace-free, with
`Invalid [templates] in <path>` context. Missing sections and `Config::builtin()`
stay empty, so 0.6.0 providers.toml files load unchanged.

New tests: `skills_and_templates_default_empty`, `skills_and_templates_parse`,
`skills_unknown_key_rejected`, `template_unknown_key_rejected`,
`blank_values_rejected`.

Gates passed: `cargo fmt`, `cargo fmt --check`,
`cargo clippy --offline --all-targets -- -D warnings`,
`cargo test --offline` (all suites green). Both edited files remain LF; no
whole-file rewrites. No docs/superpowers edits, commits, branches, workflow
changes, or real hc/agm invocations.
