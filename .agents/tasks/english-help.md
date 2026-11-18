# english-help

## Goal
Translate agmag's CLI help and user tutorials into English without changing behavior or weakening any existing rule.

## Scope
- `src/main.rs`: command and argument help only.
- `tests/cli_test.rs`: help-language and safety-documentation regression coverage.
- `README.md`, `AGENTS-TUTORIAL.md`, `HERDR-CORE-BOT.md`: translate prose, headings, placeholders and example instructions.
- `.agents/log/english-help.md`, `.agents/reports/english-help.md`: verification and handoff records.

## Constraints
- Preserve command/flag names, defaults, parsers, JSON keys, paths, model IDs and protocol values.
- Keep Vietnamese message codes (`GIAO`, `BÁO CÁO`, `LỖI`, `HỎI`, `CHẶN`, `ĐẠT`, `CHƯA ĐẠT`) and tier values where scripts consume them; explain them in English.
- Preserve user-only Codex/Claude stopping, explicit confirmation, fail-closed caller detection, OpenCode-only automatic rotation, budgets, permissions, worktree isolation, logging and release gates.
- Do not alter historical logs, research, designs, runtime messages or fixtures.
- Work on `docs/english-help` in a separate worktree; do not merge or release.

## Acceptance
- Root, every command and every nested subcommand show English help.
- All flags and positional arguments have English descriptions, including confirmation restrictions.
- Tutorials retain their rules and runnable command semantics; internal links match translated headings.
- `cargo test --offline` and `cargo clippy --offline --all-targets` succeed, or blockers are recorded accurately.

skills: karpathy-guidelines, rust-best-practices
