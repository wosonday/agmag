# TUI UX: reliable mouse, one-line system summary, terminal directory, view tabs

Date: 2026-12-01 · Target: agm 0.8.2 · Requested by the user (Vietnamese, translated): "the mouse in `agm tui`
often stops working and behaves like Shift+mouse"; "show the machine status, short, one line is enough"; "add the
working directory to the Terminals table"; "make the views a tab bar: the main screen can stay simple, click the
other views to see details instead of typing `agm view <…>`". Item 5 (a more intuitive orchestration/project board)
is deferred. The user skipped further questions: the decisions made here are listed under "Calls made by the author".

Plan: `docs/superpowers/plans/2026-12-01-tui-ux-plan.md`.

## Intent

The full-screen `agm tui` is the user's control panel for many agents. Four irritations:

1. Clicking stops working after a while: the terminal starts selecting text, as if Shift were held. The user then
   has no click, wheel or drag-resize until they restart the TUI.
2. Machine load (CPU/RAM/disk) is only visible in the text dashboard header (`--plain`) or by choosing
   `view system`, which costs one of the three overview slots.
3. The Terminals panel shows name, app, model, state, context, tokens, last message and task, but not where each
   agent works. Agents in different worktrees of the same repo look identical.
4. Every section other than the three chosen with `view` is hidden. Seeing Workflows or Usage means typing
   `view …`, which also changes the overview for good.

## Goals

1. Mouse capture survives everything the app does while it runs (child processes, refreshes, commands, resize,
   switching screens). If it is lost anyway, one typed command re-arms it, and the user can see whether capture is
   on.
