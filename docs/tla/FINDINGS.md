# BRANCHES.md lock findings — 2026-12-08

**Decision required from the CEO before changing `src/branches.rs`.**
Both requested safety properties and the requested liveness property fail.
The fresh-lock gap is reproducible on
Windows too; it does not require POSIX rename-over-empty-directory behavior.

## Tool and bounds

Java: Temurin 21.0.13.1, Windows 11. The jar downloaded from
`https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar`
reports **TLC 2026.12.06.053005, revision ee917f6**. SHA-256:
`28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b`.
It matches the preinstalled jar. Thus these results identify the actual
binary used, **not a verified v1.8.0 binary**.

Bounds: three processes, one acquisition/update each, time 0..3,
`Stale = 2`, `Timeout = 1` (one tick represents 30 seconds).
The README contains runnable isolated checks. Safety/error-prefix traces below
are shortest one-worker breadth-first traces in those configurations; TLC's
liveness lasso is not guaranteed shortest. State counts include the initial
state. Renaming symmetric processes gives equivalent traces.

| Check | Result | Trace states | Distinct states visited |
| --- | --- | ---: | ---: |
| `MutexWhileFresh` | violated (F2) | 10 | 2,344 |
| `NoLostUpdate` | violated (F2 extended) | 14 | 9,410 |
| `NoLostUpdate`, constrained to `MutexWhileFresh` | violated (F1) | 14 | 8,807 |
| `MUT_NO_RECHECK`, `RecheckKeepsFresh` | violated (M1) | 9 | 1,482 |
| `MUT_NO_TOKEN`, `DropKeepsForeign` | violated (M2) | 12 | 5,098 |
| `NoWriterError` (shortest F3 prefix) | violated (F3) | 8 | 982 |
| Unmutated guard monitors + `WaitingWritersFinish` | violated (F3), exit 13 | 18 + stuttering; graph depth 25 | 33,085 |
| Unmutated guard monitors + `WaitingWritersFinishOrError` | pass, exit 0 | graph depth 25 | 33,085 |

Review-round-1 reruns used the corrected distinct `"error"` state and only
`EXTENDS Integers`. Each complete temporal check generated 77,122 states,
exhausted its queue and checked both temporal branches. All safety/error-prefix
checks exited 12. Safety-only runs deliberately exclude the temporal property
so the shortest safety counterexamples are visible. Full logs/configurations
are under `tempfile.gettempdir()/opencode/branches-lock-review1` on the run host.

## F1 — expired holder can overwrite a committed update

Known limit of reclaimable locks: expiry does not revoke a returned guard or
prevent its holder from committing an old read snapshot.

Shortest expired-holder trace (the `slow` check):

| Transition | Action and relevant state |
| ---: | --- |
| 1 | `Create(h)`: ownerless directory, mtime 0 |
| 2 | `Owner(h)`: holder enters at 0 |
| 3–4 | Two ticks: now 2; holder is expired |
| 5 | `Read(h)`: snapshot 0 |
| 6–7 | `Create(w1)` fails; `Age(w1)` observes stale directory |
| 8 | `Rename(w1)`: move holder directory to gone |
| 9–10 | `Create(w2)`, `Owner(w2)`: new guard at time 2 |
| 11 | `Read(w2)`: snapshot 0 |
| 12 | `Write(h)`: version 1 |
| 13 | `Write(w2)`: snapshot 0 differs from version 1; `lost = TRUE` |

Moving `Read(h)` before the ticks and swapping the final two writes gives the
slow-holder-resumes-last variant with the same failure and trace length.
The reclaimer can also finish deleting the stale directory and acquire itself;
the stale guard still has no fencing check at commit.

Rust: `lock_cex_slow_holder_lost_update_reproduces`. It reads under the holder
guard, forces expiry using zero TTL, acquires through the real reclaim loop,
commits a second entry, then writes the holder's old snapshot. The second
entry is absent. Zero TTL avoids a 60-second test delay; it does not simulate
fresh-lock behavior.

## F2 — rename exposes an absent lock path before freshness is rechecked

This is broader than the documented POSIX restore micro-gap. A fresh owner
can be displaced by a stale observation, and another writer can acquire the
vacated path **before** the recheck. Token-checked Drop does not prevent this
overlap; it only avoids deleting the replacement in the modeled Drop action.

Shortest `MutexWhileFresh` trace:

