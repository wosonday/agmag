# agm 0.8.2 — TUI UX: reliable mouse, sys line, terminal dir, view tabs — implementation plan

> For the implementing agent: work task by task in the wave order below. Each task is one commit on `feat/tui-ux`.
> Write the listed failing tests first, run them and watch them fail, implement, then run the gates. Do not start a
> task whose dependencies are not merged and green. Steps use checkbox (`- [ ]`) syntax.

**Prerequisite:** `agm --version` prints `agm 0.8.1`; branch `feat/tui-ux` from `main` at `c26b8d1` or later.

**Goal:** agm 0.8.2 — mouse capture that survives child processes and can be re-armed with `mouse`; a one-line
system summary; a `dir` column in Terminals; a clickable tab bar (`Overview` + one tab per section) with keys and a
`tab` command.

**Design (normative):** `docs/superpowers/specs/2026-12-01-tui-ux-design.md`. Where this plan and the design
disagree, the design wins; report the conflict in the commit message. The design lists the calls made by the author:
implement them as written.

**Tech stack:** Rust 2024, ratatui 0.30 (crossterm 0.29 re-exported as `ratatui::crossterm`), `unicode-width`,
`dirs`, `windows-sys` 0.61 (`Win32_System_Console` already enabled), `libc` (unix). No new crate.

## Global constraints (apply to every task)

- No new dependency; `Cargo.toml` dependency tables unchanged (only `version`, in Task 12). Must build `--offline`.
- After every task, all three must pass from the worktree root:
  ```
  cargo fmt --check
  cargo clippy --offline --all-targets -- -D warnings
  cargo test --offline --no-fail-fast
  ```
- Never weaken `actions::authorize`; add no call to `Hc::kill`, `Hc::interrupt`, `actions::kill`,
  `actions::interrupt`, `execute_cleanup_batch`. The mouse (tabs, sys line) only navigates: it never dispatches a
  command, confirms a popup, sends or kills. The existing tests `overview_mouse_never_dispatches_or_confirms` and
  `overview_mouse_never_confirms_a_popup` (`src/board/app.rs`) must stay green unchanged.
- `agm tui --plain` and `agm board` keep working; `TUI_COMMANDS` in `src/dashboard.rs` is not changed (the new
  `tab` and `mouse` commands are app-only).
- The console must be restored on every exit path, including after a runtime `mouse on|off`.
- Line endings: new files LF. `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are CRLF and must stay CRLF; every other
  touched file is LF. Check `git ls-files --eol <changed files>`; `git diff --stat` must show no whole-file rewrite.
  If you edit with a script, write with `newline=''` (Python) or use an editor that keeps endings.
- Render tests use `ratatui::backend::TestBackend` at fixed sizes, like `tests/global_view_test.rs`.
- Existing tests stay green and unmodified unless the task says which ones to change and why; list every modified
  existing test in the commit message.
- Commit message: `feat(tui-ux): task N - <title>` (release: `chore(release): agm 0.8.2`); end with the attribution
  line your session requires.
- Worker tiers: `cheap` = free OpenCode model (small, local, low-risk); `codex` = core state / event loop / hit map /
  process spawn. If a `cheap` task fails its gates twice, hand it to `codex`.

## Review focus

1. Task 1: no spawned child in `src/` inherits the console stdin; `codex_quota` keeps its piped stdin.
2. Task 2: `leave_console` disables capture whenever it was ever enabled (also after `mouse on` under
   `AGM_MOUSE=0`); re-arming never turns capture on after `mouse off`; the Windows tick path does at most one
   `GetConsoleMode` and calls `SetConsoleMode` only on drift.
3. Task 9: a click on a tab or the sys rect only changes `state.tab`/focus; popups and the Output panel stay modal.
4. Task 10: Overview rendering is unchanged except for the one-row shift; single-section tabs record no borders.
5. Task 11: `tab`/`mouse` never reach `tui_cmd::dispatch`; `view …` switches to Overview.

## Task overview

| # | Title | Tier | Wave | Depends on | Files (main) |
|---|---|---|---|---|---|
| 0 | Module scaffolding | cheap | 0 | — | `src/board/mod.rs`, 5 new files |
| 1 | Children never inherit the console stdin | codex | 1 | 0 | `src/opencode_models.rs`, `src/opencode_quota.rs`, `src/ops.rs`, `tests/spawn_stdin_test.rs`, `tests/opencode_models_test.rs` |
| 2 | Console mouse keeper and re-assert points | codex | 1 | 0 | `src/board/mouse.rs`, `src/board/mod.rs`, `src/board/app.rs` |
| 3 | `short_dir` | cheap | 1 | 0 | `src/board/dirlabel.rs` |
| 4 | Shared load thresholds | cheap | 1 | 0 | `src/sysmon.rs`, `src/dashboard.rs`, `tests/sysmon_test.rs` |
| 5 | `ViewTab` and the top-bar planner | cheap | 1 | 0 | `src/board/topbar.rs` |
| 6 | `dir` column in Terminals | cheap | 2 | 3 | `src/board/global_view.rs`, `src/board/global.rs`, `src/board/app.rs`, `tests/global_view_test.rs` |
| 7 | Sys line builder | cheap | 2 | 4 | `src/board/sysline.rs` |
| 8 | `mouse` command | codex | 2 | 2 | `src/board/appcmd.rs`, `src/board/app.rs`, `src/board/view.rs` |
| 9 | Tab state, keys and clicks | codex | 3 | 5, 6, 8 | `src/board/global.rs`, `tests/global_view_test.rs` |
| 10 | Top bar and single-section rendering | codex | 3 | 6, 7, 9 | `src/board/global_view.rs`, `tests/global_view_test.rs` |
| 11 | `tab` command, `view` → Overview, Esc, help | codex | 3 | 8, 10 | `src/board/appcmd.rs`, `src/board/app.rs` |
| 12 | Release 0.8.2 | cheap | 4 | all | `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`, `README.md` |

**Parallel groups.** Wave 0 alone. Wave 1: tasks 1, 2, 3, 4, 5 in parallel (disjoint files; only task 2 touches
`app.rs`/`mod.rs`). Wave 2: tasks 6, 7, 8 in parallel; tasks 6 and 8 both edit `src/board/app.rs` in different
places (6: one line in `run_app`; 8: `AppAction`, `handle_global_key`, `OVERVIEW_HELP`, the loop arm and
`run_board_dispatch`); merge 6 first, then rebase 8. Wave 3 is **sequential**: 9 → 10 → 11 (same files). Wave 4:
task 12 last.

---

### Task 0: Module scaffolding

**Tier:** cheap. **Files:** create `src/board/mouse.rs`, `src/board/topbar.rs`, `src/board/sysline.rs`,
`src/board/dirlabel.rs`, `src/board/appcmd.rs` (each only a `//!` doc line); modify `src/board/mod.rs` (add
`pub mod appcmd; pub mod dirlabel; pub(crate) mod mouse; pub mod sysline; pub mod topbar;` in alphabetical order with
the existing `pub mod` lines).

