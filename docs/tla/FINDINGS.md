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

## 0.10.2: OS file lock

Task 2 models the approved Task 1 algorithm, not the retired directory
protocol above. No Rust code or other task's model/test is changed here.
`BranchesLock.tla` remains unchanged as the historical F1/F2/F3 record.

### Checks and bounds

Tool: **TLC 2026.12.06.053005, revision ee917f6**, Temurin **21.0.13.1**,
Windows 11, the same jar/hash identified above. One worker, seed 1,
fingerprint polynomial 0. Three one-shot writers, at most one crash per
writer, one external lock-file replacement (identity 0 -> 1), at most
three writes. Non-crash actions have per-action weak fairness; permanent
pauses and infinite external replacement loops are not progress assumptions.
Pauses of arbitrary finite duration are represented by stuttering.

The [README recipe](README.md#0102-os-file-lock) creates separate override
configs/logs and asserts exit status and the named diagnostic. Properties
were written in the default config first; running it before the model
existed failed with TLC exit 150 (missing module). Both implemented controls
then passed; mutations verify that passing properties detect removed defenses.

| Configuration / check | Result | Generated | Distinct visited | Depth / trace states |
| --- | --- | ---: | ---: | --- |
| `TIMEOUTS = TRUE`: `TypeOK`, `Mutex`, `NoLostUpdate`, `WaitingWritersFinish` | pass, exit 0 | 46,261 | 15,840 | depth 23 |
| `TIMEOUTS = FALSE`: same checks plus `CrashFreesLock` | pass, exit 0 | 28,067 | 10,336 | depth 23 |
| `MUT_NO_IDENTITY_CHECK`: `Mutex` | detected, exit 12 | 8,468 | 2,975 | 10 trace states |
| `MUT_NO_CRASH_RELEASE`, `TIMEOUTS = FALSE`: `CrashFreesLock` | detected, exit 13 | 18,975 | 6,511 | 12 states + stuttering; depth 23 |

Counts include Init. Passing runs exhausted their queues and completed all
temporal branches. The safety trace is one-worker breadth-first; liveness
witnesses need not be shortest and may vary with temporal-check timing.
Complete logs/configs are under
`tempfile.gettempdir()/opencode/branches-file-lock` on the run host.

The identity mutant opens file 0, replaces the path with file 1, locks and
accepts file 0 without checking identity, then lets a second writer lock
and accept file 1. Both are in CS: `Mutex` intentionally counts writers
across *all* identities. The control instead releases the stale handle and
reopens the path before entering CS.

The crash mutant leaves a kernel lock held by a crashed writer. A live
opened waiter then stutters forever: its `TryLock` is disabled, not unfairly
skipped. Timeouts are disabled so giving up cannot hide the failure.
`holderCrashed` records actual holder crashes; `CrashFreesLock` requires each
surviving waiter thereafter to reach CS or finish. A waiter may itself
crash; if every waiter crashes there is no remaining live progress promise.
This does not assume that crashes eventually occur.

### F1, F2 and F3 disposition

The approved OS file-lock protocol closes the three directory-lock defects:

- **F1 closed:** there is no TTL or stale reclaim. A paused holder keeps
  its kernel lock; another writer cannot enter and invalidate its snapshot.
- **F2 closed:** the lock file is never deleted or renamed by agm. There
  is no owner-publication or reclaim-rename gap. On Unix, identity checking
  rejects a file opened before an allowed external replacement.
- **F3 closed structurally:** there is no directory-owner publication to
  fail with `NotFound`, and acquisition recreates the parent on each retry.
  TLC abstracts successful opens and identity retry; it does **not** verify
  real filesystem errors or the Rust parent-recreation implementation.

These are bounded protocol results, not an unbounded proof or independent
verification of the platform's kernel locking semantics. Deleting/replacing
a lock file while held remains **unsupported**: Windows share mode blocks
it, while Unix cannot prevent an external unlink. `Replace` is present in
the model only while no kernel lock is held. The finite replacement bound
excludes adversarial endless replacements that weak fairness cannot cure.

Accepted deployment residuals:

- WSL and native Windows locks on `/mnt/*` **do not interlock**. Do not use
  both to update the same BRANCHES.md concurrently.
- agm 0.9 / 0.10.1 directory locks **do not interlock** with 0.10.2 file
  locks. **Stop every agm before installing**, including daemon, TUI,
  board and every `agm mcp`.

Windows gates passed: `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, and
`cargo test --offline --no-fail-fast`: **1,391 passed**, zero failed,
one pre-existing ignored fixture. No Rust tests added or removed: this
task adds four protocol-property checks and two mutation sensitivity checks.
Existing LF endings are preserved. WSL gates were not run in this lane.

## Managed rotation

Historical **0.10.2** diagnosis. The checked-in model now represents 0.10.3;
the fixes, updated contract and current commands/results are recorded below.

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

## Workflow lifecycle

Historical **0.10.2** diagnosis. The 0.10.3 re-check below supersedes the
old characterization assertions and diagnostic configurations.

Task 3, 2026-12-08. **No `src/` changes; CEO decision required before fixes.**
The literal plan properties expose three policy/contract mismatches and
one crash-recovery defect, not newly fixed bugs. The model uses Rust's `ready`
for the plan's `done`; no Rust workflow transition produces `failed`.
`needs_attention` is deliberately kept distinct from terminal and `paused`.

### Bounds and checks

Tool: Temurin 21.0.13.1 on Windows 11; **TLC 2026.12.06.053005,
revision ee917f6**, the same jar/hash documented above. One worker,
fingerprint polynomial 0, seed 1. One run, three stage roles, review cap 2,
one explicit resume, one crash at any action boundary, logical HEAD 0..2.
The source mapping, abstractions and executable isolated configurations are
in [README.md](README.md#workflow-lifecycle).

The full unmutated graph generated **47,356 states**, with **29,946 distinct
states**, depth **66**. `TypeOK`, `TerminalAbsorbing`,
`AutoResumeOnlyWhenAnswered`, `RegateOutsideAgents`, and the explicitly
weaker `RunsProgressOrAttention` all pass over that graph. A worker and a
reviewer can coexist; the spawn property counts terminals per run **and role**.
`auto_resume = off` also passes these checks (27,167 generated / 17,512 distinct,
depth 62). In the historical 0.10.2 model, `regate_after_docs = false`
disabled the conditional regate check (39,937 / 25,039, depth 63).
This no longer describes the protocol: since Task 2 of 0.10.3 the
`gate_sha` rule regates changes outside `.agents/` regardless of this knob.

| Literal property, isolated | Result | Trace states (including Init) | Distinct visited |
| --- | --- | ---: | ---: |
| `TerminalAbsorbing` | pass | full graph | 29,946 |
| `NoDoubleSpawn` | violated, L4, exit 12 | 22 | 1,972 |
| `AutoResumeOnlyWhenAnswered` | pass | full graph | 29,946 |
| `RegateAfterDocs` | violated, L1, exit 12 | 22 | 1,917 |
| `ReviewRoundsBounded` | violated, L2, exit 12 | 40 | 18,757 |
| `RunsProgress` | violated, L3, exit 13 | 9 + stuttering | 25,943 |

Safety traces are one-worker breadth-first prefixes. Temporal witnesses
need not be shortest; intermediate temporal-check timing can change the
visited count or witness without changing the result. These are bounded
checks, not a proof for multiple daemons, unreliable host discovery,
unbounded retries/crashes, or changing HEAD during a gate.

### L1 — docs-only HEAD movement can reach ready without a gate at that HEAD

Trace: queue → spawn/adopt worker → report → gate pass at HEAD 0 →
spawn/adopt reviewer → PASS → spawn/adopt docs → docs report and commit
HEAD 1, with no changes outside `.agents/` → `ready`. The last gate remains
at HEAD 0. The source is `finish_docs` calling `head_moved`, whose
`.agents/`-only exemption returns false even when HEAD differs.
`finalize_ready` then overwrites `TaskRun.head_sha` with HEAD 1, so checking
that DB field alone would falsely suggest a gate ran at HEAD 1.

Rust: `lifecycle_cex_agents_only_docs_skip_regate_reproduces`. It first
failed expecting `gate_checking` (actual `ready`); it now records `ready`,
the changed stored HEAD, and exactly one gate execution. Existing
`docs_commit_regates_then_ready` covers the neighboring code-changing case.
Disposition: decide whether the strict per-HEAD promise should include
`.agents/` changes, or document the existing exemption.

### L2 — explicit resume can exceed max_review_rounds

Trace: worker/report/gate/reviewer FAIL → rounds 1, feedback to worker →
gate/reviewer FAIL → rounds 2, `needs_attention`, paused-from `queued` →
user resume → worker/report/gate/reviewer FAIL → rounds **3**,
`needs_attention`. `resume` neither resets the counter nor forbids a
review-cap override. `review_fail` increments first, then checks `>= cap`.
The current cap stops automatic continuation, not the lifetime counter.

Rust: `lifecycle_cex_resume_exceeds_review_cap_reproduces`. It first failed
expecting 2 (actual 3); it now asserts the cap boundary, explicit resume,
and the third failure's counter/state. Without user resume the bound holds.
Disposition: decide whether manual override is allowed, resets the budget,
or must preserve the literal `review_rounds <= max_review_rounds` invariant.

### L3 — needs_attention is a durable nonterminal stop

An unanswered stage times out into `needs_attention`. It is neither
`ready`/`cancelled` nor `paused`; `advance` has no automatic transition for
it. The liveness witness ends there and stutters forever, satisfying weak
fairness of Tick after the finite crash budget has been spent. No crash loop
or unfair suppression of an enabled Tick is needed. User cancel/resume is
possible but is not an assumed-fair external event.

Rust: `lifecycle_cex_attention_does_not_progress_reproduces`. It first failed
expecting `ready` after restarts/ticks (actual `needs_attention`); it now
asserts the persistent stop. `RunsProgressOrAttention` passes separately:
it permits both kinds of user-decision stop without pretending the literal
`RunsProgress` passed. Disposition: likely a liveness-contract clarification,
not permission to auto-resume `needs_attention`.

### L4 — crash after saving a stage transition forgets reviewer retirement

Shortest trace: worker/report/gate PASS → reviewer `r2` → reviewer PASS
with code-changing HEAD → `regate_review` saves `gate_checking` →
**crash before `retire_stage`** → restarted gate passes → prepare `r3` →
spawn `r3`. Both `r2` and `r3` remain live. Spawn-name adoption protects
against duplicating the *same* spawn identity, but the new review has a
different sequence/name. The old `stage_terminal` is overwritten on adoption.
`review_fail` has the same save-before-retire boundary.

The model separates the durable transition and volatile retirement
continuation instead of assuming them atomic. Host terminal identities
include their spawn sequence; adopting any terminal with the same role
would incorrectly hide this counterexample.

Rust: `lifecycle_cex_crash_before_reviewer_retirement_reproduces` reconstructs
the exact durable post-`regate_review` snapshot, restarts `Engine`, and passes
the new gate. It first failed expecting the old reviewer to be `finished`
(actual `live`). It now asserts that both reviewer rows are live and no
kill of the old reviewer was requested. The snapshot uses the existing
Store API, not a new production crash hook.
Disposition: CEO approval is required for durable retirement/reconciliation;
the normal spawn/adoption crash tests do not cover this boundary.

### Mutations and sensitivity

Each override is generated into its own scratch `.cfg`; no production
Rust code is mutated. The README recipe checks property names as well as
exit codes, so a parser failure cannot be mistaken for detection.

| Mutation | Check | Exit | Trace states | Distinct visited |
| --- | --- | ---: | ---: | ---: |
| `terminal_escape`: tick a terminal run back to queued | `TerminalAbsorbing` | 12 | 3 | 9 |
| `double_spawn`: skip host adoption after crash | `NoDoubleSpawn` | 12 | 7 | 31 |
| `unanswered`: resume without an answer | `AutoResumeOnlyWhenAnswered` | 12 | 8 | 43 |
| `skip_regate`: finalize code-changing docs directly | `RegateOutsideAgents` | 12 | 22 | 1,919 |
| `round_cap`: ignore the review stop | `ReviewRoundsBounded` | 12 | 39 | 19,882 |
| `stall`: leave a spawn intent unserviced forever | `RunsProgressOrAttention` | 13 | 3 + stuttering | 8 |

For non-vacuity against the *literal* failing safety properties:

- `OutsideDocsOnly` diagnostic constraint: unmutated `RegateAfterDocs`
  **passes**, 42,022 generated / 26,062 distinct, depth 66. `skip_regate`
  **fails the same literal property**, 22 states / 1,892 distinct visited.
- `NoManualResume` diagnostic constraint: unmutated `ReviewRoundsBounded`
  **passes**, 12,614 / 7,669, depth 53. `round_cap` **fails**, 39 states /
  7,135 distinct visited, without a manual override.
- `NoRetirementCrash` action constraint: unmutated `NoDoubleSpawn`
  **passes**, 28,259 / 15,326, depth 66. `double_spawn` **fails**, 7 states /
  31 distinct visited. The mutation duplicates a worker after a crash
  between external spawn and DB adoption, not L4's lost retirement.
- The progress mutant stays in `spawning`, violating even the separately
  passing attention-permitting property. This is distinct from L3's
  deliberate user-decision stop. The same mutation is also checked against
  literal `RunsProgress`, which TLC reports violated with exit 13.

These diagnostic constraints do not apply to the base graph and do not
dismiss L1/L2/L4. Synthetic mutation witnesses are not findings in today's
Rust; only unmutated L1–L4 require the new characterization tests.

### Verification

Four Rust tests were added, none removed. All four were observed failing
the desired property before being flipped to characterize current behavior.
The existing workflow API, fakes and fixtures were reused; no runtime code,
dependency, release, lock or rotation-task files were changed.
TLC configs, full logs and state directories are under
`tempfile.gettempdir()/opencode/workflow-lifecycle` on the run host.

Windows gates passed: `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, and
`cargo test --offline --no-fail-fast` (**1,381 passed**, zero failed, one
pre-existing ignored fixture). Workflow test count is 119 → 123.
WSL gates were not run in this lane.

## 0.10.3: fixes re-checked

Task 7, 2026-12-09. The models now describe the merged Tasks 1–6 protocol;
no production Rust, dependencies, schema or release metadata changed here.
The old 0.10.2 traces above remain historical evidence, not current results.

### Contracts, bounds and environment

- L1: `gated` represents durable `gate_sha`, never the receipt's `head_sha`.
  A ready receipt records current HEAD and requires a gate at HEAD or an
  `.agents/`-only diff **since the last gate**. Changes outside `.agents/`
  accumulate across commits until a gate passes, irrespective of
  `regate_after_docs`. This knob no longer makes the check vacuous.
- L2: the cap is `MaxReviewRounds + extra`; only user `ResumeExtra` grants
  extra at a review-cap stop. Ordinary resume of other stops is unchanged.
- L3: `RunsProgressOrAttention` is the approved liveness contract.
  `needs_attention` is a durable user stop, not a promise of automatic progress.
- L4: `retiring` is the durable `retire_pending` outbox, saved in the same
  action as the stage transition and drained before advancing after restart.
  The host/DB boundary remains split; no crash-excluding constraint is used.
- R1: start checks/inserts atomically. R2: `cancelled` is a finishing outcome.
  R3: a busy pending row gets one warning without sending/killing/spawning.
  R4/R5: machine-blocked successor spawns reach `needs_attention` at the
  spawn-wait deadline, leaving the source untouched.
- Environment assumptions, explicitly under weak fairness: **a busy agent
  eventually becomes idle** (`AgentIdle`), and **a provider block is
  eventually lifted** (`ProviderUnblock`). Quota windows reset at `resets_at`;
  a budget block is lifted by the user. An idle interactive pending row can
  wait indefinitely while `successor_blocked` holds; it has no spawn-wait
  deadline, by design. Provider prechecks at `handoff_ready` can wait too.
  Provider and machine pressure are separate variables; machine pressure
  needs no eventual-unblock assumption because its waits have deadlines.

Bounds: one workflow run, review cap 2 plus one explicit extra grant, HEAD
0..2, one crash; one rotation source across OpenCode/Claude/Codex, two
one-shot rows, deadline 2, one crash. Rotation permits one busy episode and
one provider-block episode per behavior, with arbitrary finite duration;
this excludes adversarial endless reblocking that per-action weak fairness
alone cannot cure. These are bounded protocol checks, not an unbounded proof.
Workflow retirement models successful OpenCode retirement; manual interactive
retirement, legacy NULL gate metadata and Git/DB/host errors remain covered
by Rust regressions rather than additional model state.

Tool: Temurin 21.0.13.1, Windows, TLC **2026.12.06.053005 (ee917f6)**,
same jar/hash as above. One worker, seed 1, fingerprint polynomial 0.
The [README recipe](README.md#isolated-checks-and-mutations) asserts exact
property diagnostics and exit codes. All configs, logs and TLC state files
are outside the repo at `%LOCALAPPDATA%/Temp/opencode/agm-task7`.

### Red → green and sensitivity

The corrected default contracts were written first and checked against the
old models: workflow failed `NoDoubleSpawn` (exit 12, 3,145 generated /
1,972 distinct); atomic rotation still failed `RotationsFinish` (exit 13,
48,224 / 11,284). After updating the protocols, workflow passes all default
invariants and `RunsProgressOrAttention`: **26,271 generated / 14,276 distinct,
depth 66**, queue exhausted. `AutoResume = "off"` also passes all checks
(15,728 / 8,718, depth 62); `RegateDocs = FALSE` passes with the identical
default graph (26,271 / 14,276, depth 66), non-vacuously.

Rotation passes all six default invariants (`NeverKillInteractive`,
`OneRotationPerTerminal`, `SuccessorAfterHandoff`, `NoOrphanAfterCrash`,
`BusyPendingWarns`, `SpawnTimeoutKeepsSource`) and all six temporal
properties (`CrashRecoveryCompletes`, `RotationsFinish`, `CancelledFinishes`,
`PendingAdvances`, `InteractiveReadyAdvances`, `OpenCodeRequestAdvances`):
**4,224,318 generated / 721,344 distinct, depth 39**, queue exhausted.
TLC completed all 12 temporal branches (8,656,128 product states), exit 0.
The one-worker full run took 21 minutes 15 seconds.

Every mutation below was checked independently against a property that
passes in its unmutated default model. Counts include Init and use the
final TLC summary, not an intermediate progress line. Safety witnesses are
breadth-first; temporal witnesses/counts can vary with checking timing.

| Finding | Fixed rule / passing property | Mutation restoring the defect | Exit | Generated / distinct visited |
| --- | --- | --- | ---: | ---: |
| L1 | gated HEAD or `.agents/`-only diff / `RegateOutsideAgents` | `skip_regate` | 12 | 2,694 / 1,561 |
| L2 | user-only extra grant / `ReviewRoundsBounded` | `resume_cap` (ordinary resume bypasses grant) | 12 | 19,450 / 10,500 |
| L2 | cap stop / `ReviewRoundsBounded` | `round_cap` | 12 | 19,473 / 10,716 |
| L3 | attention is a user stop / `RunsProgressOrAttention` | `attention_not_stop` | 13 | 26,271 / 14,276 |
| L4 | durable retirement / `NoDoubleSpawn` | `volatile_retire` (crash loses outbox) | 12 | 3,145 / 1,972 |
| R1 | atomic start / `OneRotationPerTerminal` | `StartMode = "current"` | 12 | 2,085 / 713 |
| R2 | cancellation finishes / `CancelledFinishes` | `exclude_cancelled` | 13 | 59,172 / 14,518 |
| R3 | one warning / `BusyPendingWarns` | `no_warning` | 12 | 4,341 / 1,477 |
| R3 | eventual idle / `RotationsFinish` | `no_idle_fairness` | 13 | 63,948 / 15,539 |
| R4 | interactive spawn deadline / `InteractiveReadyAdvances` | `no_interactive_deadline` | 13 | 1,670,510 / 311,729 |
| R5 | OpenCode spawn deadline / `OpenCodeRequestAdvances` | `no_opencode_deadline` | 13 | 1,075,882 / 212,104 |
| Provider backpressure | eventual provider unblock / `RotationsFinish` | `no_provider_fairness` | 13 | 51,333 / 12,825 |

The provider fairness mutation specifically allows a provider block to
persist forever with fair ticks and clock. TLC reports **`RotationsFinish`
violated**, recording the environmental dependency rather than adding an
unapproved code deadline.

Existing defenses were also re-checked for mutation sensitivity:

| Mutation | Property violated | Exit | Generated / distinct visited |
| --- | --- | ---: | ---: |
| workflow `terminal_escape` | `TerminalAbsorbing` | 12 | 11 / 9 |
| workflow `double_spawn` | `NoDoubleSpawn` | 12 | 37 / 31 |
| workflow `unanswered` | `AutoResumeOnlyWhenAnswered` | 12 | 59 / 43 |
| workflow `stall` | `RunsProgressOrAttention` | 13 | 11 / 8 |
| rotation `MUT_KILL_INTERACTIVE` | `NeverKillInteractive` | 12 | 14,779 / 4,377 |
| rotation `MUT_SKIP_HANDOFF` | `SuccessorAfterHandoff` | 12 | 14,590 / 4,429 |
| rotation `MUT_REOPEN_ON_RECOVERY` | `NoOrphanAfterCrash` | 12 | 195,739 / 41,627 |
| rotation `MUT_NO_LINK_TIMEOUT` | `RotationsFinish` | 13 | 1,253,128 / 244,093 |

### Rust regressions and gates

- Renamed `lifecycle_cex_attention_does_not_progress_reproduces` to
  `attention_is_a_user_stop_with_inbox_item`; added assertions that exactly
  one workflow `needs_attention` inbox item names the task after repeated
  restarts/ticks.
- Renamed `rotation_cex_cancelled_outcome_reproduces` to
  `cancelled_is_a_terminal_outcome`; stable cancellation makes no external calls.
- These contract-only regressions already pass against the fixed runtime;
  the red checks above are at the model seam, not invented runtime defects.
  No `#[test]` was removed or ignored: workflow **131**, rotation **54**.
- Windows gates passed: `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`,
  `cargo test --offline --no-fail-fast`: **1,410 passed**, zero failed,
  one pre-existing ignored fixture. Existing LF endings are preserved.
  WSL gates were not run in this lane.

## 0.11.3: provider-wait deadline

Task 4, 2026-12-09. `ManagedRotation.tla` extends the rotation model with
`ProviderDeadline`, per-row provider-wait age `pwait`, and the historical
`providerTimedOut` flag. The default remains FALSE, matching
`[policy].provider_wait_max_min = 0`. The enabled configuration removes
`ProviderUnblock` fairness, not clock, per-row Tick or eventual-idle fairness.
An idle interactive pending row or a handoff-ready row can then stop at
`needs_attention` when provider wait reaches the abstract deadline.
The stop leaves the source untouched and opens no successor, checked by
`ProviderTimeoutKeepsSource` in both configurations.

The deadline removes the eventual-provider-unblock assumption **only when
enabled**. With it disabled, the isolated `no_provider_fairness` mutation
still violates `RotationsFinish` (exit 13); this is expected, not a fixed
default-policy guarantee. `Deadline = 2` abstracts being past the runtime's
strict `>` threshold, not a change to that boundary. Provider unblock before
the tick still takes the ordinary path, even if the wait age is expired.
The existing finite-episode/crash bounds and other model exclusions remain;
workflow provider waits are not added to `WorkflowLifecycle.tla` in this task.

### Red → green

The deadline model was written first and checked against the pre-deadline
actions: with `ProviderDeadline = TRUE` and `Mutation = "no_provider_fairness"`,
`RotationsFinish` was violated (exit 13, 107,663 generated / 25,495 distinct
visited, depth 11). Adding the `Pending` and `BeginInteractive` timeout
branches made the enabled configuration pass.

`ProviderWaitClearedOutsideWaits` guards the state-change reset rule:
provider-wait age must be zero outside `pending` and `handoff_ready`.
Before clearing `pwait` in the two direct machine-timeout updates, TLC found
a 13-state counterexample (exit 12; 211,746 generated / 46,227 distinct
visited): a provider-blocked handoff-ready row ages, unblocks, then reaches
`needs_attention` under machine pressure with stale `pwait = 1`. The
regression invariant is checked in both configurations.

### Results

Tool: Temurin **21.0.13.1**, Windows 11, TLC
**2026.12.06.053005 (revision ee917f6)**, the same SHA-256 identified above.
One worker per check, seed 1, fingerprint polynomial 0, `-difftrace`; no
state or action constraints. Logs and state directories are outside the
repository under `%LOCALAPPDATA%/Temp/opencode/agm-0113-d`.

| Configuration / check | Result | Generated / distinct visited | Depth |
| --- | --- | ---: | ---: |
| `ManagedRotation.cfg`, deadline FALSE, all eight invariants and six temporal properties | pass, exit 0 | 4,827,326 / 847,296 | 39 |
| `ManagedRotationProviderDeadline.cfg`, deadline TRUE, no provider fairness, same checks | pass, exit 0 | 5,096,326 / 896,688 | 39 |
| Deadline FALSE, `no_provider_fairness`, isolated `RotationsFinish` | expected violation, exit 13 | 815,279 / 171,360 | 17 |

Both passing runs exhausted their queues and completed all 12 temporal
branches (10,167,552 and 10,760,256 product states respectively), including
`RotationsFinish`, `PendingAdvances` and `InteractiveReadyAdvances`.
The default state count remains in the same order as 0.10.3's 721,344
distinct states; the new clock adds distinctions even with the deadline off.
The expected counterexample leaves 39,176 states queued; temporal witness
selection and early-check counts can vary with TLC timing.

Independent re-run (CEO, 2026-12-10, `-workers 1 -seed 1 -fp 0`, no
`-difftrace`): both passing configurations reproduced the counts above
exactly. The isolated `RotationsFinish` check again failed with exit 13,
this time after 49,822 generated / 13,079 distinct states at depth 10,
which shows that only the exit code of the expected violation is stable.

Windows gates passed after the final model edits: `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, and
`cargo test --offline --no-fail-fast` (**1,515 passed**, zero failed, one
pre-existing ignored fixture; 62 test-result groups). No Rust tests were
added, removed or changed. Existing LF endings are preserved.
WSL gates were not run in this lane.
