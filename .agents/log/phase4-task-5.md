# Phase 4 Task 5 — Guarded branch readiness

Workflow submission validates and stores an optional branch entry from CLI or
MCP. With `update_branches` enabled, ready publication uses the existing
`branches::update` guard as `agm-workflow` and audits the outcome. A refusal
leaves the run ready and opens an inbox item with the manual command. The
default entry uses the sanitized checkout directory name, with `repo` as the
fallback for paths without a final component.

Added tests for derivation, validation, persistence, guarded success and refusal,
missing file or review, disabled behavior, MCP input, and CLI help. Observed the
expected failures before implementation.

Formatting, strict offline Clippy, and all 249 targeted tests run passed. The
isolated offline suite passed 1,038 tests with one ignored and eight excluded
for process termination or a kill-on-timeout watchdog. Verified original line
endings.
