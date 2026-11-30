Task 3 makes queued recovery verify the old worker before starting a replacement. An `hc.get` error or app mismatch moves the run to `needs_attention` and publishes one workflow inbox item. A confirmed exit frees the worker slot, and a verified live OpenCode worker can receive pending feedback or be retired before replacement. Retirement failure also blocks replacement.

Test-first fake-Hc coverage checks a transient lookup error, a Codex app mismatch, a single inbox item across ticks, and replacement after confirmed exit from the store or fresh status. The retirement-disabled test now checks that a live worker blocks replacement.

`cargo fmt`, `cargo fmt --check`, and strict offline Clippy passed. The isolated offline suite passed 1,005 tests with one ignored. Eight tests that terminate child processes or have a termination watchdog were filtered under the no-kill instruction. The unfiltered gate remains pending.
