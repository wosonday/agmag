# Task 2 — product docs for agm 0.7.0

Changed: guide header/TOC/MCP sections now cover 0.4.0→0.7.0, with new §10 for `agm approval check`, `agm workflow` + `[workflow]`/`gate_allow`, `agm log --grep`, `agm sys --check`/`--ignore-health`/safe tree kill, skills over MCP (`[skills]`, `agm skills`, `resources`, `--role` allow-list), and `--action block`/`[templates]`; MCP table now lists all 10 tools. Updated version mentions and capability pointers in HERDR-CORE-BOT, AGENTS-TUTORIAL, BOT-CEO, docs/CLAUDE-ARCHITECT-CEO and docs/README. SKILL-ROUTING marks skills over MCP available in 0.7.0; AGM-UPGRADE-SPEC states phases shipped and lists deferred 2b/3b items.

Tests: Task 2 lists none; no Rust code/test changes.

Gates: lint 0 errors; pytest 98 passed + 28 subtests; `cargo fmt`, clippy `-D warnings`, `cargo test --offline` pass.
