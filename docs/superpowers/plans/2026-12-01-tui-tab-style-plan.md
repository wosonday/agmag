# Tab bar styling: icons, spacing, counts, key hints, hover

User request 2026-12-01 after trying 0.8.2: the tab bar works, but tabs should be spaced apart and decorated. The user picked (from mockups): **icon + padded cell** style, plus **count badges**, **dim key hints** and **hover highlight**.

Target look at a wide terminal (non-ASCII):

```
 ¹⌂ Overview   ²◔ Quota   ³∑ Usage   ⁴▣ Terminals 5   ⁵$ Budgets   ⁶✉ Inbox 3   ⁷⚙ System   ⁸⇄ Workflows 1   ⁹≡ Messages      ● OK  cpu 23%  ram 61%  C: 78%
 \___________/ active tab: background accent, foreground = theme background-ish (reversed as today), bold
```

Code today: `src/board/topbar.rs` (`ViewTab`, `LabelSet`, `slot_text`, `plan_top_bar` with a degrade ladder, tests incl. `mockups_match_the_design` and `plan_never_overlaps`), drawn by `draw_top_bar` in `src/board/global_view.rs`; clicks go through the hit map (`HitPanel::Tab`); mouse events are routed in `src/board/app.rs` / `src/board/global.rs`. Theme colors: `src/board/theme.rs`.

Gates for every task: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast`. TDD. Keep each file's line endings. Do not touch the project board (`Screen::Board`) or `--plain`. Do not edit CHANGELOG/Cargo version (the orchestrator adds the release note at merge).

### Task 1: Decorated slots and a width-aware planner

- Each tab gets a single-cell icon (non-ASCII only): Overview `⌂`, Quota `◔`, Usage `∑`, Terminals `▣`, Budgets `$`, Inbox `✉`, System `⚙`, Workflows `⇄`, Messages `≡`. Use only these (all `unicode-width` 1 in text presentation); do not use emoji or Nerd Font glyphs.
- Key hint: superscript digit `¹`…`⁹` before the icon (ASCII mode: `1:` before the label, no icon).
- Count badge after the label, only when > 0: Terminals = live agent terminals (not shells), Inbox = open inbox items, Workflows = active workflow runs. Introduce `TabCounts { terminals: u16, inbox: u16, inbox_urgent: bool, workflows: u16 }` computed from `GlobalData`'s snapshot (pure function, tested); `inbox_urgent` = an open item that waits for the user (blocked / question kinds, same classification the Inbox panel already uses to color them).
- Slot = 1 space padding + hint + icon + space + label + (space + count) + 1 space padding; gap between slots = 2 cells (1 at tighter rungs). Whole slot (padding included) is the click target; gaps are not.
- All widths with `unicode_width::UnicodeWidthStr::width`, never `.len()` (today's `slot_text(...).len()` counts bytes and would break with icons).
- Replace `slot_text` with a function returning the slot's parts (so the drawer can style hint / icon / label / count separately), e.g. `slot_parts(tab, form, active, ascii, counts) -> SlotParts { hint, icon, label, count }` and `SlotParts::width()`.
- Degrade ladder (first rung that fits wins; the sys summary keeps its existing forms Full → NoDisk → Badge, interleaved so that the sys summary drops to NoDisk before tabs lose icons):
  1. full labels + hints + icons + counts, gap 2
  2. full labels + icons + counts (no hints), gap 2
  3. compact labels + hints + icons + counts, gap 2
  4. compact labels + icons + counts, gap 1
  5. icon + count only for inactive tabs, active tab shows icon + compact label, gap 1
  6. the existing numbered form, gap 1
  and finally drop the sys summary as today. Keep `plan_never_overlaps` style property tests over many widths (20..=220) and all forms; update `mockups_match_the_design` to the new strings at 200, 110, 80 and 40 columns.
Tests: per-tab icons/hints, count shown only when > 0, ASCII forms, width via unicode-width, ladder choice at fixed widths, `TabCounts` from a snapshot fixture.

### Task 2: Drawing, hover and count colors

- `draw_top_bar` draws each part with its own style: hint = muted (dim); icon = accent on inactive tabs; label = muted on inactive; active tab = whole slot (padding included) on accent background, bold, as today. Count: muted normally, `theme.warn` for workflows > 0, `theme.error` + bold for Inbox when `inbox_urgent`.
- Hover: `GlobalState` gains `hover_tab: Option<ViewTab>`. A mouse `Moved` (and `Drag` with no drag in progress) event over a tab slot sets it; moving elsewhere clears it. Only redraw when `hover_tab` changes (today `Moved` is skipped — keep skipping when nothing changes, so idle mouse motion costs nothing). A hovered inactive tab draws its label in the theme's normal text/selected color and underlined. Hover is ignored while a popup or the Output panel is open (same modal rule as clicks). Works on both the global screen tabs; no effect on the project board.
- Make sure mouse capture reports motion on Windows (console `MOUSE_MOVED` records arrive with ENABLE_MOUSE_INPUT; crossterm maps them to `Moved`) and on Unix (crossterm's EnableMouseCapture already enables ?1003h any-motion tracking).
Tests: hover set/cleared by Moved events at tab coordinates, redraw only on change (the handler returns Skip when unchanged), hover ignored under popup/Output, render test at 160×30 checking the active slot background and that the hovered label is underlined, count colors (urgent inbox → error color).
