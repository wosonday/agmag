# Phase 2 review fixes · Task 4

After a successful cancel CAS, the workflow retires the run's worker and stage terminals, including docs. Retirement still requires a live stored OpenCode terminal, fresh OpenCode confirmation, and enabled retirement.

Gate and review feedback now verify the full expected run inside an IMMEDIATE transaction before sending. The same transaction records delivery and returns a successful run to working. Failed delivery keeps the queued fallback.

Two regression tests reproduced the docs retirement and stale feedback bugs before the fix. They now pass, including fresh Codex protection and no feedback row or send after cancellation. The normal path asserts exactly one send.

`cargo fmt`, `cargo fmt --check`, and strict offline Clippy passed. Offline tests passed 902 cases. Four subprocess-termination cases were excluded under the no-kill constraint.
