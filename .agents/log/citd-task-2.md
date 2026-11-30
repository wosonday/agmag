Task 2 restores queued review feedback after a restart. The engine checks the worker's live store row and fresh OpenCode status, then reuses the existing transaction that serializes feedback with cancellation. A successful send restores working state on the same terminal. An unavailable worker or failed send falls back to a replacement brief containing the verdict. Gate tier escalation retains its replacement path.

Four test-first regressions cover one-time delivery without spawning or retiring, an earlier reviewer pause, unavailable workers, and send failure.

`cargo fmt`, `cargo fmt --check`, and `cargo clippy --offline --all-targets -- -D warnings` passed. The isolated offline suite passed 1,004 tests with one ignored. Eight tests that terminate child processes or have a termination watchdog were filtered out under the no-kill instruction, leaving the unfiltered test gate pending.
