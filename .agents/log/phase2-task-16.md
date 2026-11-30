# Phase 2 Task 16

Bumped the crate to 0.6.0 (`Cargo.toml`, `Cargo.lock` via `cargo build --offline`); MCP `serverInfo.version` and `agm --version` now report 0.6.0 through the existing `CARGO_PKG_VERSION`/clap wiring.

`CHANGELOG.md` keeps an empty `[Unreleased]`, adds `## [0.6.0] - 2026-11-30` with the new workflow engine, MCP tools, log search and schema v6 bullets, retaining the prior unreleased items. Both READMEs gained the `agm workflow`/`agm log --grep` command rows, the two MCP tool rows ("10 tools"), the `[workflow]` config block and safety notes (six write locations; engine stops only OpenCode workers with `agm kill` authorization). `AGM-UPGRADE-SPEC.md` status line notes Phase 2 shipped as 0.6.0 with a design link.

Test-first: `version_flag_reports_release_version` (`tests/cli_test.rs`) and `initialize_reports_release_version` (`tests/mcp_test.rs`) both failed before the bump, pass after.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass. `CHANGELOG.md` stays CRLF; all other touched files LF.