Doc lines: mouse — "Console mouse capture: drift detection, re-arming and the `mouse` command's state.";
topbar — "View tabs and the pure layout of the one-row top bar."; sysline — "One-line machine summary for the
top bar. No I/O."; dirlabel — "Short working-directory labels for the Terminals table. No I/O."; appcmd —
"Commands handled by the full-screen app itself, before the shared dispatcher."

- [ ] No tests (empty modules). **Verify:** the three gates.
- **Done:** five LF files exist, `src/board/mod.rs` declares them, gates green.

### Task 1: Children never inherit the console stdin

**Tier:** codex. **Files:** modify `src/opencode_models.rs` (`load_with`), `src/opencode_quota.rs` (`fetch_with`),
`src/ops.rs` (`daemon_loop`, the `hc events` spawn); create `tests/spawn_stdin_test.rs`; extend
`tests/opencode_models_test.rs`.

- [ ] **Tests first:**
  - `tests/opencode_models_test.rs::load_with_gives_the_child_a_closed_stdin`: fake CLI body that fails when stdin
    is a console/TTY and otherwise prints the OK catalog. Unix: `if [ -t 0 ]; then exit 3; fi` then
    `OK_CATALOG_BODY_UNIX`. Windows: `set /p X=` (returns at once on a NUL stdin, blocks on a console until the 5 s
    deadline) then `OK_CATALOG_BODY`. Assert `load_with` is `Ok` and `context("opencode-go/fixture-kimi") ==
    Some(1_000_000)`. (When the test runner's own stdin is already null, as in CI, the test cannot fail; the source
    test below is the regression guard there. Say so in a comment.)
  - `tests/spawn_stdin_test.rs::spawned_children_never_inherit_stdin`: walk `src/**/*.rs`; for each file cut the
    text at the first line starting with `#[cfg(test)]`; for every `Command::new(` occurrence take the text from it
    to the end of its enclosing function (the next line whose trimmed text starts with `fn `, `pub fn `,
    `pub(crate) fn ` or `#[`, or 80 lines, whichever comes first). This covers both the chained builder and the
    `let mut cmd = Command::new(..); …; cmd.output()` pattern (`src/ask.rs`, `src/workflow/gate.rs`). Assert the text
    contains `.stdin(` or `.output()`. On failure print `file:line`. Before the fix this fails for
    `opencode_models.rs`, `opencode_quota.rs` and `ops.rs`.
- [ ] **Implement:** add `.stdin(Stdio::null())` to the three `.spawn()` builders (before `.stdout(…)`). Do not
  touch `codex_quota.rs` (piped stdin on purpose) or any `.output()` call. Keep every timeout/kill line unchanged.
- [ ] **Verify:** `cargo test --offline --test opencode_models_test --test spawn_stdin_test`, then the gates.
- **Done:** the two tests pass; `rg -n "Command::new" src` shows every non-test site with `.stdin(` or `.output()`.

### Task 2: Console mouse keeper and re-assert points

**Tier:** codex. **Files:** `src/board/mouse.rs`, `src/board/mod.rs` (`enter_console`, `leave_console`, `run_loop`),
`src/board/app.rs` (`run_app` loop only).

**Symbols (all in `src/board/mouse.rs`):**

```rust
pub(crate) const CONSOLE_PROCESSED_INPUT: u32 = 0x0001;
pub(crate) const CONSOLE_LINE_INPUT: u32 = 0x0002;
pub(crate) const CONSOLE_ECHO_INPUT: u32 = 0x0004;
pub(crate) const CONSOLE_MOUSE_INPUT: u32 = 0x0010;
pub(crate) const CONSOLE_QUICK_EDIT: u32 = 0x0040;
pub(crate) const CONSOLE_VT_INPUT: u32 = 0x0200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reassert { Tick, Command, Resize, ScreenSwitch, Manual }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseAction { Nothing, Reapply, Toggle }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseStatus { pub wanted: bool, pub console_mode: Option<u32>, pub fixes: u32 }

pub(crate) fn console_mode_drifted(mode: u32, mouse_wanted: bool) -> bool;
pub(crate) fn reassert_action(reason: Reassert, windows: bool, drifted: Option<bool>, wanted: bool) -> MouseAction;
impl MouseStatus { pub fn describe(&self) -> String; }
pub(crate) fn init_from_env(env_value: Option<&str>); // WANTED = super::mouse_enabled(env_value)
pub(crate) fn wanted() -> bool;
pub(crate) fn enable_on_enter() -> io::Result<()>;    // EnableMouseCapture iff WANTED; sets EVER_ENABLED
pub(crate) fn disable_on_leave() -> io::Result<()>;   // DisableMouseCapture iff EVER_ENABLED
pub(crate) fn reassert(reason: Reassert);             // errors swallowed
pub(crate) fn rearm() -> io::Result<()>;              // Manual: toggle when wanted
pub(crate) fn set_mouse(on: bool) -> io::Result<()>;
pub(crate) fn status() -> MouseStatus;
fn console_input_mode() -> Option<u32>;               // windows: GetStdHandle(STD_INPUT_HANDLE)+GetConsoleMode; else None
```

