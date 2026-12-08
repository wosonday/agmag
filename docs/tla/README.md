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

`ManagedRotation.tla` diagnoses `src/rotation.rs`; it does not change the
rotation protocol. `ManagedRotation.cfg` intentionally reports
`OneRotationPerTerminal` violated. Run it with the Java/TLC setup above:

```bash
java -Xmx2g -XX:+UseParallelGC -cp "$TLA2TOOLS" tlc2.TLC -workers 1 \
  -noGenerateSpecTE -metadir "$LOCALAPPDATA/Temp/opencode/rotation-base-states" \
  -config ManagedRotation.cfg ManagedRotation.tla
cargo test --offline --test rotation_test rotation_cex_
```

### Mapping and bounds

- One source terminal, app `opencode`, `claude` (Rust `claude-code`) or
  `codex`; two rotation IDs (automatic and manual), each used once.
  `eligible` abstracts `rotatable*`, management, role/task and valid launch
  metadata. The user can open/close the source or close a successor.
- Rows retain the code's states, including `cancelled`. The requested
  `RotationsFinish` deliberately accepts only `done`, `failed` and
  `needs_attention`; accepting cancellation would hide R2.
- `StartMode = "current"` separates `start`'s busy SELECT and INSERT.
  A manual caller can interleave with the daemon. `"atomic"` is a
  **stronger diagnostic control, not today's implementation**;
  `"unchecked"` removes the busy guard as a mutation.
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
  guards. `blocked` abstracts provider backpressure; the spawn-stage wait
  also represents equivalent machine-health backpressure. Pending
  interactive checks provider availability before sending, and ready
  rotations wait without an overall timeout. Arbitrary DB/I/O errors,
  misclassified/reused terminal addresses, multiple simultaneous daemon
  ticks and full launch/correlation internals are outside this model.
- `Deadline = 2` abstracts elapsed time *past* each strict `>` timeout;
  it is not a wall-clock duration. Clock advances requested/link ages,
  but pending and handoff_ready have no timeout in the implementation.
- At most one crash prevents an unfair crash loop. DB rows and external
  terminals/files survive; volatile daemon I/O and automatic-start approval
  do not. A separately running manual caller's approval can survive.
  Recovery's observation is abstracted from the durable state and labeled
  external terminal; zero/ambiguous matches stop for attention.
- Weak fairness covers Clock and each row's Tick, not agent completion,
  becoming idle or clearing resource pressure. Thus R3–R5 are genuine
  missing environmental assumptions/timeouts, not evidence that busy
  agents should be killed. `StableEnvironment = TRUE` keeps the source
  idle, context high and capacity available to isolate mutations.

### Isolated checks and mutations

Run this standard-library Python recipe from `docs/tla`. Each mutation gets
its own generated `.cfg`; configs, complete logs and TLC state directories
stay outside the repository. Exit 12 is an expected safety counterexample;
13 is an expected liveness counterexample. The two passing controls are
not claims that today's full protocol passes.

```python
import os
from pathlib import Path
import subprocess
import tempfile

scratch = Path(tempfile.gettempdir()) / "opencode/managed-rotation"
scratch.mkdir(parents=True, exist_ok=True)
atomic = {"StartMode": '"atomic"'}
stable = {**atomic, "StableEnvironment": "TRUE"}
checks = [
    ("current-safe", "NeverKillInteractive SuccessorAfterHandoff NoOrphanAfterCrash", False, {}, 0),
    ("current-recovery", "CrashRecoveryCompletes", True, {}, 0),
    ("current-mutex", "OneRotationPerTerminal", False, {}, 12),
    ("current-finish", "RotationsFinish", True, {}, 13),
    ("cancelled", "CancelledFinishes", True, atomic, 13),
    ("pending", "PendingAdvances", True, atomic, 13),
    ("interactive-block", "InteractiveReadyAdvances", True, atomic, 13),
    ("opencode-block", "OpenCodeRequestAdvances", True, atomic, 13),
    ("control", "NeverKillInteractive OneRotationPerTerminal SuccessorAfterHandoff NoOrphanAfterCrash",
     False, stable, 0),
    ("control-live", "CrashRecoveryCompletes RotationsFinish", True, stable, 0),
    ("kill", "NeverKillInteractive", False, {**stable, "MUT_KILL_INTERACTIVE": "TRUE"}, 12),
    ("duplicate", "OneRotationPerTerminal", False, {**stable, "StartMode": '"unchecked"'}, 12),
    ("handoff", "SuccessorAfterHandoff", False, {**stable, "MUT_SKIP_HANDOFF": "TRUE"}, 12),
    ("recovery", "NoOrphanAfterCrash", False, {**stable, "MUT_REOPEN_ON_RECOVERY": "TRUE"}, 12),
    ("timeout", "RotationsFinish", True, {**stable, "MUT_NO_LINK_TIMEOUT": "TRUE"}, 13),
]
for name, properties, temporal, overrides, expected in checks:
    constants = dict(Deadline="2", StartMode='"current"', StableEnvironment="FALSE",
                     MUT_KILL_INTERACTIVE="FALSE", MUT_SKIP_HANDOFF="FALSE",
                     MUT_REOPEN_ON_RECOVERY="FALSE", MUT_NO_LINK_TIMEOUT="FALSE")
    constants.update(overrides)
    config = scratch / f"{name}.cfg"
    config.write_text(
        "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nCONSTANTS\n"
        + "\n".join(f"    {k} = {v}" for k, v in constants.items())
        + f"\n{'PROPERTIES' if temporal else 'INVARIANTS'}\n    {properties}\n")
    result = subprocess.run([
        "java", "-Xmx2g", "-XX:+UseParallelGC", "-cp", os.environ["TLA2TOOLS"],
        "tlc2.TLC", "-workers", "1", "-noGenerateSpecTE", "-difftrace",
        "-metadir", str(scratch / f"{name}-states"),
        "-config", str(config), "ManagedRotation.tla",
    ], capture_output=True, text=True)
    (scratch / f"{name}.log").write_text(result.stdout + result.stderr)
    assert result.returncode == expected, (name, result.returncode)
    print(name, result.returncode)
```

