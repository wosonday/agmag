I’m aligning the diff against the lane C constraints and tracing the deadline and notification paths.

The deadline test coverage looks strong; I’m tracing whether busy-source and worker-slot branches still bypass the clock rather than only checking added tests.

VERDICT: FAIL
sha: 660c876b64d4e50c7e38787bba7283d15829ce

Blockers
- **Busy rotation sources still bypass the provider deadline.** `src/rotation.rs:616-620` returns from `warn_waiting_idle` before checking `successor_blocked` or `provider_wait_expired`. With an active block at 1,000 ms and the source busy at 61,001 ms, the row remains `pending` instead of reaching `needs_attention`.
- **Workflow worker-slot waits bypass deadline detection.** `src/src/workflow/engine.rs:1170-1174` returns when `max_workers` is reached before calling `spawn_blocked_by_provider`. At 60,011 ms with a block clock at 10 ms and the worker slots full, the run remains `spawning` instead of timing out.
- **Clearing a lifted provider block is incomplete.** Workflow spawning has no clock-clear action when `spawn_blocked_by_provider` returns `None` (`src/src/workflow/engine.rs:1184-1188`); the stale `provider_wait_ms` then survives an unrelated wait or `hc.ls` failure. Likewise, a successful handoff precheck followed by `MachineBusy` leaves the handoff-ready clock stale (`src/rotation.rs:805-835`). A new provider block later can therefore expire immediately from the old block’s timestamp.

Should fix
- None.

Nits
- None.

Could not verify
- Runtime tests and platform gates were not executed in this file-reading-only review.


## CEO override (Claude Opus 5.5, 2026-12-10)

Decision: **override — merge-ready**, with the reasons below. No code change.

- **Blockers 1–2 (busy source and worker-slot waits skip the deadline check).** This is the approved contract, not a
  defect. Plan [D4]: "The deadline is checked only while the provider is still blocked" and "Busy and worker-slot
  waits inside the same state still count." Busy time keeps counting: once the source is idle again and the provider
  is still blocked, `rotation_wait` sees the old `provider_wait_ms` and moves the row to `needs_attention` on that
  tick. A busy source is the agent's wait (R3: one warning, no deadline). A deadline for worker-slot (`max_workers`)
  waits is listed under "Out of scope (still deferred)".
- **Blocker 3 (the clock is not cleared when a block lifts inside the same state).** Plan [D4]: "The clock starts at
  the first provider block seen in the row's current state … Any state or stage change clears it." A row that stays
  in one state through a lifted block, another wait and a new block has been stuck in that state for the whole
  span. Surfacing it is the deadline's purpose. A resume or any state change clears the clock
  (`resume_after_provider_deadline_waits_again`, `provider_wait_clock_clears_on_state_change`).
- Round-1 "should fix" items (exact-deadline tests for `handoff_ready` and the `ProviderBlocked` race path) and the
  CEO's finding (expiry did not notify the manager) were fixed in `660c876`. WSL gate green (62 binaries ok).