Statics: `WANTED: AtomicBool`, `EVER_ENABLED: AtomicBool`, `FIXES: AtomicU32` (Relaxed ordering is enough).

- [ ] **Tests first** (unit tests in `src/board/mouse.rs`):
  - `drift_detects_cooked_quickedit_vt_and_lost_mouse`: `console_mode_drifted(0x0098, true) == false`;
    `(0x01F7, true)` (cooked + QuickEdit) → true; `(0x0098 & !0x0010, true)` → true; `(0x0098 | 0x0040, true)` →
    true; `(0x0098 | 0x0200, true)` → true; `(0x0000, false)` → false; `(0x0007, false)` → true;
    `(0x0040, false)` → false (QuickEdit is fine when the mouse is off).
  - `reassert_action_table`: Windows — `(Tick, true, Some(true), true)` → `Reapply`; `(Tick, true, Some(false),
    true)` → `Nothing`; `(Tick, true, None, true)` → `Nothing`; `(Command, true, None, true)` → `Reapply`;
    `(Resize, true, Some(false), true)` → `Nothing`; `(Manual, true, Some(false), true)` → `Toggle`;
    `(Manual, true, Some(false), false)` → `Reapply`; `(Tick, true, Some(true), false)` → `Reapply`. Unix —
    `(Tick, false, None, true)` → `Nothing`; `(Command|Resize|ScreenSwitch, false, None, true)` → `Reapply`;
    `(Command, false, None, false)` → `Nothing`; `(Manual, false, None, true)` → `Toggle`.
  - `describe_texts`: `{wanted: true, console_mode: Some(0x98), fixes: 2}` → `mouse on · console input 0x0098 ·
    re-armed 2 times this session`; fixes 0 → `mouse on · console input 0x0098`; `{true, None, 0}` → `mouse on`;
    `{false, _, _}` starts with `mouse off` and contains `mouse on` (the hint).
  - Keep `mouse_enabled_respects_env` in `src/board/mod.rs` unchanged.
- [ ] **Implement:**
  - `mouse.rs` as specified in the design §Item 1 B. `Reapply` = `crossterm::terminal::enable_raw_mode()` then, when
    `wanted()`, `execute!(io::stdout(), EnableMouseCapture)` + `EVER_ENABLED = true`. `Toggle` =
    `execute!(io::stdout(), DisableMouseCapture)` when `EVER_ENABLED`, then `Reapply`. `reassert` on Windows reads
    the mode once, computes `drifted`, and increments `FIXES` when it re-applies because of a detected drift.
    `set_mouse(false)` = `WANTED = false` + `DisableMouseCapture` when `EVER_ENABLED`; `set_mouse(true)` =
    `WANTED = true` + `Reapply`.
  - `mod.rs`: `enter_console()` calls `mouse::init_from_env(std::env::var("AGM_MOUSE").ok().as_deref())`, then
    `enable_raw_mode()`, `execute!(EnterAlternateScreen, Hide)`, then `mouse::enable_on_enter()`.
    `leave_console()` = `execute!(Show)`, `mouse::disable_on_leave()`, `execute!(LeaveAlternateScreen)`,
    `disable_raw_mode()`; combine the results as today (first error wins, every step still runs).
  - Re-assert points: in `app::run_app`, `mouse::reassert(Reassert::Tick)` after the refresh block and before the
    first `draw` of each outer iteration; `Reassert::Command` in the `AppAction::Refresh` arm (after
    `global.refresh`) and in every `Next::Restart` arm before `break` (a board action or command ran);
    `Reassert::Resize` in the `Event::Resize` arm before drawing; `Reassert::ScreenSwitch` in
    both `Next::Global` and `Next::Board` arms (key and mouse) before `break`. In `board::run_loop`:
    `Reassert::Tick` after `screen.refresh`, `Reassert::Resize` in the resize arm.
- [ ] **Verify:** `cargo test --offline --lib board::mouse`, then the gates. `rg -n "mouse::reassert" src/board`
  shows 6+ call sites in `app.rs` and 2 in `mod.rs`.
- **Done:** tests green; `AGM_MOUSE=0` still starts without capture; no VT mouse write on Windows; no new
  `unsafe` outside `console_input_mode` (with a `// SAFETY:` comment like `src/tui.rs::console_size`).

### Task 3: `short_dir`

**Tier:** cheap. **Files:** `src/board/dirlabel.rs`.

**Symbol:** `pub fn short_dir(cwd: &str, home: Option<&str>, max_cells: usize, ascii: bool) -> String` (rules in the
design §Item 3; use `crate::dashboard::sanitize_one_line` and `unicode_width`).

