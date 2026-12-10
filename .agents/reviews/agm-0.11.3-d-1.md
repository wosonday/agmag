I’m aligning the diff, D4 contract, and reference implementation before judging TLC results and invariant coverage.

VERDICT: FAIL
sha: 59f8dc28ce6a99e1c58af4ad2303e9ee5fc57637

**Blockers**

- `src/docs/tla/ManagedRotation.tla:172-186`: `Pending` checks `~source.idle` before the provider timeout. Failing input: interactive row in `pending`, `source.idle = FALSE`, `providerBlocked = TRUE`, `pwait >= Deadline`, `ProviderDeadline = TRUE`. The deadline branch is skipped until the source becomes idle, so busy waits do not trigger the deadline as D4 requires: “busy and worker-slot waits inside the same state still count.”

**Should fix**

- `src/docs/tla/ManagedRotation.tla:146-156,227-236`: Add an explicit modeled witness for provider unblock on the deadline tick and for the exact boundary. The TLA+ suite currently checks the aggregate pass and liveness results but not these boundary/unblock interleavings separately.
- `src/docs/tla/ManagedRotation.tla:182`: `Pending` timeout should be evaluated before its busy branch, matching `BeginInteractive`’s timeout ordering at line 229.

**Could not verify**

- The full TLC logs and state directories referenced by `FINDINGS.md` are not present in the supplied bundle, so independently reproducing the reported counts or inspecting witnesses was not possible.


## CEO override (2026-12-10)

Verdict overridden to PASS for merge.

- **Blocker (Pending checks `~source.idle` first):** not a defect. Plan Task 4 Step 1 places the timeout
  in "`Pending` (idle, interactive, `providerBlocked`)". It matches lane C's `src/rotation.rs`: a busy
  pending source returns through `warn_waiting_idle` before any provider check, and `rotation_wait`
  (the only expiry check) runs only once the source is idle. D4's "busy waits still count" means that
  busy time keeps adding to the clock, and in the model it does: `Clock` advances `pwait` while
  `providerBlocked`, whether the source is idle or not. Once the source turns idle, the first tick
  expires the row. Liveness without provider fairness still holds because idle fairness remains
  (`ManagedRotationProviderDeadline.cfg`, exit 0).
- **Should fix (boundary / unblock witnesses):** TLC already explores every interleaving, including an
  unblock on the deadline tick, because `ProviderUnblock` and `Pending`/`BeginInteractive` are separate
  actions. `Deadline = 2` stands for "past the strict `>`", as FINDINGS states. Rust boundary tests
  belong to lane C (`block_lifted_at_deadline_proceeds`, `pending_provider_wait_at_deadline_keeps_waiting`, `pending_provider_wait_past_deadline_needs_attention`).
- **Should fix (ordering in `Pending`):** this ordering follows the Rust code, so there is nothing to change.
- **Could not verify (TLC logs):** the CEO re-ran all three checks; the results are in FINDINGS on the branch (59f8dc2).
