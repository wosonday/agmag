# TLA+ models

- `BranchesLock.tla`: retired 0.10.1 BRANCHES.md directory-lock diagnosis,
  unchanged as the record of F1, F2 and F3.
- `BranchesFileLock.tla`: 0.10.2 OS file-lock safety, crash release and
  mutation checks ([mapping and commands](#0102-os-file-lock)).
- `ManagedRotation.tla`: managed rotation, crash recovery and mutation checks
  (see [Managed rotation](#managed-rotation)).
- `WorkflowLifecycle.tla`: workflow lifecycle, restart and policy checks
  ([mapping and commands](#workflow-lifecycle)).

## BRANCHES.md lock model

`BranchesLock.tla` is a bounded model of the retired directory-based
`src/branches.rs::acquire_lock_with` and `do_update`. It diagnoses that lock;
it does not propose or implement a fix. Results: [FINDINGS.md](FINDINGS.md).

## Run TLC

Java 21 and `tla2tools.jar` are development tools, not Cargo dependencies.
Download the v1.8.0 release asset **outside this repository** and set
`TLA2TOOLS` to its absolute path:

```bash
curl -fL https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar \
  -o "$LOCALAPPDATA/tla/tla2tools.jar"
export TLA2TOOLS="$LOCALAPPDATA/tla/tla2tools.jar"
cd docs/tla
java -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -workers 4 \
  -config BranchesLock.cfg BranchesLock.tla
```

Create the destination directory first. The default run intentionally fails a
safety invariant; that is a successful reproduction, not a passing proof.
To avoid generated files in the repository, add `-noGenerateSpecTE` and
`-metadir <absolute-directory-outside-repo>`. Use one worker for shortest,
repeatable breadth-first traces. Process names in equivalent traces may vary.

The release URL used on 2026-12-08 served a jar identifying itself as
`2026.12.06.053005 (rev: ee917f6)`, not a v1.8.0 build. The preinstalled jar
had identical bytes. See FINDINGS for the exact hash; do not mistake the URL
or filename for verification of the binary's version.

## Separate checks and mutations

Run from `docs/tla` with `TLA2TOOLS` set. This Python/standard-library recipe
creates configurations, state directories and complete logs under the approved
temporary directory, never modifies the checked-in model, and checks TLC's
exit status. Safety counterexamples exit 12, liveness counterexamples exit 13,
and complete passing checks exit 0.

```python
import os
from pathlib import Path
import subprocess
import tempfile

scratch = Path(tempfile.gettempdir()) / "opencode/branches-lock-review1"
scratch.mkdir(parents=True, exist_ok=True)
base = Path("BranchesLock.cfg").read_text()
checks = [
    ("mutex", "MutexWhileFresh", None, False, False, 12),
    ("lost", "NoLostUpdate", None, False, False, 12),
    ("slow", "NoLostUpdate", None, False, True, 12),
    ("recheck", "RecheckKeepsFresh", "MUT_NO_RECHECK", False, False, 12),
    ("token", "DropKeepsForeign", "MUT_NO_TOKEN", False, False, 12),
    ("error", "NoWriterError", None, False, False, 12),
    ("live", "RecheckKeepsFresh DropKeepsForeign", None, True, False, 13),
    ("live-error", "RecheckKeepsFresh DropKeepsForeign", None, True, False, 0),
]
for name, invariants, mutation, live, slow, expected in checks:
    cfg = base.replace("MutexWhileFresh NoLostUpdate", invariants)
    if not live:
        cfg = cfg.replace("PROPERTY WaitingWritersFinish", "")
    elif name == "live-error":
        cfg = cfg.replace("PROPERTY WaitingWritersFinish",
                          "PROPERTY WaitingWritersFinishOrError")
    if mutation:
        cfg = cfg.replace(f"{mutation} = FALSE", f"{mutation} = TRUE")
    if slow:
        cfg += "\nCONSTRAINT MutexWhileFresh\n"
    config = scratch / f"{name}.cfg"
    config.write_text(cfg)
    result = subprocess.run([
        "java", "-Xmx2g", "-XX:+UseParallelGC", "-cp", os.environ["TLA2TOOLS"],
        "tlc2.TLC", "-workers", "1", "-noGenerateSpecTE", "-difftrace",
        "-metadir", str(scratch / f"{name}-states"),
        "-config", str(config), "BranchesLock.tla",
    ], capture_output=True, text=True)
    (scratch / f"{name}.log").write_text(result.stdout + result.stderr)
    assert result.returncode == expected, (name, result.returncode)
    print(name, result.returncode)
```

`MUT_NO_RECHECK` discards even a freshly renamed lock. `MUT_NO_TOKEN`
unconditionally removes the directory on Drop. The two historical monitors
`RecheckKeepsFresh` and `DropKeepsForeign` detect those specific mistakes;
they pass on the unmutated model. Checking only the already-failing base
invariants would not establish mutation sensitivity.

The `live` run disables the known-broken invariants to check the requested
liveness property, which fails on an owner-write error (F3). `live-error`
separately checks the weaker property allowing error exits; `error` uses
`NoWriterError` to obtain the shortest error-exit prefix. The `slow` run restricts exploration to states
satisfying `MutexWhileFresh`, isolating lost updates with an expired holder.
This restriction is diagnostic, not a safety assumption for the base model.

## Mapping and limits

- `h`, `w1`, `w2` each attempt one acquisition and one update. All calls start
  at time zero. `Tick` is 30 seconds: `Stale = 2`, `Timeout = 1`, `MaxTime = 3`.
  Only the ordering and threshold comparisons matter, not wall-clock speed.
  `Wait` uses global `now >= Timeout`, not a per-process start time: after
  `Restore` or `RestoreCheck`, a writer cannot retry once `now >= 1`.
  This follows from starting every call at time zero.
- `Create` atomically creates an ownerless directory; `Owner` later publishes
  its unique token. The directory/owner's newest mtime is represented by one
  timestamp. A process, including `h`, can pause between any actions.
  If the directory is absent when `Owner` writes, acquisition returns
  `Err(NotFound)`, modeled as terminal `pc = "error"`, not normal `"done"`.
- `Age`, `Rename`, `Recheck`, `RestoreCheck` and `Restore` are separate actions.
  Rename carries owner and mtime; a missing source retries creation. A failed
  restore leaves `gone` behind. Restore represents both Windows failure and
  POSIX replacement of a newly created empty destination.
- `Read` saves a logical file version. `Write` increments it and remembers
  whether a different version had already committed. There are at most three
  writes. `entered` is the instant the guard is returned, not the directory's age.
- Weak fairness applies to each process/action instance and to Tick. At the
  time bound, time stutters, but retries and timeout actions remain enabled.
  `WaitingWritersFinish` requires each waiting writer eventually to enter the
  critical section or time out; normal `"done"` is not an acceptance state.
  `WaitingWritersFinishOrError` separately allows an acquisition error.
  Neither property promises that every writer acquires.
- Drop's token comparison/removal is one modeled action. Actual filesystem
  reads/removes are separate operations: this model does **not** prove the
  absence of further Drop TOCTOU races. After a failed owner write, actual
  `remove_dir_all(dir)` also runs without checking ownership: another writer
  can create a replacement between the failed write and cleanup, and cleanup
  can delete that replacement. This interleaving is not modeled.
  Arbitrary I/O failures, crashes, clock
  rollback, unbounded retries/updates and filesystem timestamp granularity
  are outside this bounded check. A passing bounded liveness check is not an
  unbounded filesystem correctness proof.

## Rust reproductions

```bash
cargo test --offline --test branches_test lock_cex_
```

The tests use real temporary directories and the existing create/rename hooks.
The F1/F2/F3 tests first failed assertions of the desired safety properties, then were
flipped to preserve today's faulty behavior, as Task 5 requires. Change those
assertions when a separately approved lock fix lands. No production lock code
is changed here.

## 0.10.2 OS file lock

`BranchesFileLock.tla` models the Task 1 algorithm, independently of its
implementation. Three one-shot writers move through idle, waiting, opened,
locked, cs, done, crashed or timeout. `Open` captures `pathFile` in
`heldFile[p]`; atomic `TryLock` excludes other handles to that same identity.
`locks` retains all kernel holders (including different identities in the
identity-check mutation); `holder` is one representative, not the mutex
oracle. `IdentityCheck` drops a stale handle and retries before entering CS.
`Read` captures the content version, `Write` checks it against the latest
version and increments it, and `Release` unlocks without deleting the file.
`Crash` may occur at any nonterminal step and releases even a pre-check lock.

There is no clock, TTL or stale reclaim. A pause is arbitrary stuttering;
weak fairness of each non-crash action rules out permanent suspension.
Crashes are not assumed fair. Each writer can crash once and never restarts.
Timeouts nondeterministically permit an acquisition to give up, rather than
modeling seconds. `WaitingWritersFinish` requires completion, crash or timeout,
not merely a transient CS visit.

`Replace` is always part of `Next`, but is enabled only with no kernel lock.
One replacement, identity 0 -> 1, represents the open/replace/lock race;
it preserves BRANCHES.md content because only the lock file is replaced.
This finite replacement bound also excludes an infinite external replacement
loop that could defeat weak-fair acquisition. Replacing/deleting a held file
is unsupported: Windows rejects it; Unix cannot prevent an external unlink.
The Unix identity check does not make that unsupported operation safe.

`Mutex` counts every CS writer, irrespective of inode. `NoLostUpdate`
records a stale read at any write. `CrashFreesLock`, checked with
`TIMEOUTS = FALSE`, requires every surviving waiter after a holder crash to
reach CS or finish; a waiter that itself crashes is excused. Thus if any
waiter stays live, some waiter eventually enters CS. `holderCrashed` records
an actual crash while locked, so the property is not an implication whose
antecedent disappears when the kernel releases the lock.

These are bounded protocol checks, not verification of OS syscall semantics,
I/O error handling, repeated updates, unbounded replacements or cross-OS locks.
The existing directory model and its historical results remain unchanged.

### Reproduce checks and mutations

Run from `docs/tla` with `TLA2TOOLS` set. This standard-library recipe writes
each override `.cfg`, state directory and full log outside the repository.
It asserts the exact violated property as well as exit status; parser errors
cannot pass as detected mutations. The unmutated controls check the same
properties first, with and without timeouts.

```python
import os
from pathlib import Path
import subprocess
import tempfile

scratch = Path(tempfile.gettempdir()) / "opencode/branches-file-lock"
scratch.mkdir(parents=True, exist_ok=True)
base = Path("BranchesFileLock.cfg").read_text()
checks = [
    ("timeouts", True, None, "TypeOK Mutex NoLostUpdate",
     "WaitingWritersFinish", 0),
    ("no-timeouts", False, None, "TypeOK Mutex NoLostUpdate",
     "WaitingWritersFinish CrashFreesLock", 0),
    ("identity-mut", True, "MUT_NO_IDENTITY_CHECK", "Mutex", "", 12),
    ("crash-mut", False, "MUT_NO_CRASH_RELEASE", "TypeOK Mutex NoLostUpdate",
     "CrashFreesLock", 13),
]
for name, timeouts, mutation, invariants, properties, expected in checks:
    cfg = base.split("INVARIANTS")[0]
    if not timeouts:
        cfg = cfg.replace("TIMEOUTS = TRUE", "TIMEOUTS = FALSE")
    if mutation:
        cfg = cfg.replace(f"{mutation} = FALSE", f"{mutation} = TRUE")
    cfg += f"INVARIANTS {invariants}\nCHECK_DEADLOCK FALSE\n"
    if properties:
        cfg += f"PROPERTIES {properties}\n"
    config = scratch / f"{name}.cfg"
    config.write_text(cfg)
    result = subprocess.run([
        "java", "-Xmx2g", "-XX:+UseParallelGC", "-cp", os.environ["TLA2TOOLS"],
        "tlc2.TLC", "-workers", "1", "-seed", "1", "-fp", "0",
        "-noGenerateSpecTE", "-difftrace",
        "-metadir", str(scratch / f"{name}-states"),
        "-config", str(config), "BranchesFileLock.tla",
    ], capture_output=True, text=True)
    text = result.stdout + result.stderr
    (scratch / f"{name}.log").write_text(text)
    assert result.returncode == expected, (name, text)
    if expected == 12:
        assert "Invariant Mutex is violated" in text, text
    elif expected == 13:
        assert "Temporal property CrashFreesLock was violated" in text, text
    else:
        assert "Model checking completed. No error has been found." in text, text
    print(name, result.returncode)
```

## Managed rotation

`ManagedRotation.tla` checks the fixed 0.10.3 `src/rotation.rs` protocol
with the optional 0.11.3 provider-wait deadline.
The default configuration keeps the deadline off and checks all safety and
liveness properties; the deadline configuration removes provider fairness.
Run it with the Java/TLC setup above:

```bash
java -Xmx2g -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -workers 1 \
  -noGenerateSpecTE -metadir "$LOCALAPPDATA/Temp/opencode/rotation-base-states" \
  -config ManagedRotation.cfg ManagedRotation.tla
java -Xmx2g -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -workers 1 \
  -noGenerateSpecTE -metadir "$LOCALAPPDATA/Temp/opencode/rotation-deadline-states" \
  -config ManagedRotationProviderDeadline.cfg ManagedRotation.tla
cargo test --offline --test rotation_test
```

### Mapping and bounds

- One source terminal, app `opencode`, `claude` (Rust `claude-code`) or
  `codex`; two rotation IDs (automatic and manual), each used once.
  `eligible` abstracts `rotatable*`, management, role/task and valid launch
  metadata. The user can open/close the source or close a successor.
- `RotationsFinish` accepts `done`, `failed`, `needs_attention` and
  `cancelled` (R2's approved contract).
- `StartMode = "atomic"` models the IMMEDIATE transaction in `start`.
  `"current"` restores the split SELECT/INSERT race (R1 mutation);
  `"unchecked"` removes the busy guard entirely.
- `Tick` is split at durable writes and external spawn calls. Interactive
  spawning persists `spawning` before `hc.run`; restart adopts the labeled
  successor or stops at `needs_attention`, never automatically reopening.
  OpenCode kills only after clean/committed task-log handoff, and a restart
  after that kill fails the row if its source is closed.
- `handoff = "ready"` abstracts `is_handoff_ready(path, rot_id)` for
  interactive apps: readable UTF-8, minimum length, exact ID and final
  marker. `wrong_id` never qualifies. OpenCode instead requires a clean
  worktree and a new commit touching `.agents/log/<task>.md`; it does **not**
  use `is_handoff_ready`. `verified`/`earlyOpen` record validation history,
  not a promise that agents cannot later edit a validated file.
- `newTurn`, idle/busy and source closure follow the requested-state
  guards. `blocked` is machine-health pressure; `providerBlocked` separately
  models `successor_blocked` / `ProviderBlocked`. An idle interactive row
  can stay `pending` (or `handoff_ready`) on provider quota/budget.
  `ProviderDeadline` models `[policy].provider_wait_max_min` (default FALSE =
  no deadline, today's behaviour): `pwait` is the provider-wait age, advanced
  by `Clock` only while an interactive row is `pending` or `handoff_ready`
  and `providerBlocked`, and cleared by any state change (`SetState`). With
  `ProviderDeadline = TRUE`, `Pending` (idle, interactive) and
  `BeginInteractive` move the row to `needs_attention` at
  `pwait >= Deadline` with `providerTimedOut = TRUE`, leaving the source
  untouched. No spawn-wait deadline applies before the machine-health check.
  Arbitrary DB/I/O errors, misclassified/reused terminal addresses, multiple
  simultaneous daemon ticks and full launch/correlation internals are outside
  this model.
- `Deadline = 2` abstracts elapsed time *past* each strict `>` timeout,
  not wall-clock duration. Pending age triggers one durable busy warning,
  not a state change. Interactive machine-pressure waits use handoff age;
  OpenCode uses requested age with handoff + spawn-wait bounds (`2 * Deadline`).
  Timeouts reach `needs_attention` without killing/interrupting the source.
  `SpawnTimeoutKeepsSource` checks the timeout action's nondestructive history;
  a later user close is still allowed.
- At most one crash prevents an unfair crash loop. DB rows and external
  terminals/files survive; volatile daemon I/O and automatic-start approval
  do not. A separately running manual caller's approval can survive.
  Recovery's observation is abstracted from the durable state and labeled
  external terminal; zero/ambiguous matches stop for attention.
- Weak fairness covers Clock, each row's Tick, `AgentIdle` and
  `ProviderUnblock`. The two environment assumptions are **a busy agent
  eventually becomes idle** and **a provider block is eventually lifted**:
  quota windows reset at `resets_at`; a budget block is lifted by the user.
  `ProviderDeadline = TRUE` removes the second assumption for interactive
  waits: `ManagedRotationProviderDeadline.cfg` checks the same properties
  with `Mutation = "no_provider_fairness"` and passes, because the deadline
  ends the wait at `needs_attention`. `ProviderTimeoutKeepsSource` checks that
  this stop never kills or interrupts the source and opens no successor.
  `ProviderWaitClearedOutsideWaits` checks that no provider-wait age survives
  into another stage, including a machine-pressure timeout after unblock.
  One busy episode and one provider-block episode are allowed per bounded
  behavior, excluding adversarial endless reblocking that weak fairness
  alone cannot cure. Machine pressure may change indefinitely; the
  spawn-wait deadlines require no eventual machine-capacity assumption.
  `StableEnvironment = TRUE` disables busy/context/provider/health changes.

### Isolated checks and mutations

Run this standard-library Python recipe from `docs/tla`. It checks **both**
models and their mutations. Each check gets a separate `.cfg`, full log
and state directory outside the repository. Exit 12 is an expected safety
counterexample; 13 is an expected liveness counterexample. Exact diagnostic
assertions reject syntax/tool errors rather than mistaking them for detection.

```python
import os
from pathlib import Path
import subprocess
scratch = Path(os.environ["LOCALAPPDATA"]) / "Temp/opencode/agm-task7"
scratch.mkdir(parents=True, exist_ok=True)
# model, name, invariant, temporal property, overrides, expected exit
checks = [
    ("WorkflowLifecycle", "workflow", "", "", {}, 0),
    ("WorkflowLifecycle", "auto-off", "", "", {"AutoResume": '"off"'}, 0),
    ("WorkflowLifecycle", "regate-off", "", "", {"RegateDocs": "FALSE"}, 0),
    ("ManagedRotation", "rotation", "", "", {}, 0),
    ("ManagedRotation", "provider-deadline", "", "",
     {"ProviderDeadline": "TRUE", "Mutation": '"no_provider_fairness"'}, 0),
]
for mutation, invariant, prop in [
    ("volatile_retire", "NoDoubleSpawn", ""),
    ("skip_regate", "RegateOutsideAgents", ""),
    ("resume_cap", "ReviewRoundsBounded", ""),
    ("round_cap", "ReviewRoundsBounded", ""),
    ("attention_not_stop", "", "RunsProgressOrAttention"),
    ("terminal_escape", "TerminalAbsorbing", ""),
    ("double_spawn", "NoDoubleSpawn", ""),
    ("unanswered", "AutoResumeOnlyWhenAnswered", ""),
    ("stall", "", "RunsProgressOrAttention"),
]:
    checks.append(("WorkflowLifecycle", mutation, invariant, prop,
                   {"Mutation": f'"{mutation}"'}, 13 if prop else 12))
for name, invariant, prop, overrides in [
    ("split-start", "OneRotationPerTerminal", "", {"StartMode": '"current"'}),
    ("exclude_cancelled", "", "CancelledFinishes", {}),
    ("no_warning", "BusyPendingWarns", "", {}),
    ("no_idle_fairness", "", "RotationsFinish", {}),
    ("no_provider_fairness", "", "RotationsFinish",
     {"ProviderDeadline": "FALSE", "Mutation": '"no_provider_fairness"'}),
    ("no_interactive_deadline", "", "InteractiveReadyAdvances", {}),
    ("no_opencode_deadline", "", "OpenCodeRequestAdvances", {}),
    ("kill", "NeverKillInteractive", "", {"MUT_KILL_INTERACTIVE": "TRUE"}),
    ("handoff", "SuccessorAfterHandoff", "", {"MUT_SKIP_HANDOFF": "TRUE"}),
    ("recovery", "NoOrphanAfterCrash", "", {"MUT_REOPEN_ON_RECOVERY": "TRUE"}),
    ("link-timeout", "", "RotationsFinish", {"MUT_NO_LINK_TIMEOUT": "TRUE"}),
]:
    if not overrides:
        overrides = {"Mutation": f'"{name}"'}
    checks.append(("ManagedRotation", name, invariant, prop, overrides,
                   13 if prop else 12))
for model, name, invariant, prop, overrides, expected in checks:
    base = Path("ManagedRotationProviderDeadline.cfg" if name == "provider-deadline"
                else f"{model}.cfg").read_text()
    cfg = base
    for key, value in overrides.items():
        import re
        cfg = re.sub(rf"(?m)^(\s*{key} = ).*$", rf"\g<1>{value}", cfg)
    if expected:
        cfg = cfg.split("INVARIANTS")[0]
        if invariant:
            cfg += f"INVARIANT {invariant}\n"
        if prop:
            cfg += f"PROPERTY {prop}\n"
    # Workflow has CHECK_DEADLOCK at the end of its default config.
    cfg += "\nCHECK_DEADLOCK FALSE\n" if "CHECK_DEADLOCK" not in cfg else ""
    config = scratch / f"{name}.cfg"
    config.write_text(cfg)
    result = subprocess.run([
        "java", "-Xmx2g", "-XX:+UseParallelGC", "-cp", os.environ["TLA2TOOLS"],
        "tlc2.TLC", "-workers", "1", "-seed", "1", "-fp", "0",
        "-noGenerateSpecTE", "-difftrace",
        "-metadir", str(scratch / f"{name}-states"),
        "-config", str(config), f"{model}.tla",
    ], capture_output=True, text=True)
    text = result.stdout + result.stderr
    (scratch / f"{name}.log").write_text(text)
    assert result.returncode == expected, (name, text)
    if expected == 12:
        assert f"Invariant {invariant} is violated" in text, (name, text)
    elif expected == 13:
        assert f"Temporal property {prop} was violated" in text, (name, text)
    else:
        assert "Model checking completed. No error has been found." in text, (name, text)
    print(name, result.returncode,
          [line for line in text.splitlines() if "distinct states found" in line][-1])
```

Synthetic mutation failures are sensitivity checks, not production findings.
See [0.10.3 results](FINDINGS.md#0103-fixes-re-checked) and
[0.11.3 results](FINDINGS.md#0113-provider-wait-deadline) for state counts.

## Workflow lifecycle

`WorkflowLifecycle.tla` models the fixed workflow engine. The default
configuration checks all safety properties and `RunsProgressOrAttention`.
`needs_attention` and `paused` are user-decision stops, not automatic-resume
promises. The executable recipe above checks both models.

### State and source mapping

- `db[r]` represents durable `task_runs` state and stage messages. `queued`,
  `spawning`, `working`, `gate_checking`, `reviewing`, `docs_updating`,
  `paused`, `needs_attention`, `ready` and `cancelled` use the Rust names.
  The plan's `done` maps to `ready`. Rust has no workflow `failed` terminal:
  `failed` is reserved in the model's type, never produced by the base actions.
  Terminal absorption is therefore exercised for `ready` and `cancelled`,
  not claimed non-vacuously for a nonexistent `failed` transition.
- `Tick(r)` maps to `Engine::tick` / `advance`. Spawn is split into durable
  intent, host scan, external `hc run`, and DB adoption. A crash between
  `run` and adoption loses the scan cursor but retains the deterministic
  spawn identity. A fresh scan adopts the existing host terminal.
  `host[r]` holds live terminal identities (role, spawn sequence, instance);
  worker and reviewer may coexist. This is not a global one-terminal limit.
  Instance 0 is normal; instance 1 distinguishes the duplicate spawned by
  the adoption mutant after a crash.
- `Crash` can happen between any actions, once per behavior: it clears
  volatile `pc` and gate jobs/results, retaining DB rows and durable retirement intents,
  messages and the external host. Gates restart on the next tick. Host state
  survives independently of daemon memory and is rediscovered through `hc ls`.
- `Report`, `GateResult`, `HeadCommit`, `Answer`, `Resume`, `ResumeExtra`, and `Cancel`
  represent the external inputs. `head` is a logical revision; `gated`
  records `gate_sha`, the last actual gate pass. `head_sha` records the
  receipt HEAD and is updated separately when finalizing.
- `StageTick` maps worker reports to gate, reviewer PASS to docs (or
  `regate_review` for a code-changing HEAD), reviewer FAIL to feedback/cap,
  and docs completion to `finish_docs`. Both review and docs use the
  `.agents/`-only exemption in `head_moved`, regardless of `RegateDocs`.
  `outside` accumulates changes since the last gate, not just the last commit.
  `docsDone` prevents a second
  review/docs cycle after the docs gate. Stage transitions first save the
  DB state and `retiring` (`retire_pending`) atomically; a separate
  `RetireTick` drains it before any further advance, including after restart.
  Retirement abstracts successful OpenCode retirement. Interactive manual
  retirement/inbox reconciliation is covered by Rust tests, not a claim
  that live interactive reviewers are automatically killed.
  A gate failure abstracts the
  eventual retry/escalation stop as `needs_attention`.
- A missing report abstracts the eventual stage timeout; a pending gate
  without a result abstracts eventual gate timeout/failure. These are
  enabled progress steps, not instantaneous timeout claims about Rust.
  Weak fairness is per run's `Tick`, not per external event. Answer, resume,
  cancel or a successful worker report is never assumed fair.
- Automatic resume requires `auto_resume = answered` and an answer.
  The model assumes the paused terminal remains live and unblocked;
  Rust's additional terminal/message freshness guards are covered by
  existing integration tests, not proved by this abstraction.
- Review failures stop at `MaxReviewRounds + extra`. Ordinary `Resume`
  cannot override a cap stop; only the user action `ResumeExtra` grants
  one extra round. Non-cap stops need no extra grant.

Bounds: one run in the checked config (the model accepts a `Runs` set),
three roles, `max_review_rounds = 2`, at most one manual resume, one daemon
crash, one reviewer commit and one docs commit (logical HEAD 0..2).
Review round 3 is retained to exercise the explicit grant and cap mutations.
Spawns use reliable host listing; retirement succeeds when drained.
Spawn sequences are checked in 0..12, without pruning overflow states.
The model does not cover concurrent daemons, provider/host failures,
terminal-name collisions, arbitrary DB/I/O errors, HEAD movement *during*
a gate, config changes, resubmission of terminal runs, or unbounded crashes.
There is no production-code correctness proof beyond these bounds.

### Regression checks

```bash
cargo test --offline --test workflow_test
```

The final characterization tests are now regressions:
`attention_is_a_user_stop_with_inbox_item` checks a persistent stop and one
inbox item across restarts; `cancelled_is_a_terminal_outcome` checks stable
cancellation without external calls. Tasks 1–6 converted the other
characterizations. No Rust test was removed.

The old `RunsProgress` formula remains available as a historical diagnostic,
not part of the approved 0.10.3 contract. `RegateAfterDocs` permits
`.agents/`-only changes; `RegateOutsideAgents` additionally checks receipt HEAD.
No diagnostic state/action constraints are used in the 0.10.3 default checks.
