---
name: agm-worker-protocol
description: Use when you are an agm workflow worker and must read your task, commit in the worktree, and report, ask, or block.
---

# AGM worker protocol

You are the worker for one task. Your brief names the task ID, worktree, branch, and gate command.

## Read the task first

Read `.agents/tasks/<ID>.md` before changing anything. Work only inside the worktree in your brief; never edit
another worktree or the main checkout.

## Do the work

- Make the smallest complete change the task asks for, with its tests.
- If the brief has `files_allowed:`, change only paths it allows and paths under `.agents/`. The gate rejects
  changes outside that scope.
- Commit on the branch in your brief.
- Run the gate command from your brief before reporting.
- Keep lint and tests enabled. Do not add `eslint-disable`, `@ts-ignore`, or `@ts-nocheck` in JS/TS, or
  `# noqa`, `# type: ignore`, `# pyright: ignore`, or `# pylint: disable` in Python. In Rust, do not add
  `#[allow(...)]`, `#[expect(...)]`, `#![allow(...)]`, or `cfg_attr(..., allow(...))` to silence warnings,
  or `#[ignore]` to skip a failing test.
- Keep protected config intact. This includes `[tool.ruff]`, `[tool.mypy]`, `[tool.pyright]`, and `[tool.pytest]`
  in `pyproject.toml`, `[lints]` and `[workspace.lints]` in `Cargo.toml`, and the `lint`, `typecheck`, `test`,
  `verify`, and `check` scripts in `package.json`. It also covers ESLint config, `.github/workflows/*`,
  `tsconfig*`, `ruff.toml`, `rustfmt.toml`, `clippy.toml`, `mypy.ini`, `pytest.ini`, `.flake8`, and the protected
  lint and test sections in `setup.cfg` and `tox.ini`.

## Report

Send the report from your own worker session: agm identifies the sender only by `HC_TERMINAL_ID`, which herdr sets
in that session (from a plain shell without it the message is recorded as `user`):

```sh
agm send <to> --type REPORT --task <ID> "<summary>"
```

Over MCP use `agm_send` with kind `REPORT`, the same task ID, and the same text.

## Ask instead of guessing

```sh
agm send <to> --type QUESTION --task <ID> "<question>"
```

Over MCP use kind `QUESTION`. The run pauses until a human answers.

## Never

- Never write or edit `BRANCHES.md`; the reviewer or the user marks a branch ready.
- Never kill or interrupt any terminal, Codex, or Claude session.
