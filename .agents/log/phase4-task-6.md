# Phase 4 Task 6 — Opt-in auto-resume

`Store::answered_since` detects an answer to a paused run: a message addressed to
one of its terminals, after the message watermark and not sent by that terminal,
or a successful `reply` action at or after the pause time. `advance` gains a
`paused` arm calling `maybe_auto_resume`, which only acts when
`[workflow].auto_resume = "answered"`, the pause came from a stage, and the
terminal is live and unblocked. It CASes `paused` back to the paused stage and
logs `workflow_resume` only on a won CAS. No `hc` call is made.

Tests: `answered_since_rules`, plus auto-resume off, message answer, reply
answer (success and failure), finished/blocked terminal, and
`needs_attention` never resuming.

`cargo fmt --check`, strict offline Clippy, and `cargo test --offline` all pass;
only the touched LF files changed.
