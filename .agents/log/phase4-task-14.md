Task 14 (release 0.8.0). Version bumped in `Cargo.toml`/`Cargo.lock`; CLI and MCP version assertions updated to 0.8.0. `CHANGELOG.md` (CRLF) gained a Vietnamese 0.8.0 section; `README.md`/`README_vi.md` and `docs/AGM-0.4.0-GUIDE.md` (LF) document all four `[workflow]` keys, `[skills].builtin`, `--gate-shell`/`--branch-entry`, FTS5 trigram grep, built-in skills, MCP prompts, provider block and pidfd; `AGM-UPGRADE-SPEC.md` status links the Phase 4 design.

Tests added first (watched fail at 0.7.0, then pass at 0.8.0): `release_version_is_consistent_across_version_files` and `release_docs_cover_phase4_features` in `tests/cli_test.rs`.

Gates: `cargo fmt`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass. `cargo run -- --version` prints `agm 0.8.0`. CRLF preserved for `CHANGELOG.md`/`src/main.rs`. Harness lint shows only the pre-existing `target/` error from task 13.