The five `rotation_cex_*_reproduces` tests first failed assertions of the
requested guarantees, then were changed to characterize the observed behavior.
Synthetic mutation failures are sensitivity checks, not production findings.
See [Managed rotation findings](FINDINGS.md#managed-rotation) for R1–R5.

## Workflow lifecycle

`WorkflowLifecycle.tla` models the workflow engine, not a proposed fix.
`WorkflowLifecycle.cfg` deliberately checks the literal Task 3 properties;
it exits 12 on a safety violation. Check properties separately to expose
L1–L4 rather than letting the first failure mask them. Results and the
four passing Rust characterizations are in [FINDINGS.md](FINDINGS.md#workflow-lifecycle).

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
  volatile `pc`, gate jobs/results and retirement continuations, retaining DB rows,
  messages and the external host. Gates restart on the next tick. Host state
  survives independently of daemon memory and is rediscovered through `hc ls`.
- `Report`, `GateResult`, `HeadCommit`, `Answer`, `Resume`, and `Cancel`
  represent the external inputs. `head` is a logical revision; `gated`
  records the last actual gate pass, **not** `TaskRun.head_sha`, which
  `finalize_ready` can overwrite without a new gate.
- `StageTick` maps worker reports to gate, reviewer PASS to docs (or
  `regate_review` for a code-changing HEAD), reviewer FAIL to feedback/cap,
  and docs completion to `finish_docs`. Both review and docs use the
  `.agents/`-only exemption in `head_moved`. `docsDone` prevents a second
  review/docs cycle after the docs gate. Stage transitions first save the
  DB state; a separate `RetireTick` removes the old stage terminal.
  A crash in between loses that continuation, exposing L4.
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

Bounds: one run in the checked config (the model accepts a `Runs` set),
three roles, `max_review_rounds = 2`, at most one manual resume, one daemon
crash, one reviewer commit and one docs commit (logical HEAD 0..2).
Review round 3 is retained so the cap violation is not pruned away.
Spawns use reliable host listing; retirement succeeds if its continuation
runs. Spawn sequences are checked in 0..12, without pruning overflow states.
The model does not cover concurrent daemons, provider/host failures,
terminal-name collisions, arbitrary DB/I/O errors, HEAD movement *during*
a gate, config changes, resubmission of terminal runs, or unbounded crashes.
There is no production-code correctness proof beyond these bounds.

### Reproduce isolated checks and mutations

Run this standard-library Python recipe from `docs/tla`, with `TLA2TOOLS`
set as above. It keeps one separate override config and complete log per
check outside the repository and asserts both exit status and the named
diagnostic. Exit 0 is a completed check, 12 is an invariant violation, and
13 is a temporal counterexample.

```python
import os
from pathlib import Path
import subprocess
import tempfile

scratch = Path(tempfile.gettempdir()) / "opencode/workflow-lifecycle"
scratch.mkdir(parents=True, exist_ok=True)
base = Path("WorkflowLifecycle.cfg").read_text().split("INVARIANTS")[0]
defenses = ("TerminalAbsorbing "
            "AutoResumeOnlyWhenAnswered RegateOutsideAgents")
# name, mutation, invariants, temporal property, constraint, expected exit
checks = [
    ("defenses", "none", defenses, "RunsProgressOrAttention", "", 0),
    ("spawn", "none", "NoDoubleSpawn", "", "", 12),
    ("docs", "none", "RegateAfterDocs", "", "", 12),
    ("rounds", "none", "ReviewRoundsBounded", "", "", 12),
    ("progress", "none", "", "RunsProgress", "", 13),
    ("terminal-mut", "terminal_escape", "TerminalAbsorbing", "", "", 12),
    ("spawn-mut", "double_spawn", "NoDoubleSpawn", "", "", 12),
    ("answer-mut", "unanswered", "AutoResumeOnlyWhenAnswered", "", "", 12),
    ("docs-mut", "skip_regate", "RegateOutsideAgents", "", "", 12),
    ("rounds-mut", "round_cap", "ReviewRoundsBounded", "", "", 12),
    ("progress-mut", "stall", "", "RunsProgressOrAttention", "", 13),
    ("progress-literal-mut", "stall", "", "RunsProgress", "", 13),
    ("off", "none", defenses, "RunsProgressOrAttention", "", 0),
    ("no-regate", "none", defenses, "RunsProgressOrAttention", "", 0),
    ("docs-outside", "none", "RegateAfterDocs", "", "OutsideDocsOnly", 0),
    ("docs-outside-mut", "skip_regate", "RegateAfterDocs", "",
     "OutsideDocsOnly", 12),
    ("rounds-no-resume", "none", "ReviewRoundsBounded", "", "NoManualResume", 0),
    ("rounds-no-resume-mut", "round_cap", "ReviewRoundsBounded", "",
     "NoManualResume", 12),
    ("spawn-safe-retire", "none", "NoDoubleSpawn", "", "", 0),
    ("spawn-safe-retire-mut", "double_spawn", "NoDoubleSpawn", "", "", 12),
]
for name, mutation, invariants, prop, constraint, expected in checks:
    cfg = base.replace('Mutation = "none"', f'Mutation = "{mutation}"')
    if name == "off":
        cfg = cfg.replace('AutoResume = "answered"', 'AutoResume = "off"')
    if name == "no-regate":
        cfg = cfg.replace("RegateDocs = TRUE", "RegateDocs = FALSE")
    cfg += f"INVARIANTS TypeOK {invariants}\nCHECK_DEADLOCK FALSE\n"
    if prop:
        cfg += f"PROPERTY {prop}\n"
    if constraint:
        cfg += f"CONSTRAINT {constraint}\n"
    if name.startswith("spawn-safe-retire"):
        cfg += "ACTION_CONSTRAINT NoRetirementCrash\n"
    config = scratch / f"{name}.cfg"
    config.write_text(cfg)
    result = subprocess.run([
        "java", "-Xmx2g", "-XX:+UseParallelGC", "-cp", os.environ["TLA2TOOLS"],
        "tlc2.TLC", "-workers", "1", "-seed", "1", "-fp", "0",
        "-noGenerateSpecTE", "-difftrace",
        "-metadir", str(scratch / f"{name}-states"),
        "-config", str(config), "WorkflowLifecycle.tla",
    ], capture_output=True, text=True)
    text = result.stdout + result.stderr
    (scratch / f"{name}.log").write_text(text)
    assert result.returncode == expected, (name, text)
    if expected == 12:
        assert f"Invariant {invariants} is violated" in text, (name, text)
    elif expected == 13:
        assert f"Temporal property {prop} was violated" in text, (name, text)
    print(name, result.returncode)
```

The constrained docs/round/spawn checks isolate sensitivity to a *removed*
defense: their unmutated counterparts pass. These constraints are diagnostic,
not assumptions in the default model or a way to dismiss L1/L2/L4.
`NoRetirementCrash` permits crashes at all other boundaries, including
between external spawn and DB adoption.
`RunsProgressOrAttention` explicitly permits a user-decision stop; its stall
mutant instead remains in `spawning`. It does not redefine the failing
literal `RunsProgress` property as a pass.

```bash
cargo test --offline --test workflow_test lifecycle_cex_
```

Each reproduction first failed the literal desired-property assertion, then
was changed to assert today's behavior. These are characterization tests,
not production fixes. Existing tests exercise normal crash adoption,
answered/off auto-resume, terminal cancel/resume rules, code-changing docs
regating, and review-cap stopping without a manual override.
