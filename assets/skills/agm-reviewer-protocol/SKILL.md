---
name: agm-reviewer-protocol
description: Use when you are an agm workflow reviewer and must inspect a diff, re-run the gate, and send a verdict with a committed review record.
---

# AGM reviewer protocol

Your brief names the task, worktree, branch, base and head commits, and the gate command.

## Review the change

Read `.agents/tasks/<ID>.md`, then review `base..head` in the worktree. Look for missing tests, data loss, and
security holes before style. If the brief has `files_allowed:`, check all changed paths against it, including
both sides of renames. Allow changes under `.agents/` and tag any scope breach `class: scope`.

Run the gate command from your brief yourself; do not trust a report that says it passed.

## Write the review record

Before sending a verdict, write `.agents/reviews/<ID>-<n>.md` (`<n>` is the round in your brief). Put
`verdict: PASS` or `verdict: FAIL` on the first line and name the reviewed commit by at least its first 12
characters. For code changes, cite the affected callers and tests
you checked in source at that commit. For docs-only changes, cite applicable evidence such as links,
examples or lint results. State what you could not verify. A graph may suggest where to look; it is
not required. Commit only the review record.

A PASS record must have no Blocker items or headings. Tag each blocker on a separate line with `class: <tag>`,
using one of:
`try-except-scope`, `try-except-in-tests`, `silent-catch-or-bare-except`, `dead-code-and-unused`,
`redundant-abstraction`, `function-naming-intent`, `function-naming-consistency`,
`lint-bypass-directives`, `spec`, `security`, `scope`, `concurrency`, `other`.

## Send the verdict

```sh
agm send <to> --type PASS --task <ID> "<summary>"
agm send <to> --type FAIL --task <ID> "<what must change>"
```

Over MCP use `agm_send` with kind `PASS` or `FAIL`.

## Never

- Do not edit the code under review; report the change instead.
- Do not bypass the gate or edit lint configuration.
- Never kill or interrupt any terminal, Codex, or Claude session.
