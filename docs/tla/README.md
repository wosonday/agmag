# TLA+ models

- `BranchesLock.tla`: historical BRANCHES.md directory-lock diagnosis.
- `ManagedRotation.tla`: managed rotation, crash recovery and mutation checks
  (see [Managed rotation](#managed-rotation)).

## BRANCHES.md lock model

This is a bounded model of `src/branches.rs::acquire_lock_with` and the
read/write critical section in `do_update`. It diagnoses the current lock;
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