- [ ] **Tests first** (unit tests in the module):
  - `empty_is_dash`: `short_dir("", None, 28, false) == "-"`, also `"   "`.
  - `backslashes_and_trailing_slash`: `short_dir("D:\\Project\\agmag.wt\\tui-ux\\", None, 28, false) ==
    "D:/Project/agmag.wt/tui-ux"`; `"/"` stays `"/"`; `"C:\\"` → `"C:/"`.
  - `home_becomes_tilde`: `("C:\\Users\\Thanh\\proj", Some("c:\\users\\thanh"))` → `"~/proj"`; equal to home →
    `"~"`; `("/home/a/x", Some("/home/a"))` → `"~/x"`; `("/home/ab/x", Some("/home/a"))` → `"/home/ab/x"`;
    `("/Home/a/x", Some("/home/a"))` → unchanged (case-sensitive without a drive letter).
  - `shortens_from_the_left`: `("D:/Project/agmag.wt/tui-ux", None, 20, false)` → `"…/agmag.wt/tui-ux"`;
    width 10 → `"…/tui-ux"`; width 5 → `"…i-ux"`; ASCII width 10 → `".../tui-ux"`.
  - `wide_chars_never_split`: `("C:/dự-án/漢字漢字", None, 7, false)` → `"…字漢字"`; every result's display width
    is `<= max_cells` for `max_cells` in `1..=30` (loop).
  - `hostile_text_is_sanitized`: a cwd containing `\x1b[31m` and `\n` yields no control characters.
  - `max_zero_is_empty`: `short_dir("D:/x", None, 0, false) == ""`.
- [ ] **Implement** the function (private helpers allowed).
- [ ] **Verify:** `cargo test --offline --lib board::dirlabel`, then the gates.
- **Done:** tests green; function pure (no env, no fs).

### Task 4: Shared load thresholds

**Tier:** cheap. **Files:** `src/sysmon.rs`, `src/dashboard.rs`, `tests/sysmon_test.rs`.

**Symbols (in `src/sysmon.rs`):**

```rust
pub const LOAD_WARN_PCT: f64 = 60.0;
pub const LOAD_HIGH_PCT: f64 = 85.0;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load { Ok, Busy, High }
pub fn load_level(pct: f64) -> Load;                               // >= 85 High, >= 60 Busy, else Ok
pub fn load_verdict(cpu: Option<f64>, ram: Option<f64>) -> Option<Load>; // level of the max of the present values
```

- [ ] **Tests first** (`tests/sysmon_test.rs`): `load_level_thresholds` (59.9 → Ok, 60.0 → Busy, 84.9 → Busy,
  85.0 → High, 100.0 → High); `load_verdict_uses_the_busiest` (`(Some(10.0), Some(70.0))` → `Some(Busy)`,
  `(Some(90.0), None)` → `Some(High)`, `(None, None)` → `None`).
