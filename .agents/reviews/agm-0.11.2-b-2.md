VERDICT: FAIL
sha: 6bbed77593f0cd3dd8d38388d282323e96a380cc

## Blockers
- `src/daemon_ctl.rs:388-394`: On Windows, publishing `daemon.stop` fails if that file already exists. Repro: start a daemon, issue `agm daemon stop --timeout 60`, then issue `agm daemon stop` again while the first request is pending. The second command errors at `fs::rename` before it can wait or force-stop. Make same-daemon stop requests idempotent and add a Windows regression test.

## Should fix
None.

## Nits
None.

## Could not verify
- Tests were not run, per the read/search-only constraint; Windows and Linux runtime behavior remains unverified.
- Static review found the forced-stop path passes the recorded PID/start time to `kill_tree`; its Windows and Linux implementations recheck process identity before termination. The tree operation may also terminate eligible descendants.


## CEO decision (2026-12-09)
Overridden: the blocker is false. Rust's `fs::rename` on Windows uses `MOVEFILE_REPLACE_EXISTING`.
Reproduced on Windows: start a fresh daemon with `--bg`, run `agm daemon stop --timeout 60`, then after 2 s, while
`daemon.stop` exists, a second `agm daemon stop --timeout 60`. Both printed `stopped` and exited 0.
Round 1's two blockers (`System::new()` and a child stdin hang) were also false. Its should-fix (case-insensitive
`agm.exe`) was fixed in `6bbed77`, with the two defects from the CEO's Windows smoke test (forced-stop report, orphaned
`hc events` child).
