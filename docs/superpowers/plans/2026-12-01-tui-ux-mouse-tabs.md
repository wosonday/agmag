# TUI UX: reliable mouse, sys line, terminal dir, tab bar (agm 0.8.2)

User request 2026-12-01 (items 1–4; item 5, the orchestration board, is out of scope here):
1. The mouse often stops working in `agm tui` and behaves like Shift+mouse (the terminal selects text).
2. Show a one-line system summary in the TUI, no detail.
3. Show each terminal's working directory in the Terminals table.
4. Views as a clickable tab bar instead of typing `view <…>`; the overview stays simple.

Gates for every task (run from the worktree root):
`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast`.
TDD: write the failing test first. Keep each file's line endings (`src/tui.rs`, `src/main.rs`, `CHANGELOG.md` are CRLF; most others LF). Never touch kill/interrupt/cleanup semantics or `actions::authorize`.

## Task 1 — Mouse capture that survives child processes

Cause (from code reading): mouse capture is switched on once in `enter_console()` (`src/board/mod.rs`). On Windows crossterm implements `EnableMouseCapture` by setting the *console input mode* (`ENABLE_MOUSE_MODE`, which also turns QuickEdit off). While the app runs it keeps spawning console children that inherit the console stdin: `hc` (`src/hc.rs` `HcCli::call`, every refresh), `hc events` (`src/ops.rs`), `git` (`src/git.rs`, `src/project.rs`), `agy` (`src/agy_quota.rs`), `opencode` (`src/opencode_models.rs`, `src/opencode_quota.rs`). A child that sets or restores the console mode on exit leaves mouse input off, so clicks become terminal text selection.

Fix, two layers:
1. Every non-test `std::process::Command` in those files gets `.stdin(Stdio::null())` unless it already pipes stdin (`codex_quota.rs`, `workflow/gate.rs` keep theirs). `src/ask.rs`: only if it does not write to the child's stdin.
2. Re-assert mouse capture: add `fn reassert_mouse(&mut self) -> io::Result<()>` to the `TermControl` trait (`src/board/mod.rs`); `ConsoleTerm` runs `execute!(stdout, EnableMouseCapture)` when `mouse_enabled(AGM_MOUSE)` and is a no-op otherwise; test fakes count calls. Call it (errors ignored) after every periodic data refresh and after every dispatched command, in both loops: the app loop (`src/board/app.rs`) and the standalone `agm board` loop (`src/board/mod.rs`). Calling it repeatedly is safe: crossterm stores the original console mode only once.

Tests: a fake `TermControl` sees `reassert_mouse` after a refresh tick and after a dispatched command; with `AGM_MOUSE=0` the console version does nothing (unit test on the decision helper). For stdin: a test that runs the fake hc used by existing hc tests (or `AGM_HC_BIN` pointing at a tiny test helper) and proves the child reads EOF from stdin immediately, if the existing test infrastructure allows it; otherwise document why in the commit message.

Docs: `CHANGELOG.md` Unreleased line (Vietnamese, like the rest of the file).

## Task 2 — Working directory column in Terminals

`TermView.cwd` already exists (`src/dashboard.rs`). In `draw_terminals` (`src/board/global_view.rs`) add an optional column header `dir`, placed after `model` in the `optional` list, so it is dropped before `st`/`ctx`/`tok`/`last` only by the existing greedy width rule (it is tried in list order). Value: `short_dir(cwd, home)`:
- empty → `-`;
- the user's home prefix → `~` (case-insensitive on Windows, either slash);
- backslashes shown as `/`;
- if longer than 28 display cells, keep the last two path components as `…/<a>/<b>`, and if still too long, truncate from the left with a leading `…`.
Width from content (min 3, cap 28). Pure function with unit tests (Windows path, home path, empty, very long, Unicode width). Render test at 110 and 160 columns: the column appears when there is room and cwd is non-empty.
Also add `dir` to the text renderer of TERMINALS in `src/dashboard.rs` (`agm tui --plain`) only if it fits the existing column-dropping rule there; otherwise leave plain mode unchanged and say so in the commit.

## Task 3 — One-line system summary in a top bar

Add a one-row top bar to the global screen (`draw_global`, `src/board/global_view.rs`): the main area loses one row at the top when the screen has at least 8 rows. Right-aligned in it: `cpu 23% · ram 61% · C: 78% · ● OK` built from `data.snap.system` (`SysStats`): CPU `usage_percent`, RAM `used_percent`, fullest disk (`fullest_disk()`, its `label()`), and the verdict badge with the same thresholds as `dashboard::system_verdict` (≥85 HIGH LOAD red, ≥60 BUSY yellow, else OK green; none → `measuring…` muted). Each percentage colored by the theme's ok/warn/error at the same 60/85 cut-offs. Missing data → `n/a`. If the bar is narrower than the full text, drop the badge, then the disk part. Factor the verdict thresholds into one shared function used by both the text dashboard and this bar (no duplicated numbers). The left part of the bar stays empty in this task (Task 4 fills it). Hit map: unchanged.
Tests: pure function `sys_summary_spans(sys, theme, width)` cases (full, narrow, no data); render test that the top row contains `cpu` and the panels start one row lower.

## Task 4 — Tab bar for views

The left part of the top bar holds tabs: `Overview`, then one tab per `dashboard::Section` in display order (`Quota Usage Terminals Budgets Inbox System Workflows Messages`). Active tab highlighted (theme accent, bold); others muted; ASCII mode uses `[Name]` for the active tab and plain names for others. At narrow widths use short labels (`Ov Qu Us Te Bu In Sy Wf Ms`) before the sys summary is dropped; if even that does not fit, the sys summary yields first.

Behaviour:
- `Overview` = today's screen exactly (sections picked with `view`, Messages pinned, drag-resizable borders, layout overrides). This is the start tab.
- Any other tab shows that one section alone, filling the whole main area (no Messages panel unless it is the Messages tab), focused, with its normal keys (↑↓ selection, ⏎, `r`/`d`, scrolling). Drag-resize borders do not exist in single-section tabs; layout overrides are untouched.
- Switching: left click on a tab; `[` / `]` previous/next tab when focus is not on the command line; command `tab <name>` (`tab overview`, `tab inbox`, prefixes accepted like `view`). `view …` keeps working and also switches to Overview. Add `tab` to the help text and `?` help popup.
- Hit map: each tab label is a click target (`HitPanel::Tab(index)` or equivalent); clicks under a popup are ignored like today.
- The active tab is not persisted (always starts on Overview).
- The project board (`agm board`, `Screen::Board`) is unchanged.
Tests: state tests for `[`/`]`, `tab` command parsing (good, unknown name, prefix), click on a tab label switches, `view` returns to Overview, single-section tab renders the section full-height at 110×30, Overview render is unchanged apart from the top bar.

## Task 5 — Release 0.8.2

Bump `Cargo.toml` version to 0.8.2 (and `Cargo.lock` via `cargo build --offline`), move CHANGELOG `## [Unreleased]` entries to `## [0.8.2] - 2026-12-01` (keep an empty Unreleased heading, `### Thêm mới` / `### Sửa lỗi` subsections) with one Vietnamese line per feature (mouse fix, sys bar, dir column, tab bar + `tab` command, `[`/`]` keys), README tui section if it lists `view`.