- [ ] **Implement:** the symbols; `dashboard::pct_color` maps `load_level`; `dashboard::system_verdict` maps
  `load_verdict` (`None` → `○ UNKNOWN`, `Ok/Busy/High` → today's badges and advice). No literal `60.0`/`85.0` left
  in those two functions.
- [ ] **Verify:** `cargo test --offline --test sysmon_test --test dashboard_test`, then the gates.
- **Done:** dashboard output byte-identical (existing dashboard tests unchanged and green).

### Task 5: `ViewTab` and the top-bar planner

**Tier:** cheap. **Files:** `src/board/topbar.rs`.

**Symbols:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewTab { Overview, Section(Section) }
impl ViewTab {
    pub const ALL: [ViewTab; 9];               // Overview, then Section::ALL in order
    pub fn name(self) -> &'static str;          // "overview" | Section::name()
    pub fn label(self, set: LabelSet) -> &'static str; // Full / Compact labels from the design
    pub fn index(self) -> usize;                // position in ALL
    pub fn next(self) -> ViewTab;               // wraps
    pub fn prev(self) -> ViewTab;               // wraps
    pub fn from_digit(c: char) -> Option<ViewTab>; // '1'..='9'
    pub fn parse(arg: &str) -> Result<ViewTab, String>; // trim, case-insensitive; digit; exact name; unique prefix
    pub fn names() -> String;                   // "overview|quota|…|messages"
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSet { Full, Compact, Numbered }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SysForm { Full, NoDisk, Badge }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SysWidths { pub full: u16, pub no_disk: u16, pub badge: u16 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabSlot { pub tab: ViewTab, pub x: u16, pub width: u16, pub text_label: &'static str }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopBar { pub labels: LabelSet, pub slots: Vec<TabSlot>, pub sys: Option<(SysForm, u16)> } // (form, x)
pub fn slot_text(tab: ViewTab, set: LabelSet, active: bool, ascii: bool) -> String;
pub fn plan_top_bar(width: u16, active: ViewTab, ascii: bool, sys: SysWidths) -> TopBar;
```

`slot_text`: inactive Full/Compact → the label; inactive Numbered → the digit; active → `[label]` (ASCII) or
` label ` (otherwise), where the Numbered active label is `"<digit> <compact>"`. Slot `x` starts at 1, slots are
separated by one space. Sys `x = width - 1 - sys_width`; it must leave at least 2 cells after the last slot. Ladder
and fallback exactly as in the design §Top bar layout. `text_label` holds the label without padding (for tests).

- [ ] **Tests first** (unit tests in the module):
  - `all_has_nine_tabs_in_order`, `next_prev_wrap` (Overview.prev() == Messages), `from_digit` (`'1'` Overview,
    `'4'` Terminals, `'9'` Messages, `'0'`/`'a'` None).
  - `parse_names_prefixes_digits`: `"terminals"`, `"T"`, `"w"`, `"4"`, `" Inbox "` parse; `""` → Err containing
    `usage: tab`; `"x"` → Err containing `unknown tab` and `ViewTab::names()`.
  - `plan_110_full_everything`: width 110, active Overview, sys `{full: 30, no_disk: 22, badge: 4}` → `Full`,
    `Some((SysForm::Full, 79))`, first slot `x == 1`, `width == 10`, last slot ends at 73.
  - `plan_110_high_load_drops_disk`: sys `{full: 40, no_disk: 31, badge: 11}` → `Full`, `NoDisk`.
  - `plan_80_compact_no_disk`: width 80, sys `{30, 22, 4}` → `Compact`, `NoDisk`, sys x 57.
  - `plan_40_numbered_badge`: width 40, active Terminals → `Numbered`, `Badge`, active slot text `" 4 Terms "`.
  - `plan_never_overlaps`: for widths 1..=200 and every active tab and two sys width sets, slots do not overlap,
    every slot ends `<= width`, and the sys x is `>= last slot end + 2` when present.
  - `ascii_active_slot_uses_brackets`: `slot_text(Overview, Full, true, true) == "[Overview]"`.
- [ ] **Implement.** Pure, no ratatui types except none (u16 coordinates only).
- [ ] **Verify:** `cargo test --offline --lib board::topbar`, then the gates.
- **Done:** tests green; design mockup strings at 110/80/40 reproduce from `slot_text` + planner (add a test
  `mockups_match_the_design` that joins the slot texts with spaces and compares the tab part of the three mockup
  lines in the design).

### Task 6: `dir` column in Terminals

**Tier:** cheap. **Files:** `src/board/global.rs` (`GlobalState.home`), `src/board/global_view.rs`
(`draw_terminals`, `Ctx.dir_cap`), `src/board/app.rs` (`run_app`: one line), `tests/global_view_test.rs`.

**Symbols:** `pub home: Option<String>` on `GlobalState` (doc: "User home for `~` in the dir column; set once at
start, `None` in tests"), initialised to `None` in `GlobalState::new`; `Ctx { …, dir_cap: usize }` with
`pub(crate) const DIR_CAP_OVERVIEW: usize = 28;`, `pub(crate) const DIR_CAP_TAB: usize = 60;`, `const DIR_MIN:
usize = 8;`. Every `Ctx { … }` literal in `global_view.rs` (`draw_global`, `draw_output_overlay`,
`draw_confirm_popup`, `test_ctx`) sets `dir_cap: DIR_CAP_OVERVIEW`.

- [ ] **Tests first** (`tests/global_view_test.rs`):
  - `terminals_dir_column_uses_leftover_width`: `data(&[Section::Terminals])`, one `terminal("t1","worker-one")`
    (cwd `D:/p/agmag`), render 140×40 → the header row contains the token `dir` and a row contains `D:/p/agmag`;
    the header order is `name app model dir st ctx tok last task`.
  - `terminals_dir_hidden_when_every_cwd_is_empty`: same with `cwd = ""` → no `dir` header token.
  - `terminals_dir_never_steals_existing_columns`: `data(&Section::DEFAULT)` + quota + terminal, render 150×40 →
    the header still has `name app model st ctx tok task` (the assertion of `terminals_gets_remaining_width`), and
    if `dir` is present the `D:/p` text appears in the same row as `worker-1`.
  - `terminals_dir_is_shortened_not_wrapped`: cwd `D:/Project/agmag.wt/a-very-long-worktree-name/sub` at 110×30
    stacked → the visible dir cell starts with `…/` and the row is one line.
  - `dir_column_ascii_mode`: ASCII render shows `.../` instead of `…/` for the long cwd.
- [ ] **Implement** per design §Item 3 width rule: keep the existing greedy loop; afterwards, when
  `has_data("dir")`, compute `left = width - columns_width(current) - reserve - 1`; if `left >= DIR_MIN` push
  `("dir", min(left, content width of short labels at ctx.dir_cap))`; render the cell with `short_dir(&t.cwd,
  state.home.as_deref(), col_width, ctx.ascii)`; reorder the final `columns` to the display order before building
  header/cells. `run_app`: after `GlobalState::new`, `state.home = dirs::home_dir().map(|p|
  p.to_string_lossy().into_owned());`.
- [ ] **Verify:** `cargo test --offline --test global_view_test`, then the gates.
- **Done:** new tests green; all existing `global_view_test` tests unchanged and green.

### Task 7: Sys line builder

**Tier:** cheap. **Files:** `src/board/sysline.rs`.

**Symbols:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone { Muted, Ok, Warn, Error }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysSpan { pub text: String, pub tone: Tone, pub bold: bool }
pub fn sys_line(sys: Option<&SysStats>, form: SysForm, ascii: bool) -> Vec<SysSpan>;
pub fn sys_widths(sys: Option<&SysStats>, ascii: bool) -> SysWidths; // display widths of the three forms
pub fn spans_width(spans: &[SysSpan]) -> u16;
```

Format (design §Item 2): badge (`● OK` / `● BUSY` / `● HIGH LOAD` / `○ measuring…`; ASCII `[OK]` / `[BUSY]` /
`[HIGH LOAD]` / `[..]`, bold, tone from `sysmon::load_verdict`: Ok/Warn/Error, Muted for none), then for each
figure two spaces, a muted label (`cpu`, `ram`, disk `label()` sanitized) + space + value `NN%` (tone from
`load_level`) or `n/a` (Muted). `NoDisk` omits the disk figure; `Badge` is the badge alone; `sys == None` is
`○ measuring…` for every form.

- [ ] **Tests first:** `full_line_text` (cpu 23, ram 61, disk C: 78 → concatenated text `● OK  cpu 23%  ram 61%  C:
  78%`, width 30, tones Ok on the badge and every value); `high_load_tones` (cpu 91 → badge `● HIGH LOAD` Error, cpu
  value Error, ram 61 Warn); `missing_values_are_na_muted`; `no_stats_is_measuring` (every form);
  `ascii_badges`; `widths_match_spans` (`sys_widths` equals `spans_width(sys_line(..))` for the three forms);
  `no_disk_and_badge_forms`.
- [ ] **Implement.** Build `SysStats` in tests with the public constructors of `sysmon` (`MemStats::new`,
  `DiskStats::new`, `CpuStats` literal).
- [ ] **Verify:** `cargo test --offline --lib board::sysline`, then the gates.
- **Done:** tests green; no threshold literal in this file.

### Task 8: `mouse` command

**Tier:** codex. **Files:** `src/board/appcmd.rs`, `src/board/app.rs`, `src/board/view.rs` (board help line).

**Symbols:**

```rust
// appcmd.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseArg { Rearm, On, Off }
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCmd { Mouse(MouseArg) }
/// `None` = not an app command (the line goes to the shared dispatcher).
pub fn parse_app_command(line: &str) -> Option<Result<AppCmd, String>>;
// app.rs
enum AppAction { …, Mouse(MouseArg) }
fn run_mouse_command(arg: MouseArg) -> (NoteKind, String); // I/O: mouse::rearm / set_mouse + status().describe()
```

`parse_app_command`: first whitespace word `mouse` (exact, lowercase): no argument → `Rearm`; `on` / `off` →
`On` / `Off`; anything else → `Err("usage: mouse [on|off]")`. Other first words → `None`.

- [ ] **Tests first:**
  - `appcmd` unit tests: `parse_mouse_variants` (`"mouse"`, `"  mouse  "`, `"mouse on"`, `"mouse off"`,
    `"mouse x"` → Err, `"mousey"` → None, `"view terminals"` → None, `""` → None).
  - `app.rs` tests: `mouse_line_returns_a_mouse_action_and_never_dispatches` (handle_global_key with the command
    line `mouse off` typed + Enter → `AppAction::Mouse(MouseArg::Off)`, the dispatch closure was not called, Output
    cleared); `mouse_usage_error_is_a_note` (`mouse x` → `AppAction::Stay`, note `Err` with `usage: mouse`);
    `board_bar_mouse_never_dispatches` (`run_board_dispatch("mouse", …)` → `Next::Redraw`, dispatch not called,
    note set); `overview_help_mentions_the_mouse_command` (the `?` help contains `` `mouse` `` and every line stays
    ≤ 100 chars).
- [ ] **Implement:** in `handle_global_key`'s `GEffect::Run(line)` arm, before `layout reset`/dispatch: on
  `Some(Ok(AppCmd::Mouse(arg)))` clear `data.output`, `state.output_scroll`, `state.note` and return
  `AppAction::Mouse(arg)`; on `Some(Err(text))` set `state.note = Some((NoteKind::Err, text))` and return `Stay`.
  The loop's `AppAction::Mouse(arg)` arm sets `state.note = Some(run_mouse_command(arg))` and redraws.
  `run_board_dispatch`: same parse first; on Mouse run `run_mouse_command` into `state.note`, return
  `Next::Redraw`. Add to `OVERVIEW_HELP` (after the `Shift+drag` line): `` mouse: `mouse` re-arms capture and shows
  its state · `mouse off` / `mouse on` ``. Board help (`view.rs`): `Shift+drag selects text · AGM_MOUSE=0 or
  `mouse off` disables capture` (≤ 74 cells; the popup width stays 80).
- [ ] **Verify:** `cargo test --offline --lib board::app board::appcmd`, `--test board_view_test`, then the gates.
- **Done:** tests green; `TUI_COMMANDS` unchanged; `--plain` unchanged.

### Task 9: Tab state, keys and clicks

**Tier:** codex. **Files:** `src/board/global.rs`, `tests/global_view_test.rs` (one match arm).

**Symbols:** `pub tab: ViewTab` on `GlobalState` (`Overview` in `new`); `HitPanel::Tab(ViewTab)`;
`pub fn set_tab(&mut self, tab: ViewTab, data: &GlobalData) -> bool` (returns whether anything changed; a section
tab focuses `Focus::Panel(sec)`; Overview keeps a focus that is visible there, else `Focus::CmdLine`; clears
`drag` and `last_click`); `pub(crate) fn visible_panels(&self, data: &GlobalData) -> Vec<Section>` replacing the free
`visible_panels(data)` (Overview → `visible_sections(&data.view)`; `Section(s)` → `vec![s]`).

- [ ] **Tests first** (unit tests in `global.rs`):
  - `brackets_switch_tabs_from_a_panel_and_an_empty_command_line`: focus CmdLine, empty text, `]` → tab Quota,
    focus `Panel(Quota)`; `[` from a panel → Overview; with text `ab` in the command line `]` is typed (text
    `ab]`, tab unchanged); Ctrl+`]` does nothing.
  - `digits_jump_from_a_panel`: focus `Panel(Terminals)` on Overview, `5` → `Section(Inbox)`; `0` falls through to
    the existing behaviour (typed into the command line).
  - `single_tab_tab_key_cycles_panel_and_cmdline`: on `Section(Workflows)` Tab from the panel → CmdLine; Tab from
    CmdLine → `Panel(Workflows)`.
  - `sync_keeps_focus_on_the_single_tab_panel` and `sync_moves_focus_off_a_panel_not_on_the_tab`.
  - `click_on_a_tab_switches_and_is_navigation_only`: hit map with a `HitPanel::Tab(Section(System))` rect →
    left Down there → `(true, GEffect::None)`, tab is System; a second click within 400 ms → `(false,
    GEffect::None)`; wheel on it → no change.
  - `tab_clicks_are_blocked_by_popup_and_output`: with a popup → `(false, None)`, tab unchanged; with
    `data.output = Some(..)` → same.
  - `pgup_pgdn_scroll_a_single_tab_section`: on `Section(Usage)`, panel focus, no output: PageDown twice → scroll 10,
    PageUp → 5; with output open PageDown scrolls the output as today.
  - `set_tab_returns_false_when_unchanged`.
  - Update `tests/global_view_test.rs::hit_map_records_what_the_overview_drew`: the `filter_map` match gets
    `HitPanel::Output | HitPanel::CmdLine | HitPanel::Tab(_) => None` (only change to that test).
- [ ] **Implement:** keys in `on_key_cmdline` (before `self.cmd.on_key`, only when `self.cmd.text.is_empty()` and no
  Ctrl/Alt) and `on_key_panel` (`[`, `]`, `'1'..='9'` before the catch-all `Char` arm; PgUp/PgDn branch on
  `data.output`); `on_left_down` arm `Hit::Panel(HitPanel::Tab(t)) => (self.set_tab(t, data), GEffect::None)`;
  `on_wheel` returns `false` for `HitPanel::Tab(_)`; `sync` and Tab/BackTab use `self.visible_panels(data)`.
- [ ] **Verify:** `cargo test --offline --lib board::global`, `--test global_view_test`, then the gates.
- **Done:** tests green; Overview behaviour unchanged (all existing `global.rs` and `app.rs` tests green).

### Task 10: Top bar and single-section rendering

**Tier:** codex. **Files:** `src/board/global_view.rs`, `tests/global_view_test.rs`.

**Symbols:** `pub(crate) const TOP_BAR_MIN_ROWS: u16 = 12;`, `pub(crate) const TOP_BAR_MIN_COLS: u16 = 20;`,
`fn split_top(area: Rect) -> (Option<Rect>, Rect)`, `fn draw_top_bar(frame: &mut Frame, bar: Rect, state:
&GlobalState, data: &GlobalData, ctx: Ctx)`, `fn draw_single(frame: &mut Frame, main: Rect, sec: Section, state:
&GlobalState, data: &GlobalData, ctx: Ctx)`.

- [ ] **Tests first** (`tests/global_view_test.rs`; build `SysStats` for the sys text as in Task 7):
  - `top_bar_at_110_shows_full_tabs_and_sys`: 110×30, Overview, sys cpu 23 / ram 61 / `C:` 78 → row 0 equals the
    110-column mockup of the design with the active slot's `[` and `]` replaced by spaces (Unicode draws ` Overview `
    reversed); the cells of `Overview` have `Modifier::REVERSED`; the first panel's top border is on row 1.
  - `top_bar_at_80_is_compact`: 80×24, same sys figures → row 0 equals the 80-column mockup with the same
    bracket-to-space rule.
  - `top_bar_ascii_brackets`: ASCII 110×30 → row 0 contains `[Overview]`, no box-drawing characters anywhere.
  - `no_top_bar_below_twelve_rows`: 140×11 → row 0 is a panel border (contains `╭`), no `Overview` text.
  - `tab_slots_and_sys_are_hit_targets`: after a 110×30 render, `hit(map, x, 0)` inside each slot →
    `Hit::Panel(HitPanel::Tab(..))` with the right tab; inside the sys text → `Tab(Section(System))`.
  - `single_tab_fills_the_main_area`: `state.tab = Section(Workflows)` (set via `set_tab`), 110×30 → exactly one
    section panel in the hit map, rect `(0, 1, 110, 27)`; no Messages panel; `map.borders` empty; title `Workflows`
    drawn.
  - `terminals_tab_shows_longer_dirs`: `Section(Terminals)`, cwd 45 cells long, 110×30 → full cwd visible (cap 60);
    the same data on Overview at 110×30 shows it shortened.
  - `output_overlay_on_a_single_tab`: output set on `Section(Usage)` → Output panel drawn over the lower half of the
    main area, section hit entries under it clipped (as on Overview).
  - Update `quota_panel_fits_content_not_half` and `terminals_gets_remaining_width`: replace
    `row_text(&buf, 0)` with the row of the panel tops (`row_text(&buf, find(&buf, "Quota").1)`); nothing else in
    those tests changes. Every other existing test stays unchanged and green (the 140×10 test has no bar).
- [ ] **Implement:** `draw_global`: `let (bar, rest) = split_top(area); let (main, cmd, footer) =
  split_bottom(rest);` then Overview → the existing path on `main`; `Section(sec)` → `draw_single` (push one panel,
  draw the section with `ctx.dir_cap = DIR_CAP_TAB` for Terminals, no borders). `draw_top_bar`: `sys_widths` →
  `plan_top_bar` → draw each `slot_text` (active: `theme.accent` + BOLD + REVERSED, inactive: `theme.muted`) and the
  sys spans (tones → `theme.muted/ok/warn/error`, bold when `SysSpan.bold`); push `HitPanel::Tab(slot.tab)` for each
  slot rect `(x, 0, width, 1)` and `HitPanel::Tab(ViewTab::Section(Section::System))` for the sys rect. The Output
  overlay uses `output_rect` of the section area of whichever layout is active.
- [ ] **Verify:** `cargo test --offline --test global_view_test`, `--lib board`, then the gates.
- **Done:** tests green; existing render tests green with only the two listed edits.

### Task 11: `tab` command, `view` → Overview, Esc, help

**Tier:** codex. **Files:** `src/board/appcmd.rs`, `src/board/app.rs`.

**Symbols:** `AppCmd::Tab(Option<ViewTab>)`; `pub(crate) fn switches_to_overview(line: &str) -> bool`
(`matches!(dashboard::parse_command(line), Ok(TuiCmd::View(Some(_))))`).

- [ ] **Tests first:**
  - `appcmd`: `parse_tab_variants` (`"tab"` → `Ok(Tab(None))`; `"tab t"` → Terminals; `"tab 1"` → Overview;
    `"tab nope"` → Err containing `unknown tab`; `"table"` → None).
  - `app.rs`: `tab_command_switches_without_dispatch` (`tab inbox` + Enter on the command line → `state.tab ==
    Section(Inbox)`, focus `Panel(Inbox)`, dispatch not called); `bare_tab_lists_tabs` (note `Ok` containing every
    tab name and `now: overview`); `unknown_tab_is_an_error_note`; `view_with_sections_returns_to_overview` (on
    `Section(Usage)`, `view terminals inbox` → dispatched once, `state.tab == Overview`); `view_alone_keeps_the_tab`;
    `esc_returns_to_overview_only_when_idle` (on `Section(Quota)`: Esc with empty command line → Overview; Esc with
    the Output panel open only closes it; Esc with text in the command line only clears it; Esc with a popup → popup
    handling as today); `board_bar_tab_returns_to_global_on_that_tab` (`run_board_dispatch("tab workflows", …)` →
    `Next::Global(_)` and `state.tab == Section(Workflows)`); `overview_help_lists_tabs` (`?` help contains `[ ]`,
    `1-9`, `tab <name>`, `esc`, every line ≤ 100 chars, and still contains every needle of
    `overview_help_lists_mouse_layout_and_escape_hatches`).
- [ ] **Implement:** extend `parse_app_command` with `tab` (first word exactly `tab`; argument via
  `ViewTab::parse`). `handle_global_key`: Esc-to-Overview check before `state.on_key` (remember whether the Output
  panel was open before the existing Esc close); `AppCmd::Tab(Some(t))` → `state.set_tab(t, data)`, clear output,
  `Stay`; `Tab(None)` → note `tabs: overview quota … messages (now: <name>)`; after a dispatch, if
  `switches_to_overview(&line)` → `state.set_tab(ViewTab::Overview, data)`. `run_board_dispatch`: `Tab(Some(t))` →
  `state.set_tab(t, data)` then `Next::Global(board.theme())`. `OVERVIEW_HELP` gains: `` tabs: click a tab · [ ]
  previous/next · 1-9 on a panel · `tab <name>` · esc back to Overview `` (keep the existing lines and needles).
- [ ] **Verify:** `cargo test --offline --lib board`, `--test tui_app_test`, then the gates.
- **Done:** tests green; `tui_cmd::dispatch` never sees `tab`/`mouse`; `run_app` signature unchanged
  (`run_app_signature_matches_the_frozen_interface`).

### Task 12: Release 0.8.2

**Tier:** cheap. **Files:** `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md` (CRLF), `README.md`.

- [ ] `Cargo.toml` `version = "0.8.2"`; run `cargo build --offline` so `Cargo.lock` updates only the `agmag` entry.
- [ ] `CHANGELOG.md` (keep CRLF): keep `## [Unreleased]` with nothing under it, then insert:
  ```
  ## [0.8.2] - 2026-12-01

  ### Thêm mới

  - `agm tui`: thanh tab trên cùng (`Overview` + một tab cho mỗi phần: Quota, Usage, Terminals, Budgets, Inbox, System, Workflows, Messages). Bấm chuột vào tab, phím `[`/`]` (khi đang chọn một panel hoặc dòng lệnh trống), `1`–`9` (khi đang chọn một panel), `Esc` để về Overview, hoặc lệnh `tab <tên>` (chấp nhận tiền tố và số). Overview giữ nguyên; các tab khác hiển thị một phần trên toàn màn hình. `view …` vẫn chọn các phần của Overview và chuyển về Overview.
  - `agm tui`: một dòng trạng thái máy ở bên phải thanh tab (`● OK  cpu 23%  ram 61%  C: 78%`, cùng ngưỡng 60/85% với `--plain`), tự rút gọn khi cửa sổ hẹp; bấm vào để mở tab System.
  - Bảng Terminals có cột `dir` (thư mục làm việc; thư mục home hiện là `~`, đường dài được rút gọn từ bên trái); tab Terminals hiện đường dẫn dài hơn.
  - Lệnh `mouse` trong `agm tui` (cả thanh `:` của board): bật lại chuột và hiện trạng thái (chế độ console, số lần tự khôi phục); `mouse off` / `mouse on`.

  ### Sửa lỗi

  - Chuột trong `agm tui` và `agm board` không còn mất giữa chừng (bấm chuột thành bôi đen chữ như khi giữ Shift): tiến trình con không còn dùng chung stdin của console (`opencode api GET /api/model`), và ứng dụng tự kiểm tra rồi khôi phục chế độ console (raw mode + chuột) sau mỗi lần làm mới, sau lệnh, khi đổi kích thước cửa sổ và khi chuyển màn hình.
  ```
- [ ] `README.md` (LF), `agm tui` section: after the "overview takes the same mouse" paragraph add a paragraph on
  the tab bar (tabs, keys, `tab <name>`, sys summary and click → System, `dir` column); change the mouse sentence to
  "Hold Shift while dragging to select text, or type `mouse off`; `mouse` re-arms capture if clicks stop working;
  set `AGM_MOUSE=0` to start without capture."; add two rows to the commands table: `tab` · `tab inbox` · `tab 4`
  ("Show the list of view tabs / switch tab (full-screen app only)") and `mouse` · `mouse off` · `mouse on`
  ("Re-arm mouse capture and show its state / turn it off or on (full-screen app only)"). The TERMINALS paragraph
  (it describes `--plain`) stays.
- [ ] **Verify:** the three gates; `cargo run --offline -- --version` prints `agm 0.8.2`; `git ls-files --eol
  CHANGELOG.md` stays `i/crlf`; `python scripts/lint_harness.py` reports no new issue.
- [ ] **Manual check (Windows, herdr pane, user or CEO):** `agm tui` with OpenCode terminals open for 10+ minutes:
  clicks, wheel and drag keep working; `mouse` shows `console input 0x0098`; `mouse off` gives native selection,
  `mouse on` brings clicks back; tabs switch by click, `[`/`]`, digits and `tab`; after `q` the shell has normal
  selection and Ctrl+C. Report the `mouse` status line if clicks ever die (spec, open question).
- **Done:** version 0.8.2, CHANGELOG/README updated, gates green.