| Transition | Action and relevant state |
| ---: | --- |
| 1 | `Create(h)`: directory exists without owner at time 0; pause h |
| 2–3 | Two ticks: now 2 |
| 4–5 | `Create(w1)` fails; `Age(w1)` observes stale ownerless directory |
| 6 | `Owner(h)`: publishes token, mtime 2, enters fresh critical section |
| 7 | `Rename(w1)`: moves fresh h directory to gone; main path is absent |
| 8–9 | `Create(w2)`, `Owner(w2)`: w2 also enters at 2 |

Both guards are fresh, so `MutexWhileFresh` fails at state 10. No POSIX
replacement or restore action has happened. If w1 now rechecks, it sees a
fresh gone directory but cannot restore because w2 occupies the main path.
The displaced live directory remains at the stale-suffixed path.

Shortest unrestricted `NoLostUpdate` trace: take the same trace, insert
`Read(h)` after transition 6, then append `Read(w2)`, `Write(h)`, `Write(w2)`.
Both snapshots are 0; the final write commits against version 1. This is
13 transitions / 14 states. Interchanging the two writes loses w2's update
instead, as in the Rust reproduction.

Rust: `lock_cex_fresh_rename_gap_reproduces`. Channels pause h inside its
create hook before owner publication. After a 2.2-second ownerless pause,
w1 uses a 2-second TTL; its rename hook resumes h and waits for its returned
guard, then performs the real rename and acquires w2 before returning.
The recheck cannot restore, w1 times out, and two live fresh guards coexist.
Their writes lose an entry; dropping displaced h preserves w2's token and
the orphaned gone directory remains. The test passes on Windows.

## F3 — owner publication can abort instead of acquiring or timing out

After `create_dir` succeeds, reclamation can move the unpublished directory.
Writing `dir/owner` then returns `NotFound`; `acquire_lock_with` returns `Err`
even though the main lock path is free to retry. This is terminal `"error"`,
not post-critical-section `"done"`. Accepting `"done"` previously hid this
violation of the requested `WaitingWritersFinish` property.

Shortest error-exit prefix, isolated with `NoWriterError` (7 transitions /
8 states, including Init):

| Transition | Action and relevant state |
| ---: | --- |
| 1 | `Create(w1)`: ownerless directory at time 0; pause before owner write |
| 2–3 | Two ticks: now 2; unpublished directory is stale |
| 4 | `Create(h)` fails because the directory exists |
| 5 | `Age(h)` observes stale directory |
| 6 | `Rename(h)` moves it to gone; main path is absent |
| 7 | `Owner(w1)` fails: `pc[w1] = "error"`, main path still absent |

`"error"` has no outgoing process action, so no continuation can make w1
enter CS or time out. Other processes and Tick can finish, then stutter
forever without violating weak fairness. The full temporal run independently
found an 18-state lasso followed by stuttering: w2 creates, h and w1 observe
contention, time advances to 3, w1 reclaims and creates a replacement, h times
out, w2 publishes into that replacement and completes its update/Drop, then
w1's owner write errors at the now-absent path. Thus merely adding fairness
does not repair the requested property. The separately named weaker
`WaitingWritersFinishOrError` passes; it permits errors, not successful retry.

Rust: `lock_cex_owner_write_notfound_reproduces`. Channels pause the writer
in its create hook. A reclaimer using zero TTL performs the real rename in its
rename hook, resumes the writer and waits for its result before proceeding.
The test asserts the underlying `io::ErrorKind::NotFound` and that the main
path is absent when acquisition returns `Err`; reclamation subsequently
completes successfully. Zero TTL forces the stale schedule without a real
60-second delay. The passing test characterizes today's error, not a fix.

## M1 — removing the recheck is detected

Set only `MUT_NO_RECHECK = TRUE`, check `RecheckKeepsFresh`.
Shortest trace: F2 transitions 1–7, then `Recheck(w1)` discards the fresh
directory rather than attempting restoration (8 transitions / 9 states).
The historical monitor turns false even without a third acquisition.

## M2 — removing the Drop token check is detected

Set only `MUT_NO_TOKEN = TRUE`, check `DropKeepsForeign`.
Shortest trace: F2 transitions 1–7, `Read(h)`, `Write(h)`, `Create(w2)`,
`Drop(h)`. The mutated Drop deletes w2's fresh ownerless directory
(11 transitions / 12 states). The token monitor turns false.

