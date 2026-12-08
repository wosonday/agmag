VERDICT: FAIL
sha: 9c631653e6ed8da6f7b34b8c66c036269214a04f

## Blockers
- `src/rotation.rs:612-614` emits a `waiting_idle` warning even when the interactive source is idle. If a managed terminal is idle, fresh status confirms idle, and `successor_blocked` returns a quota/provider block after the timeout, this branch still warns that the terminal is waiting to become idle. That violates Task 6’s busy-source condition.

## Should fix
- `src/rotation.rs:197-198` deduplicates through `open_inbox`’s exact text equality, not by rotation ID. An unresolved warning for the same rotation with different text (for example, after a wording change across an upgrade) will produce a duplicate.

## Nits
- None.

## Could not verify
- Windows/Linux runtime behavior and tests were not run, per the file/search-only restriction.
- No `rotations.detail` display or comparison consumer appeared in the provided reference files; consumers outside those files could not be checked.


## CEO decision
- Blocker accepted and fixed in ae38039 (no waiting_idle when an idle source waits on a blocked provider;
  test `idle_pending_blocked_by_provider_never_warns_waiting_idle` fails without the fix).
- Should fix (dedupe by text, not rotation id): kept. The text is stable and names the rotation id, so text
  equality is dedupe per rotation; a wording change across an upgrade gives at most one extra item.
