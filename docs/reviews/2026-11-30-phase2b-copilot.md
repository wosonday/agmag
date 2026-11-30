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
