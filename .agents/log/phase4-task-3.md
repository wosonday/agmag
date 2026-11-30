# Phase 4 Task 3 — Review records

Reviewer briefs now ask for a round-numbered `.agents/reviews/` record tied to
the gated commit. A passing verdict stores the record path and full gated SHA.
Review-only commits under `.agents/` can proceed to docs or ready. Changes
outside `.agents/` and Git verification errors trigger another gate. Ready
records the current HEAD.

Four tests failed before implementation and passed afterward. They cover the
brief, review-only commits with and without docs, Git diff errors, and the
second-round record. The existing source-change test also passed.

`cargo fmt`, `cargo fmt --check`, strict offline Clippy, and both targeted
suites passed. The offline suite passed 1,029 tests with one ignored. Four
process-termination tests were excluded to honor the no-kill instruction.
Verified LF on all edited files.
