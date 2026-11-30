# Phase 4 implementation review — Copilot (2026-12-01)

## Round 1 (7368485)

- **Blocker — Unix gate cleanup `killpg` after the snapshot**: accepted. A group member started after the protection check (e.g. Claude Code or Codex) would be signalled unchecked. Fixed: no group-wide signal. Each of up to 4 passes re-reads the tree plus the shell's process group, refuses the whole cleanup if any member is Claude Code or Codex, and signals only individually identity-checked processes (pidfd on Linux); the unreaped shell goes first so it stops starting new members. Residual: a process that leaves the group with `setsid` after the last pass is not found (already accepted in Phase 2b).
- **Major — unbounded `child.wait()` after a refused cleanup**: accepted. Gate timeout now reaps with `wait_bounded` (2 s) on both platforms; a refused tree leaves the shell running instead of hanging the gate. Test `wait_bounded_gives_up_on_a_running_child`.
- **Major — `answered_since` counted undelivered messages**: accepted. Only `status = 'sent'` messages count. Test cases for `failed` and `queued` in `answered_since_rules`.
- Also: Linux clippy (rust 1.100) found two `nonminimal_bool` lints and two Windows-only test items; fixed. Verified with WSL Ubuntu: Linux clippy clean, lib tests 150/150. Nine integration tests fail on Linux on `main` as well (Windows path assumptions) — tracked separately, not Phase 4.

## Round 2 (af4daac) — OpenCode `rev` agent (Copilot monthly quota exhausted)

- p4A workflow (free OpenCode Zen model): PASS. Minor 1 (`auto_resume` validated case-insensitively but compared exactly at runtime): fixed, test `auto_resume_answered_by_message_normalised`. Minor 2 (`gate_shell = "cmd"` accepted on Unix): fixed, rejected by `WorkflowCfg::validate` off Windows.
- p4B process safety (deepseek-v4.1-flash): PASS. Minor 1 (exec into `claude`/`codex` between the identity refresh and `pidfd_send_signal`): accepted residual — the refresh is already adjacent to the signal and no portable atomic "kill only if still this image" exists. Minor 2 (quota fetchers do not print survivors when pidfd is unavailable): accepted as follow-up; fail-closed behaviour is correct.
- p4C skills/MCP/FTS (deepseek-v4.1-flash): PASS. Minors fixed: worker protocol now says the sender is identified by `HC_TERMINAL_ID` (not the cwd) and names Rust lint bypasses (`#[allow]`, `#[ignore]`, `clippy.toml`, `[lints]`); branch-ready protocol says `branches_file` must be absolute; `agm skills resolve` materializes only the requested built-ins (`materialize_builtins_where`, test `materialize_only_requested_builtins`).
