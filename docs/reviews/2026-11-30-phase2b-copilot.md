# Phase 2b review (Copilot)

**Blocker** — `src/workflow/meta.rs:89-101`, `src/workflow/gate.rs:57-65`: Gate preflight checks only the first executable name, while execution still uses `cmd /C` or `sh -c`. Agent-controlled gates can submit `echo ok; <payload>` and execute arbitrary shell commands. **Fix:** execute allowlisted gates as argv without a shell, or restrict gates to trusted operator-configured identifiers.
**Major** — `src/actions.rs:293-300`: Agent `kill`/`interrupt` authorization falls back from a failed/empty `hc get` result to the stored app. A stale stored `opencode` app can authorize `hc.kill` for a terminal that is now Claude/Codex or unknown. **Fix:** for agent kill/interrupt, require a fresh successful OpenCode classification; never use stored app or unknown status as authorization.
VERDICT: FAIL

## Coordinator triage (2026-11-30)

- Blocker (gate shell): **not valid**. Since the Phase 2 review fixes (task 1, merged in 6ce404d), `workflow::submit` refuses any gate from a `Caller::Agent` unless it exactly equals `[workflow].default_gate` or an entry of `[workflow].gate_allow` (`src/workflow/engine.rs` ~1040-1046, error `gate command not allow-listed for agent callers`). Those strings are operator-configured, i.e. trusted; `gate_preflight` is only a typo/prose check, not the trust boundary. Do not re-report unless the allow-list check itself is bypassable.
- Major (`actions::current_app` fallback for agent kill/interrupt): **valid, pre-existing** (since 52c4505). Fixed in Phase 2b task 7.

## Round 2 (be2edad)
**Major** — `src/workflow/gate.rs:76`, `src/proc.rs:338` — If a timed-out gate shell has already exited, `kill_child_tree` returns without cleaning its descendants; `kill_exited_gate_tree` is only used after shell exit is detected by the normal polling path. A descendant can remain running and retain output pipes or continue work after a timeout. **Fix:** On the timeout branch, first check whether the shell has exited and use `kill_exited_gate_tree`; otherwise use `kill_child_tree`.
VERDICT: FAIL

Triage: valid (narrow race between the exit poll and the timeout cleanup). Fixed in the next commit: the timeout branch re-checks shell exit and uses kill_exited_gate_tree when it already exited. No deterministic test: the window cannot be forced reliably.

## Round 3 (4d76692)
- **Blocker** — `src/proc.rs:240-267, 291-294`: Process identity is checked before termination, but Unix termination uses `process.kill()` by PID, leaving a race between the check and signal. **Failure scenario:** the checked process exits and its PID is reused by Claude Code or Codex before the signal; the replacement process can be killed. **Fix:** bind verification and termination to an OS process handle that cannot be reused (such as a pidfd where supported), and fail closed where that cannot be guaranteed.
- **Major** — `src/workflow/gate.rs:81-86`; `src/proc.rs:338-343`: The timeout branch rechecks whether the shell exited, then calls `kill_child_tree`; that helper can reap an exited shell and return without cleaning descendants. **Failure scenario:** the shell exits after the recheck but before the helper’s `try_wait`, leaving its descendants running after the gate times out. **Fix:** make the exit check and descendant cleanup race-safe, preserving the shell identity until exited-tree cleanup completes.
VERDICT: FAIL

Triage:
- Blocker (Unix PID reuse between identity check and signal): **accepted residual risk, Unix only**. On Windows (the supported platform here) `proc::terminate` opens a process handle, re-verifies the start time through that handle and terminates through the same handle, so there is no reuse window. On Unix `sysinfo` signals by PID; closing that window needs pidfd (a new dependency or nightly std API), which Phase 2b's no-new-dependency rule excludes. The window is microseconds and additionally requires the PID to be reused by a Claude Code/Codex process. Do not re-report; track as follow-up "pidfd-based termination on Linux".
- Major (exit between recheck and kill_child_tree): **valid, fixed** — the timeout branch now always falls back to `kill_exited_gate_tree` when `kill_child_tree` returns None, so there is no window between two checks.

## Round 4 (baa5d68)
**Major** — `src/workflow/gate.rs:82-84`, `src/proc.rs:338-340, 219-222`: The Unix timeout fallback can lose the gate shell before cleaning up its descendants. **Failure scenario:** The exit poll sees the shell running just before the deadline; it exits before `kill_child_tree` calls `try_wait`. That call reaps the shell and returns `None`, so `kill_exited_gate_tree` cannot find the unreaped shell and misses its process-group descendants. They can survive the timeout and keep working or holding pipes open. **Fix:** Preserve the shell until exited-tree cleanup completes; on Unix, run cleanup without first reaping it.
VERDICT: FAIL

Triage (user chose "one more Unix round"): valid on Unix. Fixed by `proc::kill_gate_tree`:
- Unix: the shell is never reaped before cleanup (exit polling already uses `waitid(WNOWAIT)`); after the protection check the gate's private process group (pgid = unreaped shell PID, which cannot be reused while unreaped) is killed at once with `killpg(SIGKILL)`; this also closes the round-3 PID-reuse window for group members. Processes that left the group (setsid) are still handled per checked PID (residual, documented).
- Windows: unchanged behaviour (owned handle keeps identity), moved into `proc::kill_gate_tree`.
- Verification limit: built and tested on Windows only (934 tests); the `#[cfg(unix)]` code was not compiled locally (no Unix Rust toolchain on this machine).
