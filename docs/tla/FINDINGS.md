# BRANCHES.md lock findings — 2026-12-08

**Decision required from the CEO before changing `src/branches.rs`.**
Both requested safety properties fail. The fresh-lock gap is reproducible on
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
The README contains runnable isolated checks. Traces below are shortest
one-worker breadth-first traces in those configurations; state counts include
the initial state. Renaming symmetric processes gives equivalent traces.

| Check | Result | Trace states | Distinct states visited |
| --- | --- | ---: | ---: |
| `MutexWhileFresh` | violated (F2) | 10 | 2,344 |
| `NoLostUpdate` | violated (F2 extended) | 14 | 9,404 |
| `NoLostUpdate`, constrained to `MutexWhileFresh` | violated (F1) | 14 | 8,801 |
| `MUT_NO_RECHECK`, `RecheckKeepsFresh` | violated (M1) | 9 | 1,482 |
| `MUT_NO_TOKEN`, `DropKeepsForeign` | violated (M2) | 12 | 5,098 |
| Unmutated guard monitors + `WaitingWritersFinish` | pass | graph depth 25 | 32,980 |

The final complete check generated 76,999 states, exhausted its queue and
checked both temporal branches. The default four-worker configuration also
reported `MutexWhileFresh` violated. Safety-only runs deliberately exclude
the temporal property so the shortest safety counterexamples are visible.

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
