# Phase 2b Task 5

Released 0.6.1: `Cargo.toml`/`Cargo.lock` bumped. The two existing release-version tests (CLI `--version`, MCP `serverInfo.version`) were updated to 0.6.1 first and failed until the bump.

`CHANGELOG.md` (CRLF preserved) gained a Vietnamese 0.6.1 entry covering the `sysinfo` tree-kill, gate-timeout tree-kill, `agm sys --check`, health-gated spawn and workflow `resource_wait`. Both READMEs now list the five `[policy].spawn_*` keys and `agm spawn --ignore-health` (user-only), plus the current version; `agm sys --check` (exit 7 busy, CPU advisory) was already documented there. `docs/AGM-0.4.0-GUIDE.md` gained the same config/CLI notes in its MCP tool, hardening and troubleshooting tables.

Gates: `cargo fmt`, `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, and `cargo test --offline` all pass.
