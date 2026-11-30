# Phase 2 Task 1 — `[workflow]` config

Implemented `WorkflowCfg` in `src/config.rs` exactly per design: all 12 keys, `Deserialize/Debug/Clone/PartialEq`, `#[serde(default, deny_unknown_fields)]`, manual `Default`, and `validate()` checking tier template names (`[A-Za-z0-9_-]`, non-empty), optional reviewer/docs templates, non-zero review/timeout values, and absolute `worktree_root`. `Config` gained `#[serde(default)] pub workflow`; `Config::load` now calls `workflow.validate()` with `Invalid [workflow] in <path>` context after policy validation. Built-in config keeps defaults via serde.

Added five tests to `tests/config_test.rs`, written first and confirmed failing to compile: `workflow_defaults_when_section_missing`, `workflow_section_parses`, `workflow_unknown_key_rejected`, `workflow_invalid_values_rejected`, `builtin_config_has_default_workflow`.

Gates: targeted `cargo test --offline --test config_test` 25/25; `cargo fmt` and `cargo fmt --check` clean; `cargo clippy --offline --all-targets -- -D warnings` clean; `cargo test --offline` all pass (42 suites ok). Endings remain LF; no changes under `docs/superpowers/`, no commit.