2. One always-visible line with the machine verdict and the key figures (CPU, RAM, fullest disk).
3. A `dir` column in the Terminals table, shortened smartly, shown fully on a wider view.
4. A clickable tab bar: `Overview` (today's screen, unchanged) plus one tab per section, each showing that section
   alone on the whole screen. Keyboard and command equivalents for every click.

## Non-goals

- The project board (`agm board`, `Screen::Board`): no tab bar, no sys line, no layout change (item 5, deferred).
- `agm tui --plain`: unchanged (it already prints `cpu · ram · disk` in its header and a `where` column).
- Persisting the active tab, per-tab layouts, tab reordering, badges/counters on tabs.
- New crates. Everything builds with `--offline`.

## Anti-goals (a failure even if it works)

- A click on a tab or on the sys line runs a command, sends, confirms, kills or interrupts anything. Tabs are
  navigation only, like the rest of the overview mouse (2026-11-24 spec).
- Leaving the console in mouse-capture mode (or out of raw mode) after exit, error or panic — including after the
  user toggled the mouse at runtime.
- Re-arming that fights the user: `mouse off` must stay off; `AGM_MOUSE=0` must still start without capture.
- Breaking keyboard-only use, `--plain`, the board, or `actions::authorize`; adding any kill/interrupt path.
- A top bar that makes small windows unusable (it disappears first).

## Current state (code facts)

- `src/board/mod.rs`: `with_console` → `TermGuard<ConsoleTerm>` → `enter_console()` runs `enable_raw_mode()` and
  `execute!(EnterAlternateScreen, EnableMouseCapture, Hide)` once (skipped capture when `AGM_MOUSE=0`);
  `leave_console()` disables capture only when `AGM_MOUSE` says it was enabled. Both loops (`board::app::run_app`
  for `agm tui`, `board::run_loop` for `agm board`) run inside `with_console` and never touch the console mode
  again. The loops do not hold the `TermGuard`; they own only the ratatui `Terminal`.
- `src/board/app.rs`: one outer loop = `scan` → refresh (global or board) → draw → inner `event::poll` loop until
  the refresh interval ends. Keys go to `handle_global_key` / `handle_board_key`; mouse to `handle_mouse`; resize
  redraws. `layout reset` is intercepted before the shared dispatcher (`tui_cmd::dispatch`).
- `src/board/global.rs`: `GlobalState` (focus, command line, popup, selections, scroll, `layout`, hit map in a
  `RefCell`), `GlobalData` (snapshot, `view`, `project_of`, `output`, `now_ms`), `HitMap {panels, rows, borders}`,
  `hit()` priority border > row > panel, `on_mouse` (left button + wheel only; popup and Output overlay are modal),
  `on_key` per focus. Focus starts on the command line.
- `src/board/global_view.rs`: `draw_global` = `split_bottom` (main, command bar, footer) → `split_messages` →
  sections + pinned Messages; `draw_terminals` adds optional columns greedily in the order `app model st ctx tok
  last` and gives leftover width to `task`.
- `src/dashboard.rs`: `Section` (8 values, `SELECTABLE` = 7, `MAX_VIEW = 3`), `parse_view`, `TUI_COMMANDS` (the
  shared command table, also printed in the `--plain` footer), `system_summary` / `system_verdict` (thresholds 60 and
  85 duplicated in `pct_color` and `system_verdict`), `TermView.cwd` (session cwd, else pane start dir),
  `where_label` / `folder_name` (used by `--plain`).
- `src/sysmon.rs`: `SysStats {memory, cpu, disks, agents}`, `fullest_disk()`, `DiskStats::label()`; the app's
  `GlobalSide` keeps one `SysSampler` and fills `snap.system` on every refresh.
- crossterm 0.29 (`~/.cargo/registry/src/*/crossterm-0.29.0/src/event/sys/windows.rs`):
  `EnableMouseCapture` on Windows never writes VT sequences (`is_ansi_code_supported() == false`); it calls
  `enable_mouse_capture()`, which opens `CONIN$`, records the current mode once in `ORIGINAL_CONSOLE_MODE`
  (`compare_exchange`, so later calls keep the first value) and sets the console input mode to exactly
  `ENABLE_MOUSE_MODE = 0x0098` (`ENABLE_WINDOW_INPUT | ENABLE_MOUSE_INPUT | ENABLE_EXTENDED_FLAGS`). Writing
  `ENABLE_EXTENDED_FLAGS` without `ENABLE_QUICK_EDIT_MODE` (0x40) turns QuickEdit off. `DisableMouseCapture` sets the
  recorded original back. On Unix both write `?1000h ?1002h ?1003h ?1015h ?1006h` / the reverse.
  `enable_raw_mode()` on Windows clears `LINE | ECHO | PROCESSED` from the current mode.

## Item 1 — Mouse that keeps working

### Root cause

On Windows the app's mouse lives entirely in the **console input mode**, a property of the console input buffer
shared by every process attached to the same console (one ConPTY per herdr pane). Any process attached to that
console can change it; nothing in agm sets it again after `enter_console()`. When the mode loses
`ENABLE_MOUSE_INPUT` (and usually gets QuickEdit back), no mouse records reach `event::read()` and a drag selects
text in the host terminal: exactly "like Shift+mouse". The same reset typically also restores
`ENABLE_PROCESSED_INPUT` (Ctrl+C then kills the app without restoring the screen) and may set
`ENABLE_VIRTUAL_TERMINAL_INPUT` (mouse reports then arrive as text typed into the command line).

Which child processes the TUI starts while it owns the console (verified in the code):

| Child | Where | When, inside `agm tui` | stdin today |
|---|---|---|---|
| `opencode api GET /api/model` (`opencode`, then the `opencode.cmd` shim via `cmd.exe`) | `opencode_models::load_with`, reached from `dashboard::snapshot` → `policy::session_context_pct` → `Config::context_window` → `ModelCatalog::cached()` | once per process, the first refresh that needs the context window of an OpenCode session not set in `providers.toml` | **inherited console** (`.spawn()` without `.stdin`); killed with `kill_child_tree` after 5 s, so it can never restore a mode it changed |
| `git -C <dir> rev-parse --git-common-dir` | `project::git_common_root` via `RootCache` | each new cwd; again for every cwd each time a board opens (`BoardScreen::new` makes a fresh cache) and on `cd` | null (`.output()`) |
| `hc …` | `HcCli::call` | commands only: `reply`, `send`, `kill`, `interrupt`, `cleanup y`, board `r`/`s` effects | null (`.output()`) |
| `opencode api GET …/usage/limits`, `agy --print /usage`, `codex app-server` | quota pollers | never in the TUI (daemon and `agm quota --refresh` only) | inherited / null / piped |
| `hc events --json` | `ops::daemon_loop` | never in the TUI (`agm daemon` only) | inherited |

`Command::output()` already gives the child a null stdin (std docs: "Stdin is not inherited from the parent"), so
the draft's claim that `hc` and `git` inherit stdin was wrong. The one TUI child with an inherited console stdin is
the OpenCode catalog load. Through the `.cmd` fallback it runs `cmd.exe` and then the Node/Bun runtime, either of
which may change the console input mode of an inherited console stdin; the timeout path kills the tree before
anything can restore it. It runs once per process, early (first refresh with an OpenCode session), which matches
"it often stops working" shortly after start. Every other child still
shares the console (stdin null does not detach it), so a native tool that opens `CONIN$` itself could still change
the mode. That is why stdin isolation alone is not enough and the app must also check and restore the mode.

Other triggers checked:

- Resize: crossterm only reads `WINDOW_BUFFER_SIZE_EVENT` records; no mode change. Checked anyway (cheap).
- Returning from the board screen, popups, the Output overlay: same process, no mode change.
- Panic / error: `with_console` restores; unchanged.
- The host (herdr, Windows Terminal) dropping mouse tracking on its own (pane switch, zoom, host copy mode): agm
  cannot observe this. See "herdr and VT mouse modes".

### herdr and VT mouse modes

On Windows agm never writes `?1000h/?1006h`; it sets the console mode, and conhost (the ConPTY inside the herdr
pane) is what tells the host terminal to report mouse events. So the console-mode path is the one to keep
healthy. A *change* of that mode (off then on) is what makes conhost re-announce mouse tracking to the host; setting
the same value again may not. Therefore:

- Automatic re-arming re-applies the mode only when it drifted (it changed, so conhost re-announces).
- The manual `mouse` command forces a toggle (disable, then enable), which re-announces even when the mode looks
  healthy, covering a host that dropped tracking on its own.

Writing VT mouse sequences ourselves on Windows was considered and rejected for this release (approach D below):
unverifiable offline, and a missed reset would leave the user's shell in mouse-reporting mode after exit. The
`mouse` status output (it prints the console input mode) tells which case the user hits: if clicks are dead while
`mouse` reports a healthy mode, the cause is host-side and approach D becomes the follow-up.

On Unix the mouse is the VT sequences only; the terminal keeps them unless someone writes the reset. agm re-sends
the enable sequence after commands, resize and screen switches (cheap, idempotent), never on the plain refresh tick.

### Design

**A. Children never get the console stdin.** Every `std::process::Command` that uses `.spawn()` gets
`.stdin(Stdio::null())` unless it pipes stdin on purpose (`codex_quota`, which writes JSON-RPC; `workflow/gate.rs`
already uses null). Concretely: `opencode_models::load_with`, `opencode_quota::fetch_with`, `ops::daemon_loop`
(`hc events`; not a TUI child, fixed for consistency). `.output()` sites stay as they are. A source test fails if a
new `Command::new` in `src/` (outside `#[cfg(test)]`) has neither `.stdin(` nor `.output()` in its statement chain,
so the rule cannot silently regress.

**B. The app checks and restores the console after everything that can disturb it.** New module
`src/board/mouse.rs` owns the console mouse state:

- `static WANTED: AtomicBool` (start value: `mouse_enabled(AGM_MOUSE)`), `static EVER_ENABLED: AtomicBool`,
  `static FIXES: AtomicU32`.
- Pure: `console_mode_drifted(mode: u32, mouse_wanted: bool) -> bool` — true when any of `LINE|ECHO|PROCESSED`
  (0x2|0x4|0x1) is set, or, with the mouse wanted, when `ENABLE_MOUSE_INPUT` (0x10) is clear, `QUICK_EDIT` (0x40) is
  set or `VIRTUAL_TERMINAL_INPUT` (0x200) is set. Constants are local `u32`s so the function and its tests compile on
  every platform.
- Pure: `reassert_action(reason: Reassert, windows: bool, drifted: Option<bool>, wanted: bool) -> MouseAction`
  with `Reassert::{Tick, Command, Resize, ScreenSwitch, Manual}` and `MouseAction::{Nothing, Reapply, Toggle}`:
  - Windows: `Manual` → `Toggle` when wanted, `Reapply` (raw mode only) when not; any other reason →
    `Reapply` iff `drifted == Some(true)`; `drifted == None` (mode unreadable) → `Nothing` on `Tick`, `Reapply` on the
    other reasons.
  - Unix: `Tick` → `Nothing`; `Command | Resize | ScreenSwitch` → `Reapply` when wanted, else `Nothing`;
    `Manual` → `Toggle` when wanted.
- I/O: `reassert(reason)` reads the mode (Windows: `GetStdHandle(STD_INPUT_HANDLE)` + `GetConsoleMode` from the
  existing `windows-sys` `Win32_System_Console` feature), applies the action: `Reapply` = `enable_raw_mode()` then,
  when wanted, `execute!(stdout, EnableMouseCapture)`; `Toggle` = `DisableMouseCapture` (only if `EVER_ENABLED`)
  then `Reapply`. A Windows `Reapply` after a detected drift increments `FIXES`. Errors are swallowed (the next
  point tries again).
- I/O: `set_mouse(on: bool) -> io::Result<()>` for the `mouse on|off` command; `status() -> MouseStatus { wanted,
  console_mode: Option<u32>, fixes: u32 }` with `describe()` → e.g. `mouse on · console input 0x0098 · re-armed 2×
  this session` (Unix: `mouse on`).
- `enter_console()` enables capture when `WANTED` and sets `EVER_ENABLED`; `leave_console()` disables capture when
  `EVER_ENABLED` (not when the env var says so), so a runtime `mouse on` under `AGM_MOUSE=0` is still undone.

Call points (both loops):

| Point | Reason |
|---|---|
| `run_app` outer loop, after the refresh, before `draw` (also runs after every `Next::Restart`) | `Tick` |
| `AppAction::Refresh` (a command ran) and `Next::Restart` coming from a board command | `Command` |
| `Event::Resize` | `Resize` |
| `Next::Global` / `Next::Board` (screen switch) | `ScreenSwitch` |
| `mouse` command | `Manual` (via `set_mouse` / toggle) |
| `board::run_loop` (standalone `agm board`), after refresh / on resize | `Tick` / `Resize` |

Cost on Windows: one `GetConsoleMode` per refresh (1–2 s); `SetConsoleMode` only on drift. No VT output.

**C. User escape hatch: the `mouse` command** (app command line and the board's `:` bar, intercepted in
`board::app` before the shared dispatcher, like `layout reset`; not added to `TUI_COMMANDS`, so `--plain` is
unchanged):

- `mouse` → re-arm (toggle) and show `status().describe()` as an Ok note.
- `mouse off` → release capture (native terminal selection works without Shift); note `mouse off · type `mouse on`
  to re-enable`. Automatic re-arming stops (`WANTED = false`).
- `mouse on` → enable; also works when the app started with `AGM_MOUSE=0`.
- Anything else → `usage: mouse [on|off]`.

`AGM_MOUSE=0` keeps its meaning: start without capture. The `?` help gains a `mouse` line; the board help popup's
line becomes `Shift+drag selects text · AGM_MOUSE=0 or `mouse off` disables capture` (board help width stays ≤ 80;
the standalone `agm board` has no command bar, so it relies on the automatic re-arming).

### Approaches considered (mouse)

- **A only — null stdin for children** (draft layer 1). Fixes the known culprit but not a child that opens
  `CONIN$` itself, nor future spawns. Kept as layer A.
- **B — re-assert after every refresh/command** (draft layer 2, as a `TermControl` method). The loops do not hold
  the `TermGuard`, so a trait method has no caller; and an unconditional `EnableMouseCapture` every tick costs a
  `SetConsoleMode` per second and does not make conhost re-announce. Kept, reshaped as drift-checked re-apply in
  `board::mouse`.
- **C — spawn children with `CREATE_NO_WINDOW`** (no shared console at all). Strongest isolation, but every `git`
  and `hc` call would create a hidden console (extra conhost per call, tens of ms each, on every board open) and it
  changes how herdr's `hc` sees its environment. Rejected; revisit only if A+B prove insufficient.
- **D — also write VT `?1000h ?1002h ?1006h` on Windows.** Would cover a host that dropped tracking on its own.
  Unverifiable offline (depends on conhost passing DECSET through to herdr), and a crash between enable and the
  reset leaves the shell in mouse mode. Rejected for 0.8.2; the `mouse` status tells whether it is needed.

**Chosen:** A + B (drift-checked) + C (`mouse` command). Evidence-driven: the status output says which layer acted.

## Item 2 — One-line system summary

A one-row **top bar** above the main area. Its right part is the sys summary; its left part is the tab bar
(item 4).

Content, built by a pure function in `src/board/sysline.rs` from `data.snap.system: Option<SysStats>`:

```
● OK  cpu 23%  ram 61%  C: 78%
```

- Badge = verdict of the busiest of CPU and RAM, from one shared function `sysmon::load_verdict(cpu, ram)`
  (≥ 85 → `HIGH LOAD`, error colour; ≥ 60 → `BUSY`, warn colour; else `OK`, ok colour; no reading → `○ measuring…`,
  muted). The thresholds live once in `sysmon` (`LOAD_WARN_PCT = 60.0`, `LOAD_HIGH_PCT = 85.0`, `load_level(pct)`)
  and `dashboard::pct_color` / `dashboard::system_verdict` are refactored to use them (output unchanged).
- Figures: `cpu` = `cpu.usage_percent`, `ram` = `memory.used_percent`, disk = `fullest_disk()` with its `label()`
  (`C:`, `/`). Labels muted; each value coloured by `load_level` (ok / warn / error); missing value → `n/a` muted.
  `snap.system == None` → badge only (`○ measuring…`).
- Three forms, widest first: `Full` (badge + cpu + ram + disk), `NoDisk`, `Badge`. The badge is the summary, so it
  is the last thing to go (the draft dropped it first).
- ASCII mode: badge `[OK]`, `[BUSY]`, `[HIGH LOAD]`, `[..]`; same figures.
- Clicking the sys summary opens the `System` tab (full SYSTEM section). Navigation only.

## Item 3 — Working directory in Terminals

- New column `dir` with `short_dir(cwd, home, max_cells, ascii)` (pure, `src/board/dirlabel.rs`):
  1. `sanitize_one_line`, trim; empty → `-`.
  2. `\` → `/`; drop a trailing `/` (keep `/` and `C:/`).
  3. Home prefix → `~` (`~/proj`); compared ASCII-case-insensitively when the home starts with a drive letter
     (`C:`), case-sensitively otherwise; only at a component boundary (`/home/ab` is not under `/home/a`).
  4. Fits `max_cells` → done. Else `…/<parent>/<last>`, then `…/<last>`, then `…` + the right end of `<last>` cut on
     a character boundary (wide characters never split). ASCII mode uses `...`.
- Home comes from `dirs::home_dir()` once at app start into a new `GlobalState.home: Option<String>` (state, not
  data, so the existing `GlobalData { … }` literals do not change; render tests leave it `None`).
- Placement (display order): `name app model dir st ctx tok last task`.
- Width rule: the existing greedy pass is unchanged (`app model st ctx tok last`, so today's columns never lose
  room to `dir`); then `dir` takes the leftover width (after the `task` reserve) up to its cap, if at least 8 cells
  are left; `task` keeps the rest. Caps: 28 cells on the Overview, 60 on the Terminals tab (more room, full detail).
  A column that is `-` for every row is hidden, as today.
- `--plain`: unchanged; its `where` column already shows the herdr place or the folder name.

## Item 4 — View tabs

### Model

`src/board/topbar.rs`: `pub enum ViewTab { Overview, Section(Section) }` with `ViewTab::ALL` = `Overview`, then
`Section::ALL` in order: Quota, Usage, Terminals, Budgets, Inbox, System, Workflows, Messages (9 tabs; Messages gets
its own full-height tab). `GlobalState.tab: ViewTab`, starts on `Overview`, not persisted. (`ViewTab`, not `Tab`,
to avoid confusion with the Tab key and ratatui's `Tabs`.)

- `Overview` = today's screen exactly: the `view` sections, pinned Messages, drag-resizable borders, saved layout.
- Any other tab = that section alone on the whole main area (no Messages panel, no borders, no drag), focused, with
  its normal keys (↑↓ select or scroll, ⏎ open/show, `r`/`d` on Inbox, `s` on Terminals, PgUp/PgDn scroll by 5 when
  the Output panel is closed). Selections and scroll offsets are shared with the Overview (same `GlobalState`).

### Top bar layout

Shown when the frame has at least 12 rows and 20 columns; the main area starts one row lower. Below 12 rows there
is no bar (tabs still work by key/command; a single-section tab still renders). 12 keeps the existing 140×10 render
test meaning intact (the draft's 8 would have shrunk Messages there).

Tab slot text: the label; one space between slots; one leading space. The active slot is 2 cells wider: `[Label]`
in ASCII mode, ` Label ` in reversed accent colours + bold otherwise. Inactive labels muted. Sys summary
right-aligned with one trailing space, at least 2 cells after the last tab.

Label sets: `Full` (`Overview Quota Usage Terminals Budgets Inbox System Workflows Messages`, bar width 73),
`Compact` (`Over Quota Usage Terms Budg Inbox Sys Flows Msgs`, 51), `Numbered` (digits `1`–`9`, active slot
`n Compact`, about 26).

Pure planner `plan_top_bar(width, active, ascii, sys: SysWidths) -> TopBar` picks the first combination that fits:
`Full+Full`, `Full+NoDisk`, `Compact+Full`, `Compact+NoDisk`, `Compact+Badge`, `Numbered+Badge`, `Numbered+none`;
if even that is too wide, numbered slots past the right edge are dropped. It returns each slot's `(tab, x, width)`
and the sys `x` and form, so drawing and the hit map use the same numbers.

At 110 columns (typical herdr pane), Overview active (`[ ]` marks the highlighted slot):

```
 [Overview] Quota Usage Terminals Budgets Inbox System Workflows Messages      ● OK  cpu 23%  ram 61%  C: 78%
╭ Quota ──────────────────────────────────────╮╭ Terminals (3 agents · 1 shell) ─────────────────────────────╮
```

Same width, Terminals tab active, high load (disk figure dropped to fit, badge kept):

```
 Overview Quota Usage [Terminals] Budgets Inbox System Workflows Messages      ● HIGH LOAD  cpu 91%  ram 100%
╭ Terminals (3 agents · 1 shell) ────────────────────────────────────────────────────────────────────────────╮
│   name        app       model                 dir                          st    ctx        tok   last      │
│ ▸ ● w-login-7 opencode  deepseek-v4-pro high  D:/Project/agmag.wt/login-7  work  ███░ 50%   340k  → QUESTION│
│   ● t1q       codex     gpt-6.1-sol high      ~/Project/agmag              work  ████ 58%  21.2M  ← ASSIGN  │
```

At 80 columns, Overview active:

```
 [Over] Quota Usage Terms Budg Inbox Sys Flows Msgs      ● OK  cpu 23%  ram 61%
```

At 40 columns: ` 1 2 3 [4 Terms] 5 6 7 8 9         ● OK`.

(The table rows are illustrative; widths follow the column rules above.)

### Switching

- Mouse: left click on a tab slot (hit target `HitPanel::Tab(ViewTab)`), or on the sys summary (opens `System`).
  Clicks on the bar are ignored while a popup or the Output panel is open (both stay modal, as today). The wheel
  does nothing on the bar.
- Keys: `[` / `]` previous / next tab (wrapping) when a panel has focus **or the command line is empty** (focus
  starts on the command line, so the draft's "not on the command line" would have made the keys useless at start;
  no command starts with a bracket). `1`–`9` jump to tab n when a panel has focus (a digit typed on a panel used to
  start a command line; no command starts with a digit). `Esc` returns to Overview when no popup, no Output panel and
  an empty command line.
- Command `tab <name>`: names `overview quota usage terminals budgets inbox system workflows messages`, any unique
  prefix (every first letter is already unique: `tab t`, `tab w`) or a digit `1`–`9`. `tab` alone → note listing the
  tabs and the active one. Unknown → error note with the list. Intercepted in `board::app` like `layout reset`
  (app-only, not in `TUI_COMMANDS`); from the board's `:` bar it returns to the global screen on that tab.
- `view …` with arguments still picks the Overview sections (and saves them) and switches to Overview. `view`
  alone only reports, no switch.
- Switching to a section tab focuses that panel; switching to Overview keeps the focus if that panel is visible
  there, otherwise the command line. `GlobalState::sync` and Tab-key cycling use the panels of the active tab.

### Interactions

- Layout overrides (drag ratios) apply only on Overview; single-section tabs neither record borders nor read the
  override. Ratios are fractions of the section area, so the one row the bar takes does not invalidate saved
  layouts. `layout reset` works from any tab (it resets the Overview).
- Output overlay: drawn over the lower half of the main area on every tab, modal as today.
- Board screen: unchanged; leaving it returns to the tab that was active.
- `AGM_ASCII=1`: brackets for the active tab, `[OK]` badges, `...` in `dir`; no box-drawing characters added.
- Footer help line unchanged (it must fit 100 columns); the `?` help gets a tabs line and a mouse line, each ≤ 100
  characters.
- Hit map: tab slots and the sys rect are `HitPanel::Tab(..)` panels at row 0; `content_area` (sections only) and
  `clip_hit_map` (Output band) are unaffected.

### Approaches considered (tab bar)

- **Ratatui `Tabs` widget in a bordered header.** Easy to draw, but it does not report slot positions (the hit map
  needs them), cannot share a row with the sys summary, and a bordered header costs 3 rows. Rejected.
- **Tabs replace `view`** (each tab a saved overview layout). Bigger change, breaks muscle memory and the saved
  `tui_view` setting. Rejected.
- **One-row top bar with a pure planner (chosen).** One row; positions computed once and shared by drawing and hit
  testing; degrades by a fixed ladder; the Overview stays exactly as configured.

## Item 5 — deferred, door kept open

`ViewTab` is an enum with room for a future `Board` (or `Projects`) tab; the top bar planner takes any tab list; the
board screen is untouched. Nothing here changes `Screen::Board`, `BoardState` or `board::view`.

## Calls made by the author

1. Mouse fix = null stdin for spawned children + drift-checked re-apply at fixed points + `mouse [on|off]` command
   with a status line. No VT mouse writes on Windows, no `CREATE_NO_WINDOW`.
2. Automatic re-arming never fights the user: after `mouse off` nothing re-enables capture until `mouse on`.
3. No dedicated key for re-arming (a dead mouse still leaves the keyboard; typing `mouse` is enough).
4. Top bar at row 0 only when the frame has ≥ 12 rows and ≥ 20 columns.
5. Sys summary drops disk first, then the CPU/RAM figures; the verdict badge stays longest.
6. Clicking the sys summary opens the System tab.
7. `dir` shows the cwd (not herdr's place); home → `~`; shortened from the left; takes leftover width after today's
   columns; cap 28 on Overview, 60 on the Terminals tab. `--plain` unchanged.
8. Nine tabs: Overview + all eight sections, Messages included.
9. Compact labels `Over Quota Usage Terms Budg Inbox Sys Flows Msgs`; numbered labels below that.
10. Keys `[` `]` (panel focus or empty command line), `1`–`9` (panel focus), `Esc` back to Overview; command
    `tab <name|prefix|digit>`; `view …` switches to Overview.
11. `tab` and `mouse` are app-only commands (not in `TUI_COMMANDS`; `--plain` says "unknown command").
12. Active tab not persisted; the app always starts on Overview.
13. Tab clicks are blocked while a popup or the Output panel is open (consistent with the existing modal rule).
14. The board screen keeps its own layout (no top bar) in this release.

## Open questions for the user

None blocks the build. One follow-up depends on field data: if clicks die again while `mouse` reports
`console input 0x0098` (healthy), the host (herdr) dropped mouse tracking on its own; tell us, and approach D (VT
re-send on Windows) is the next step.

## Corrections to the draft plan (`2026-12-01-tui-ux-mouse-tabs.md`)

1. `hc` (`HcCli::call`) and `git` use `.output()`, which already gives the child a null stdin; they do not inherit
   the console stdin. The TUI refresh never calls `hc` at all (it reads the DB); `hc` runs only for commands.
2. `hc events` (`ops::daemon_loop`), `agy`, `codex` and the OpenCode usage poller are not TUI children (daemon /
   `agm quota --refresh`).
3. The real inherited-stdin TUI child is `opencode api GET /api/model` from `ModelCatalog::cached()` (via
   `Config::context_window` in the snapshot), run through `cmd.exe` for the `.cmd` shim and killed on timeout.
4. A `TermControl::reassert_mouse` method has no caller (the loops do not hold the guard); replaced by
   `board::mouse` with pure decision functions and drift detection.
5. Re-sending identical capture every tick does not re-announce mouse tracking to the host; re-apply on drift,
   toggle on demand.
6. Top bar threshold 8 rows → 12 (8 would break `top_pair_floor_is_one_panel_and_cap_does_not_squeeze_messages`).
7. `dir` "after `model` in the optional list" would take room from `st ctx tok last` (they are tried in list
   order) → leftover pass after the existing columns.
8. `[`/`]` "when focus is not on the command line" → also on an empty command line (focus starts there).
9. Sys summary dropped the badge first → the badge stays longest.
10. Two-letter short labels (`Ov Qu …`) → readable compact words, then numbers.
11. `--plain` `dir`: not needed; `where` already shows the location.
12. Two existing render tests read `row_text(&buf, 0)` as the panel top row; they must look the row up instead.

## Testing

- Pure functions with unit tests: `console_mode_drifted`, `reassert_action`, `MouseStatus::describe`,
  `short_dir`, `sysmon::load_level` / `load_verdict`, `sys_line` (+ widths), `ViewTab::parse` / `next` / `prev` /
  `from_digit`, `plan_top_bar`, the app-command parser.
- State tests (`GlobalState`): `[`/`]`/digits/`Esc`, click on a tab and on the sys rect, modal blocking, focus on
  switch, `sync` with a single-section tab, PgUp/PgDn scrolling.
- Render tests at fixed sizes (TestBackend): top bar at 110×30 and 80×24 (labels, sys text, highlighted slot),
  no bar at 140×10, single-section tab fills the main area at 110×30, `dir` column at 140×40 (Overview) and 110×30
  (Terminals tab), ASCII mode has no box-drawing characters.
- App tests: `tab` / `mouse` commands through `handle_global_key` and the board bar, `view` switches to Overview,
  help lines ≤ 100 characters.
- Source test: no `Command::new` in `src/` without `.stdin(` or `.output()`.
- Manual (Windows, herdr pane, after the release build): mouse works for 10+ minutes with OpenCode terminals open;
  `mouse` shows the mode and the re-arm count; `mouse off` gives native selection; `mouse on` brings clicks back;
  exit leaves the shell with normal selection and Ctrl+C.
