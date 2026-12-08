---
name: agm-branch-ready-protocol
description: Use when marking a reviewed branch ready in BRANCHES.md, or when the ready guard refuses an entry and you need the exact fields.
---

# AGM branch-ready protocol

`status = ready` is guarded: the entry must be backed by evidence git can re-check.

## What the guard requires

- The worktree is clean, with no uncommitted changes.
- `head` is the real HEAD of that worktree, written as 12-40 lowercase hex characters.
- `review` has the form `.agents/reviews/<ID>-<n>.md@<sha>`; that file is committed at HEAD, names the reviewed
  commit, and nothing outside `.agents/` changed between the review commit and HEAD.
- The committed review has a `verdict: PASS` (or `verdict: ĐẠT` / `kết luận: ĐẠT`) line, no Blocker items
  or headings, and only class tags from the reviewer protocol's allowed set. The first verdict line wins.
  When a workflow run has a stored PASS review reference for this entry, the review path and SHA must match.
  `[branches].require_verdict = false` disables these new checks, not the existing git evidence checks.
- If a non-cancelled workflow run exists for the entry, agm requires a workflow audit receipt in its database.
  The receipt must have `gate_exit = 0` and, when `[workflow].block_lint_bypass` is enabled, `guard_ok = true`. Its
  `head_sha` must equal HEAD or be an ancestor of HEAD with only `.agents/` changes since that commit.
  The JSON under `.agents/.runtime/audit/` is only a copy.
- `--worktree` points at the worktree so the guard can run git, and `--file` takes an absolute path to `BRANCHES.md`.

## Set it

```sh
agm branch set <repo>/<slug> status=ready head=<sha> \
  review=<file>@<sha> --worktree <worktree> --file <BRANCHES.md>
```

Over MCP use `agm_branch_update` with `branches_file` (an absolute path), `entry`, `fields`, and `worktree`.

## Worker terminals

The guard refuses writes from worker terminals. Ask the reviewer or the user to set the entry, or send a report
to them with `agm send`.

## Automation

With `[workflow].update_branches = true`, agm runs the same guarded update when a workflow run becomes ready. A
refusal leaves the run ready and opens an inbox item with the exact manual command.
