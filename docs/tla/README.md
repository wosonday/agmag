# BRANCHES.md lock model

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