These monitors both pass over the full unmutated graph. Thus the mutation
results are specific to the removed defenses, not merely rediscoveries of
the already-failing mutex/lost-update properties. Existing Rust tests
`reclaim_gives_back_a_lock_that_became_fresh_before_rename` and
`drop_does_not_remove_a_lock_owned_by_someone_else` cover those defenses;
production code was not mutated.

## Scope and disposition

The model includes the POSIX restore-over-empty possibility but neither
shortest base finding depends on it. Drop check/removal is abstracted as
atomic; separate syscall races and other limits are listed in README.
No lock fix, runtime dependency, branch, commit or release change is included.
The passing Rust tests intentionally freeze unsafe behavior pending the CEO's
decision; they are not evidence that the lock is safe.

## Managed rotation

Task 4 models `src/rotation.rs` without changing production code. The
checked-in default configuration intentionally fails `OneRotationPerTerminal`.
The requested properties are not all true of today's implementation.
CEO disposition is required before any fix or contract change.

### Model and checks

`ManagedRotation.tla` bounds one source terminal to OpenCode, Claude Code
or Codex, two one-shot rotation rows (automatic/manual), deadline 2 and one
crash. Rows/files/external terminals survive restart. Fairness covers each
row's Tick and the clock, not idle transitions or eventual free capacity.
The README gives the source mapping, exclusions and executable isolated
configuration/mutation recipe. Tool: TLC **2026.12.06.053005 (ee917f6)**,
Temurin **21.0.13.1**, Windows 11, the same jar identified above.

Safety counts are one-worker breadth-first prefixes including Init.
Liveness prefixes/lassos are not necessarily shortest and TLC may stop at an
intermediate temporal check with states still queued. A passing check below
means the complete bounded graph was exhausted, not an unbounded proof.

| Check (README recipe) | Result | Trace states / graph depth | Distinct states visited |
| --- | --- | ---: | ---: |
| `current-safe`: kill, handoff and single-successor invariants | pass | depth 31 | 254,534 |
| `current-recovery`: `CrashRecoveryCompletes` | pass | depth 31 | 254,534 |
| `current-mutex`: `OneRotationPerTerminal` | violated (R1), exit 12 | 6 | 355 |
| `current-finish`: `RotationsFinish` | violated, exit 13 | 9, loop to 8; depth 12 | 13,267 |
| `cancelled`: `CancelledFinishes` | violated (R2), exit 13 | 15, loop to 14; depth 15 | 16,288 |
| `pending`: `PendingAdvances` | violated (R3), exit 13 | 10, loop to 5; depth 16 | 16,772 |
| `interactive-block`: `InteractiveReadyAdvances` | violated (R4), exit 13 | 11, loop to 10; depth 15 | 14,002 |
| `opencode-block`: `OpenCodeRequestAdvances` | violated (R5), exit 13 | 16, loop to 11; depth 12 | 6,144 |
| `control`: all four safety invariants, atomic start/stable environment | pass | depth 27 | 5,755 |
| `control-live`: recovery and finishing, same control | pass | depth 27 | 5,755 |
| `kill`: `MUT_KILL_INTERACTIVE` | detected, exit 12 | 8 | 420 |
| `duplicate`: unchecked start | detected, exit 12 | 4 | 43 |
| `handoff`: `MUT_SKIP_HANDOFF` | detected, exit 12 | 8 | 447 |
| `recovery`: `MUT_REOPEN_ON_RECOVERY` | detected, exit 12 | 13 | 1,530 |
| `timeout`: `MUT_NO_LINK_TIMEOUT` | detected, exit 13 | 13 + stuttering; depth 27 | 5,161 |

These temporal prefixes/counts are from the completed long-limit run;
intermediate temporal-check timing and lasso selection can vary on rerun.
Complete safety/recovery runs each generated **1,537,978** states; the
stable controls each generated **22,289**. Logs/configs are in the README's
`opencode/managed-rotation` temporary directory on the run host.

### R1 — concurrent `start` calls can insert two active rows

`start` checks `SELECT EXISTS` and later inserts without a transaction or
uniqueness constraint covering active rotations. A manual call can check
while no row exists, pause before INSERT, and resume after the daemon has
inserted its own row. Both return `true`, leaving two `pending` rotations
for the same source.

TLC: open source → check automatic → check manual → insert automatic →
insert manual. `OneRotationPerTerminal` fails in **6 states**.

