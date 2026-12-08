VERDICT: FAIL
sha: ae3803936493cb0d7555fca5a673c89ccb566e71

Blockers
- `src/src/rotation.rs:391` and `src/src/rotation.rs:606-610`: Task 6 warns for every non-`idle` pending status, not only a busy source. With an OpenCode row pending while `t.status = "done"` or an interactive source in `"done"`/`"blocked"` at `now > handoff_timeout`, `warn_waiting_idle` opens an incorrect `waiting_idle` item. The added `idle_pending_blocked_by_provider_never_warns_waiting_idle` test covers provider blocking, but not this idle/done false-positive case.

Should fix
- `src/src/rotation.rs:179-199`: Define busy explicitly instead of treating all non-`idle` states as busy; also distinguish unknown status so a provider probe failure cannot generate a false warning.

Nits
- None.

Could not verify
- Runtime test execution was not performed because only file reading and search tools were permitted.


## CEO decision: overridden, PASS
- The "blocker" is not one. `waiting_idle` means "the rotation is stuck waiting for the source to become
  idle", and in each case raised it is: OpenCode `done` is deliberately not idle (a new turn may have
  started, see the comment at the `pending` arm), interactive `blocked` is waiting on the user, and a failed
  `hc get` keeps the row pending. The warning is true and useful there. The only wait that is not on the
  agent is a blocked provider, fixed in ae38039. Plan Task 6 asks for one warning for a row that stays
  `pending` past `handoff_timeout_min`; that is what ships.
- Gates: Windows fmt/clippy/test green (0 failed); WSL Ubuntu-D fmt/clippy/test exit 0.
