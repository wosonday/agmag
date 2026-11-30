# Phase 4 Task 4 — Gate after docs

The workflow re-runs the gate when docs completion or terminal exit leaves
changes outside `.agents/`. A passing gate on a clean worktree goes straight
to `ready`. A failed gate preserves tier and feedback state, records the output,
and pauses for manual resume without spawning workers. The existing opt-out
still goes directly through finalization.

Added five tests covering success, failure and resume, `.agents/`-only changes,
terminal exit, and a dirty worktree after a passing gate. Four failed before
implementation. Updated the existing opt-out test.

Formatting, strict offline Clippy, and all 87 workflow tests passed. The isolated
offline suite passed 1,031 tests with one ignored and seven excluded because
they terminate processes or have a kill-on-timeout watchdog. Verified LF on the
edited files.
