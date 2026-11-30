# agm Phase 2 — review fixes (on `feat/phase2-fixes`, base `feat/phase2-workflow` = 0.6.0)

Source: independent read-only reviews of Phase 2 (2026-11-30), findings verified against the code by the coordinator. Out of scope here (handled on the Phase 2b branch): gate timeout tree-kill and gate output-reader deadline in `src/workflow/gate.rs` `ShellGate::run`. Do not edit `ShellGate::run`'s timeout/kill/reader code.

## Global constraints (every task)

- Synchronous crate, no new dependencies, `cargo test --offline` must build.
- Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`.
- TDD: write the listed failing tests first.
- Keep each file's line endings (`git ls-files --eol`; `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are CRLF). No whole-file rewrites.
- Hard invariants: every MCP-reached action runs as `Caller::Agent` and fails closed; nothing may ever kill or interrupt a Claude Code or Codex process.

### Task 1: gate commands from agents must be allow-listed

Problem: `agm_workflow_submit` accepts `gate_cmd` and task files supply `gate:`/`verify:`; `meta::gate_preflight` only checks that the first token of each segment exists, so `echo ok; <anything>` from an agent is later executed by the daemon shell with the user's privileges.

- Config: `[workflow].gate_allow: Vec<String>` (`#[serde(default)]`, empty by default). Comparison is on the whitespace-normalised full command string (exact match, no prefix/glob).
- When the submitting caller is `Caller::Agent` (MCP submit, or any non-user CLI caller as decided by the existing `actions::detect_caller` path), the resolved gate command (whatever its source: `gate_cmd`, task-file `gate:`/`verify:`, default) must equal `[workflow].default_gate` or one entry of `gate_allow`; otherwise refuse the submit with `gate command not allow-listed for agent callers: <cmd>` and create no run. `Caller::User` keeps today's behaviour.
- Document `gate_allow` in the spec-facing docs touched by Phase 2 (README.md/README_vi.md config section) briefly.
- Tests first: MCP submit with `gate_cmd: "echo ok; whoami"` refused and no `task_runs` row; MCP submit with an allow-listed gate accepted; MCP submit using the default gate accepted; user CLI submit with a custom gate still accepted; config default + old file without `gate_allow` loads.

### Task 2: engine safety fixes (cancel/resubmit, feedback ordering, retire)

- A1 — `src/workflow/engine.rs` `cancel` and `submit`:
  - `cancel` retires live OpenCode workers/reviewers of the run through the existing `retire` (which respects `retire_workers`) after its CAS wins.
  - `submit` replacing a final row carries `spawn_seq` (and any per-role sequence counters) forward from the old row instead of restarting at 0, so a resubmitted run never reuses an old terminal name such as `wf-<task>-w1`.
  - Test: cancel a run whose worker is live → worker retired (kill recorded via `Caller::Agent`); resubmit → the next spawn uses a new name and does not adopt the old terminal.
- A3 — `apply_gate_outcome` (and any other path that sends worker feedback): commit the state CAS first; only the CAS winner sends the feedback message. A CAS loser sends nothing. Test: concurrent cancel wins → no feedback message row and no `hc.send` on the fake.
- A4 — `retire`: before calling `actions::kill`, require a **fresh** `hc.get(address)` that succeeds and reports app `opencode`; if `hc.get` fails or reports any other app, do not kill, log action `retire_skipped` with the reason, and leave the terminal row unchanged. Test with fake `Hc`: get fails → no kill; get says `codex` (or `claude-code`) → no kill; get says `opencode` → kill.

### Task 3: lint-bypass scanner hardening

Files: the diff scanner in `src/workflow/gate.rs` (functions around the `+++`/`diff --git` parsing, not `ShellGate::run`) and the diff call in `src/git.rs`.

- Produce the diff deterministically: `git -c core.quotePath=false diff --no-color --no-ext-diff --src-prefix=a/ --dst-prefix=b/ --no-renames ...` so non-ASCII paths are not C-quoted, `diff.noprefix` cannot remove prefixes, and a rename appears as delete + add.
- Parse headers structurally: only lines between `diff --git` and the first `@@` of that file are headers; `--- a/<p>` / `+++ b/<p>` / `/dev/null` set the old/new path; inside hunks, lines starting with `+++`/`---` are content.
- ESLint config detection checks **both** old and new paths, so deleting or renaming `.eslintrc*`/`eslint.config.*` is a violation.
- Also unquote C-quoted paths defensively (`"b/src/\303\251.ts"`) in case the caller's git still quotes.
- Tests first: rename `.eslintrc.json` → `lint.json` flagged; deletion of `eslint.config.js` flagged; `eslint-disable` added in a file with a non-ASCII name flagged (both quoted and unquoted header forms); a hunk content line `+++ b/not-js.txt` inside a `.ts` file does not hide a later `eslint-disable` in the same file; existing scanner tests still pass.

### Task 4: Copilot review follow-ups (cancel retires docs stage; feedback only after state check)

Source: Copilot review of f8e1588 (VERDICT: FAIL, 2 Major), verified by the coordinator.

- `src/workflow/engine.rs` `cancel`: after the cancel CAS wins, retire **every** live stage terminal of the run (worker, reviewer **and docs**), not only role `reviewer`. `retire` keeps its guards (fresh `hc.get`, app must be `opencode`, `retire_workers`). Test: cancel a run in `docs_updating` with a live OpenCode docs terminal → that terminal is retired; a stage terminal whose fresh app is `codex` is not killed.
- `deliver_worker_feedback` (and any other path that sends a message to a worker/reviewer after a state transition): open the `IMMEDIATE` transaction and verify the stored run still equals the expected row **before** calling `actions::send`; if it differs, return without sending. Keep the send and the follow-up state update inside that same transaction so a concurrent `cancel` either happens entirely before (nothing sent) or waits for the commit. Test: with a fake `Hc`, make the stored run change (simulated cancel) before delivery → no message row, no `hc.send` call; normal path still sends once and moves the run to `working`.

### Task 5: resubmit must not run beside a still-live old terminal

Source: second Copilot review (580bf41, VERDICT: FAIL, 1 Major), verified by the coordinator.

- `src/workflow/engine.rs` `submit`, when replacing a final (`cancelled`/`ready`/...) row: if the old row's `terminal` or `stage_terminal` is still `live` in the store (and, when `hc` is available, a fresh `hc.get` does not report it gone), refuse the resubmit with `<task> still has live terminal <addr>; stop it or wait before resubmitting` and change nothing (no delete, no insert, no action row other than none). Fail closed: if liveness cannot be determined, refuse.
- This applies regardless of `retire_workers` and regardless of the terminal's app (never kill anything here).
- Tests first: cancelled run whose worker is still live → resubmit refused, old row unchanged; same with a live docs/reviewer stage terminal; old terminal finished → resubmit accepted and `spawn_seq` carried forward; `retire_workers = false` + live worker → refused.
