# Phase 3 — Task 2: skill front matter + catalog scan

Task 2's implementation (`src/skills.rs`, `pub mod skills;` in `src/lib.rs`) was already present at HEAD from an earlier attempt's commit `1ef39cd`; no source edit was needed. To satisfy the plan's test-first requirement, added four `#[test]` functions to `tests/skills_test.rs`: CRLF+BOM front matter parses identically to LF; a block scalar stops at the next column-0 key; a skill without `description` yields `""`; `short_description` truncates by chars, not bytes. The file now has 15 tests covering front matter, name rules, one-level sorted scan, shadowing, warnings, size cap and descriptions.

Gates: `cargo fmt` clean; `cargo clippy --offline --all-targets -- -D warnings` clean; `cargo test --offline` green (839 tests, 0 failures). `tests/skills_test.rs` remains LF. No docs/superpowers, workflow, daemon, commit, or real agm/hc changes.