Rust: `rotation_cex_concurrent_start_reproduces` uses two real SQLite
connections and a bounded busy-handler/channel schedule. A writer blocks
the manual call's INSERT *after* its empty SELECT; the daemon-style call
inserts before the writer commits. Both calls succeed and the count is 2.
There are no timing sleeps or production hooks.

### R2 — cancellation is outside the requested finishing outcomes

An automatic interactive rotation becomes `pending` while the agent is
busy; context then falls below the warning threshold. Tick persists
`cancelled`, which active-row queries never revisit. This is a terminal
outcome in the implementation, but not one of the plan's required
`done`/`failed`/`needs_attention` outcomes. `RotationsFinish` therefore fails.
This is a **contract mismatch**, not a claim that cancellation is unsafe.

Rust: `rotation_cex_cancelled_outcome_reproduces` drops context after the
initial pending tick, ticks twice, and observes stable `cancelled` with no
external calls. The isolated `CancelledFinishes` diagnostic excludes
unrelated infinite waits; atomic start is a diagnostic control only.

### R3 — busy `pending` has no overall timeout

A live agent that stays busy leaves its row in `pending` indefinitely.
The handoff timeout starts only after the request is sent; fair daemon
ticks and advancing time do not force the agent to become idle. This also
applies to indefinitely blocked interactive pre-request checks.

Rust: `rotation_cex_busy_pending_reproduces` ticks a managed busy Codex
source beyond twice the configured handoff timeout. It remains `pending`
without sending, killing or spawning.

### R4 — interactive `handoff_ready` can wait forever for capacity

A valid handoff can reach `handoff_ready` and then hit provider/machine
backpressure. That state has no overall timeout; handoff and link deadlines
do not terminate this wait. The liveness contract needs an environmental
assumption or an explicitly approved timeout policy.

Rust: `rotation_cex_interactive_spawn_block_reproduces` sends the request,
writes a valid row-specific Claude handoff and advances the agent turn.
Machine pressure blocks spawning. Ticks beyond both configured deadlines
still leave `handoff_ready`, and no successor is opened.

### R5 — OpenCode's ready-but-blocked request bypasses timeout failure

In `requested`, an advanced idle turn enters `verify_and_respawn` even
after the handoff timeout. With a clean worktree and committed task log,
`check_spawn_health` returning `MachineBusy` returns `Ok(())` before any
timeout fallback, kill or state transition. A permanently blocked ready
request can therefore remain `requested` forever.

Rust: `rotation_cex_opencode_spawn_block_reproduces` provides a clean,
committed handoff and persistent machine pressure, then ticks beyond twice
the deadline. The row remains `requested`, the source stays live and no
external calls occur.

### Passing defenses and mutation sensitivity

- `NeverKillInteractive` abstracts both forbidden destructive operations
  (kill/interrupt). The interactive path has neither; the mutation
  destructively retires an interactive source before spawning.
- `SuccessorAfterHandoff` records row-specific validation before opening.
  Interactive validation means `is_handoff_ready`; OpenCode uses the
  existing committed-task-log protocol instead. The mutation skips only
  interactive validation and is detected even with a missing/wrong-ID file.
- `NoOrphanAfterCrash` checks at most one external successor per row;
  `CrashRecoveryCompletes` separately checks that an interrupted operation
  resumes/fails rather than waiting forever. The mutation returns an
  interrupted interactive spawn to `handoff_ready` and opens a second
  successor. Production recovery instead adopts the labeled terminal or
  stops for attention. This is not a guarantee that every successor is
  linked or automatically cleaned up.
- Atomic-start, stable-environment controls pass all five requested
  properties. Removing the busy guard (`StartMode = "unchecked"`) detects
  duplicate rotation rows; removing the link timeout detects an indefinite
  `awaiting_link`. These controls isolate sensitivity from R1–R5, and are
  **not** a corrected production protocol.

The five real counterexamples were first run with assertions of the desired
guarantees: **5 failed**. Their final assertions preserve today's behavior:
**5 pass**. Synthetic mutation traces are not claimed as real production
counterexamples. No `src/`, dependencies, release metadata or other task's
models/tests were changed.

Windows gates: `cargo fmt --check` and
`cargo clippy --all-targets -- -D warnings` passed;
`cargo test --offline --no-fail-fast` passed **1,382 tests**, with the one
pre-existing ignored fixture unchanged. All 48 rotation tests passed.
Existing LF endings were preserved. WSL was not run in this lane.
