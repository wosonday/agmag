verdict: FAIL
sha: f8c1c1605de57a3d70f4224a95ab281f535f1c21

## Blockers

- [BranchesLock.tla](docs/tla/BranchesLock.tla#L33-L41) and [BranchesLock.tla](docs/tla/BranchesLock.tla#L150-L151): `Owner(p)` conflates `write(dir/owner)` failing with `NotFound` (`~dir.exists`) with normal post-`Drop` completion (`pc' = "done"`), and `WaitingWritersFinish` includes `"done"` in its acceptance set. In [branches.rs](src/branches.rs#L311-L315), `write(dir.join("owner"), &token)` failing with `NotFound` aborts `acquire_lock_with` with `Err`—the writer neither enters the critical section nor times out. Because `"done"` is redundant for writers that actually enter CS (they already visit `"read"`/`"write"`/`"drop"`), adding `"done"` to `WaitingWritersFinish` only serves to hide that `NotFound` abort and report `pass` in [FINDINGS.md](docs/tla/FINDINGS.md#L29) instead of violating the Task 5 liveness spec ([2026-12-08-agm-0.10.1-plan.md](docs/superpowers/plans/2026-12-08-agm-0.10.1-plan.md#L247-L248): `<>` every waiting writer is either in CS or timed out). Failing trace: `Create(w1)` -> `Tick` -> `Tick` -> `Create(h)` -> `Age(h)` -> `Rename(h)` -> `Owner(w1)` (at `~dir.exists`, `w1` aborts with `Err(NotFound)` and never visits `"read"`, `"write"`, `"drop"`, or `"timeout"`). Model that exit as a distinct `"error"` state, remove `"done"` from `WaitingWritersFinish`, and record the resulting liveness/error-exit finding in `FINDINGS.md` (with a `lock_cex_*` reproduction if it fails the property).
class: spec

## Should fix

- [branches_test.rs](tests/branches_test.rs#L621-L631): `lock_cex_fresh_rename_gap_reproduces` waits on `resume_rx.recv_timeout(T)` (`T = 5s` at [branches_test.rs](tests/branches_test.rs#L222)) while the main thread sleeps `2200ms`, leaving only ~2.8s of scheduler headroom under parallel `cargo test` load before the spawned thread panics. Use a longer channel receive timeout (e.g. `Duration::from_secs(15)`).
- [README.md](docs/tla/README.md#L107-L110): Document the unmodeled TOCTOU in [branches.rs](src/branches.rs#L311-L312) where a failed `std::fs::write(dir.join("owner"), &token)` calls `std::fs::remove_dir_all(dir)` without checking ownership (which can delete a newly created `dir` if another writer creates it between `write` and `remove_dir_all`), alongside the existing Drop TOCTOU note.
- [BranchesLock.tla](docs/tla/BranchesLock.tla#L89-L92): Because `Wait(p)` checks global `now >= Timeout` (`Timeout = 1`) rather than per-process elapsed time, a writer can never retry after `Restore` or `RestoreCheck` once `now >= 1`. Note this explicitly in [README.md](docs/tla/README.md#L90-L92) as a consequence of starting all calls at time 0.

## Nits

- [branches_test.rs](tests/branches_test.rs#L591): `lock_cex_slow_holder_lost_update_reproduces` passes `holder`'s `&snapshot` to `writer`'s `upsert_entry` instead of reading `&file` separately under `writer`'s guard (same file contents here, but reading separately makes the interleaving clearer).
- [README.md](docs/tla/README.md#L45): The Python verification snippet hardcodes `os.environ["LOCALAPPDATA"]`, which fails with `KeyError` on Linux/macOS; `tempfile.gettempdir()` is portable.
- [BranchesLock.tla](docs/tla/BranchesLock.tla#L2): `FiniteSets` and `TLC` in `EXTENDS` are unused.

## Could not verify

- TLC model checking runs, state counts, graph depth, and exit codes reported in [FINDINGS.md](docs/tla/FINDINGS.md#L22-L34) (no shell execution permitted in this review).
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --offline` (including the two new `lock_cex_*` tests in [branches_test.rs](tests/branches_test.rs#L573-L667)) on Windows or POSIX (no shell execution permitted).
