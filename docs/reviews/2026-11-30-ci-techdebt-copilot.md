# CI and tech-debt branch — Copilot review

## Round 1 (483130d)

- **Major — `src/workflow/engine.rs:658-665, 188-195, 234-237`** — Recovery treats an unverified worker as unavailable and proceeds to spawn a replacement. **Failure scenario:** `hc.get` fails transiently or reports the stored terminal running Claude Code/Codex; retirement skips it, but a new worker starts in the same worktree, allowing concurrent modifications. **Fix:** distinguish confirmed-gone from unknown or mismatched status; don’t spawn until the old terminal is confirmed gone or safely retired, otherwise pause and surface the issue.
- **Major — `src/workflow/engine.rs:648-686`** — Feedback delivery and workflow-state persistence are not atomic across the external `hc.send`. **Failure scenario:** the send succeeds, then the process crashes or the database commit fails; the transaction rolls back, leaving the run queued, so the next tick sends the feedback again. **Fix:** use a durable outbox with idempotent delivery, or treat uncertain delivery as unresolved and surface it rather than retrying blindly.
VERDICT: FAIL

### Coordinator triage

- Finding 1 (spawn beside an unverified worker): valid, fixed in task 3 (fail closed to `needs_attention`).
- Finding 2 (feedback re-sent after a crash between `hc.send` and commit): accepted. Delivery is at-least-once; the only effect is the worker receiving the same `CHƯA ĐẠT` feedback twice. An outbox for exactly-once delivery is not worth its cost here. Do not re-report.

## Round 2 (review of e524579)

- **Major — store `finished`/`removed` trusted before a fresh `hc get`** (`retire_for_replacement`, `terminal_is_gone`): accepted. herdr can reuse a terminal address, so a stored state is not proof the old worker stopped. Fixed: when `hc` is available only a fresh `hc get` reporting `finished`/`removed` for the same address confirms the worker is gone (`not_found` still counts as gone only in `terminal_is_gone`, which is used for resubmit, as before); the stored state is a fallback only when no `hc` is available. Regression test `stored_finished_worker_is_not_trusted_when_herdr_reports_a_live_terminal`.
