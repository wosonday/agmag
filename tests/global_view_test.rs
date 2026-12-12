//! Buffer tests for the global screen rendering (`src/board/global_view.rs`).

use std::collections::HashMap;

use agmag::board::global::{
    BorderId, Focus, GEffect, GlobalData, GlobalState, Hit, HitMap, HitPanel, Popup, RowTarget, hit,
};
use agmag::board::global_view::draw_global;
use agmag::board::theme::{ThemeName, theme};
use agmag::board::topbar::{TabCounts, ViewTab};
use agmag::config::Config;
use agmag::dashboard::{MessagesWindow, Section, Snapshot, TermView, WorkflowView, snapshot};
use agmag::report::QuotaRow;
use agmag::store::{InboxRow, MessageRow, NewRun, Store};
use agmag::sysmon::{CpuStats, DiskStats, MemStats, SysStats};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

const NOW: i64 = 1_000_000;

fn empty_snap() -> Snapshot {
    let store = Store::open_in_memory().unwrap();
    let mut snap = snapshot(&store, &Config::builtin(), NOW).unwrap();
    snap.quota.clear();
    snap.terminals.clear();
    snap.inbox.clear();
    snap.messages.clear();
    snap
}

fn data(view: &[Section]) -> GlobalData {
    GlobalData {
        snap: Some(empty_snap()),
        view: view.to_vec(),
        project_of: HashMap::new(),
        output: None,
        now_ms: NOW,
    }
}

fn render(size: (u16, u16), state: &GlobalState, data: &GlobalData, ascii: bool) -> Buffer {
    let backend = TestBackend::new(size.0, size.1);
    let mut terminal = Terminal::new(backend).unwrap();
    let th = theme(state.theme);
    terminal
        .draw(|f| draw_global(f, state, data, &th, ascii))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn row_text(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol())
        .collect::<String>()
}

fn text(buf: &Buffer) -> String {
    (0..buf.area.height)
        .map(|y| row_text(buf, y))
        .collect::<Vec<_>>()
        .join("\n")
}

fn content_rows(buf: &Buffer) -> std::ops::Range<u16> {
    let first = u16::from(buf.area.height >= 12 && buf.area.width >= 20);
    first..buf.area.height
}

fn has(buf: &Buffer, needle: &str) -> bool {
    content_rows(buf).any(|y| row_text(buf, y).contains(needle))
}

fn find(buf: &Buffer, needle: &str) -> (u16, u16) {
    for y in content_rows(buf) {
        let line = row_text(buf, y);
        if let Some(byte) = line.find(needle) {
            let x = line[..byte].chars().count() as u16;
            return (x, y);
        }
    }
    panic!("{needle:?} not found in buffer:\n{}", text(buf));
}

fn fg_of(buf: &Buffer, needle: &str) -> Color {
    let (x, y) = find(buf, needle);
    buf[(x, y)].fg
}

/// Left edge, top edge, width and height of the panel whose title contains `title`.
fn panel_rect(buf: &Buffer, title: &str) -> (u16, u16, u16, u16) {
    let (tx, top) = find(buf, title);
    let is_corner = |symbol: &str, upper: bool| {
        if upper {
            matches!(symbol, "╭" | "╮" | "+")
        } else {
            matches!(symbol, "╰" | "╯" | "+")
        }
    };
    let mut left = tx;
    while left > 0 && !is_corner(buf[(left, top)].symbol(), true) {
        left -= 1;
    }
    assert!(is_corner(buf[(left, top)].symbol(), true), "no left corner");
    let mut right = tx;
    while right + 1 < buf.area.width && !is_corner(buf[(right, top)].symbol(), true) {
        right += 1;
    }
    assert!(
        is_corner(buf[(right, top)].symbol(), true),
        "no right corner for {title:?}:\n{}",
        text(buf)
    );
    let mut bottom = top + 1;
    while bottom < buf.area.height && !is_corner(buf[(left, bottom)].symbol(), false) {
        bottom += 1;
    }
    assert!(
        is_corner(buf[(left, bottom)].symbol(), false),
        "no bottom corner for {title:?}:\n{}",
        text(buf)
    );
    (left, top, right - left + 1, bottom - top + 1)
}

/// Rows of a panel's inner area that contain nothing but spaces.
fn blank_inner_rows(buf: &Buffer, title: &str) -> u16 {
    let (left, top, width, height) = panel_rect(buf, title);
    let mut blanks = 0;
    for y in top + 1..top + height - 1 {
        let inner: String = row_text(buf, y)
            .chars()
            .skip(left as usize + 1)
            .take(width.saturating_sub(2) as usize)
            .collect();
        if inner.trim().is_empty() {
            blanks += 1;
        }
    }
    blanks
}

fn quota(provider: &str, window_minutes: u32, left: f64) -> QuotaRow {
    QuotaRow {
        provider: provider.into(),
        window_minutes,
        used_percent: 100.0 - left,
        left_percent: left,
        resets_at_s: NOW / 1000 + 3_600,
        observed_ms: NOW,
        reset_passed: false,
        stale: false,
        observed_age_s: 0,
        limited: false,
    }
}

fn empty_terminal(address: &str, name: &str) -> TermView {
    TermView {
        address: address.into(),
        name: name.into(),
        app: String::new(),
        account: agmag::config::DEFAULT_ACCOUNT.into(),
        status: String::new(),
        task: String::new(),
        model: String::new(),
        effort: String::new(),
        cwd: String::new(),
        place: String::new(),
        last_msg: None,
        tokens: None,
        context_pct: None,
        handoff_state: String::new(),
    }
}

fn terminal(address: &str, name: &str) -> TermView {
    TermView {
        address: address.into(),
        name: name.into(),
        app: "claude".into(),
        account: agmag::config::DEFAULT_ACCOUNT.into(),
        status: "working".into(),
        task: "build the app".into(),
        model: "opus".into(),
        effort: "high".into(),
        cwd: "D:/p/agmag".into(),
        place: "agmag / agm-ceo".into(),
        last_msg: Some(("REPORT".into(), true)),
        tokens: Some(12_400),
        context_pct: Some(42.0),
        handoff_state: "active".into(),
    }
}

#[test]
fn default_view_titles() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t7p", "agm-ceo"));
    snap.inbox.push(InboxRow {
        id: 43,
        ts_ms: NOW - 60_000,
        terminal: Some("t7p".into()),
        ..InboxRow::default()
    });
    snap.messages.push(MessageRow {
        id: 1,
        ts_ms: NOW - 60_000,
        from: "t7p".into(),
        to: "t9b".into(),
        kind: "BÁO CÁO".into(),
        text: "tests red→green".into(),
        ..MessageRow::default()
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    for title in ["Quota", "Terminals", "Inbox", "Messages"] {
        assert!(has(&buf, title), "missing title {title:?}:\n{}", text(&buf));
    }
}

#[test]
fn quota_gauge_colours() {
    let mut d = data(&[Section::Quota]);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.quota.push(quota("codex", 10_080, 30.0));
    snap.quota.push(quota("opencode-go", 43_200, 10.0));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let th = theme(ThemeName::CatppuccinMocha);
    assert_eq!(fg_of(&buf, "80% left"), th.ok);
    assert_eq!(fg_of(&buf, "30% left"), th.warn);
    assert_eq!(fg_of(&buf, "10% left"), th.error);
}

#[test]
fn terminals_selected_row_visible() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    for i in 0..45 {
        snap.terminals
            .push(terminal(&format!("t{i}"), &format!("worker-{i}")));
    }
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t44".into());
    let buf = render((140, 40), &state, &d, false);
    assert!(
        has(&buf, "worker-44"),
        "selected terminal scrolled out:\n{}",
        text(&buf)
    );
}

#[test]
fn inbox_kind_english_and_selected() {
    let mut d = data(&[Section::Inbox]);
    let snap = d.snap.as_mut().unwrap();
    snap.inbox.push(InboxRow {
        id: 43,
        ts_ms: NOW - 300_000,
        terminal: Some("t9c".into()),
        source: "worker".into(),
        kind: Some("HỎI".into()),
        text: "needs a decision: keep API v1?".into(),
        ..InboxRow::default()
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_inbox = Some(43);
    let buf = render((140, 40), &state, &d, false);
    assert!(
        has(&buf, "QUESTION"),
        "kind not translated:\n{}",
        text(&buf)
    );
    assert!(
        !has(&buf, "HỎI"),
        "stored kind shown instead of English:\n{}",
        text(&buf)
    );
    assert!(has(&buf, "needs a decision"), "{}", text(&buf));
    assert!(has(&buf, "▸"), "selected marker missing:\n{}", text(&buf));
}

#[test]
fn unknown_values_dash() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(empty_terminal("t1", "mystery"));
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t1".into());
    let buf = render((140, 40), &state, &d, false);
    let (_, y) = find(&buf, "mystery");
    let line = row_text(&buf, y);
    assert!(line.contains('-'), "unknown values not dashed: {line:?}");
    assert!(
        !line.contains("0%") && !line.contains('?'),
        "unknown values invented a number: {line:?}"
    );
}

#[test]
fn hostile_text_inert() {
    let hostile = format!("\x1b[31mEVIL\x07\x1b]0;pwn\x07\nline2{}", "毒".repeat(500));
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(TermView {
        name: hostile.clone(),
        ..terminal("t1", "")
    });
    snap.messages.push(MessageRow {
        id: 1,
        ts_ms: NOW,
        from: "t1".into(),
        to: "t2".into(),
        kind: "BÁO CÁO".into(),
        text: hostile.clone(),
        ..MessageRow::default()
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((100, 30), &state, &d, false);
    let all = text(&buf);
    assert!(!all.contains('\x1b'), "escape sequence reached the screen");
    assert!(!all.contains('\x07'), "bell reached the screen");
    assert!(!all.contains("pwn"), "OSC payload reached the screen");
    let cjk = all.chars().filter(|c| *c == '毒').count();
    assert!(
        cjk > 0 && cjk < 1_000,
        "hostile text not clipped to its panels: {cjk} cells"
    );
    for y in 0..buf.area.height {
        let per_row = row_text(&buf, y).chars().filter(|c| *c == '毒').count();
        assert!(
            per_row <= buf.area.width as usize,
            "row {y} overflowed the screen with {per_row} cells"
        );
    }
    for y in buf.area.height.saturating_sub(2)..buf.area.height {
        let line = row_text(&buf, y);
        assert!(!line.contains('毒'), "hostile text leaked into the bars");
    }
}

#[test]
fn output_panel_overlays_and_scrolls() {
    let mut d = data(&[Section::Quota]);
    d.output = Some(
        (0..40)
            .map(|i| format!("out-{i:02}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.output_scroll = 5;
    let buf = render((140, 40), &state, &d, false);
    assert!(has(&buf, "Output"), "missing Output title:\n{}", text(&buf));
    assert!(has(&buf, "out-05"), "output not scrolled:\n{}", text(&buf));
    assert!(
        !has(&buf, "out-00"),
        "output scroll ignored:\n{}",
        text(&buf)
    );
}

#[test]
fn confirm_popup_visible() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.popup = Some(Popup::Confirm {
        prompt: "kill t1? (y confirms)".into(),
        input: "y".into(),
    });
    let buf = render((140, 40), &state, &d, false);
    assert!(has(&buf, "Confirm"), "missing popup title:\n{}", text(&buf));
    assert!(has(&buf, "kill t1?"), "{}", text(&buf));
    assert!(has(&buf, "y then"), "missing confirm hint:\n{}", text(&buf));
}

#[test]
fn cmdline_long_input_scrolls_cursor_visible() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.cmd.text = format!("{}Z", "a".repeat(199));
    state.cmd.cursor = state.cmd.text.chars().count();
    let buf = render((60, 20), &state, &d, false);
    let cmd_row = row_text(&buf, buf.area.height.saturating_sub(2));
    assert!(
        cmd_row.contains('Z'),
        "cursor char scrolled out of the command bar: {cmd_row:?}"
    );
    assert!(
        cmd_row.contains("agm>"),
        "prompt missing from the command bar: {cmd_row:?}"
    );
}

#[test]
fn cmdline_tiny_widths_no_panic() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.focus = Focus::CmdLine;
    state.cmd.text = "abcdefghij".into();
    state.cmd.cursor = state.cmd.text.chars().count();
    for width in 1..=8 {
        for height in 2..=4 {
            let _ = render((width, height), &state, &d, false);
        }
    }
}

#[test]
fn cmdline_draw_hostile_text_inert() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.cmd.text = "a\x1b[31mEVIL\x1b]0;pwn\x07b\nc".into();
    state.cmd.cursor = state.cmd.text.chars().count();
    let buf = render((80, 20), &state, &d, false);
    let all = text(&buf);
    assert!(!all.contains('\x1b'), "escape sequence reached the screen");
    assert!(!all.contains('\x07'), "bell reached the screen");
    assert!(!all.contains("pwn"), "OSC payload reached the screen");
}

#[test]
fn output_keeps_sgr_colour() {
    let mut d = data(&[Section::Quota]);
    d.output = Some("\x1b[1;32mok\x1b[0m plain".into());
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    assert!(has(&buf, "ok"), "output text missing:\n{}", text(&buf));
    assert_eq!(
        fg_of(&buf, "ok"),
        Color::Green,
        "the ANSI bridge's colour was dropped:\n{}",
        text(&buf)
    );
    assert_eq!(
        fg_of(&buf, "plain"),
        Color::Reset,
        "text after the reset must be default-coloured"
    );
}

#[test]
fn terminals_columns_fit_app_and_model() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(TermView {
        app: "antigravity".into(),
        model: "claude-opus-5-5".into(),
        effort: String::new(),
        ..terminal("t1", "worker-1")
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t1".into());
    let buf = render((150, 40), &state, &d, false);
    assert!(
        has(&buf, "antigravity"),
        "app column cut the app name:\n{}",
        text(&buf)
    );
    assert!(
        has(&buf, "claude-opus-5-5"),
        "model column cut the model name:\n{}",
        text(&buf)
    );
}

#[test]
fn messages_one_line_when_wide() {
    let mut d = data(&[Section::Inbox]);
    let snap = d.snap.as_mut().unwrap();
    for i in 0..6 {
        snap.messages.push(MessageRow {
            id: i + 1,
            ts_ms: NOW - 60_000,
            from: "t1".into(),
            to: "t2".into(),
            kind: "BÁO CÁO".into(),
            text: format!("distinct-message-text-{i}"),
            ..MessageRow::default()
        });
    }
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let (_, header_y) = find(&buf, "REPORT");
    let (_, text_y) = find(&buf, "distinct-message-text-0");
    assert_eq!(
        header_y,
        text_y,
        "wide Messages must show one line per message:\n{}",
        text(&buf)
    );
    for i in 0..6 {
        assert!(
            has(&buf, &format!("distinct-message-text-{i}")),
            "six message rows must show six messages:\n{}",
            text(&buf)
        );
    }
}

fn message_window_data(rows: &[(i64, &str)]) -> GlobalData {
    const HOUR_MS: i64 = 3_600_000;
    let mut d = data(&[Section::Inbox]);
    let snap = d.snap.as_mut().unwrap();
    let cutoff_ms = NOW - 72 * HOUR_MS;
    snap.messages = rows
        .iter()
        .enumerate()
        .map(|(i, &(hours, message))| MessageRow {
            id: (rows.len() - i) as i64,
            ts_ms: NOW - hours * HOUR_MS,
            from: "t1".into(),
            to: "t2".into(),
            kind: "REPORT".into(),
            text: message.into(),
            ..MessageRow::default()
        })
        .collect();
    snap.messages_window = MessagesWindow {
        max_age_h: 72,
        cutoff_ms: Some(cutoff_ms),
        older: snap.messages.iter().filter(|m| m.ts_ms < cutoff_ms).count() as u64,
        newest_ms: snap.messages.iter().map(|m| m.ts_ms).max(),
    };
    d
}

#[test]
fn messages_panel_shows_notice_when_all_old() {
    let d = message_window_data(&[(120, "archived first"), (120, "archived second")]);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    for tab in [ViewTab::Overview, ViewTab::Section(Section::Messages)] {
        state.set_tab(tab, &d);
        state.focus = Focus::Panel(Section::Messages);
        let buf = render((110, 30), &state, &d, false);
        let (_, top, _, _) = panel_rect(&buf, "Messages");
        let notice = "no messages in 72h (last 5d ago) · 2 hidden · a: show all";
        assert!(row_text(&buf, top + 1).contains(notice), "{}", text(&buf));
        assert_eq!(fg_of(&buf, notice), theme(state.theme).muted);
        assert!(!has(&buf, "archived first"));
        assert!(!has(&buf, "archived second"));

        let toggle = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        state.on_key(toggle, &d);
        let buf = render((110, 30), &state, &d, false);
        assert!(has(&buf, "Messages (all)"));
        assert!(has(&buf, "archived first"));
        assert!(has(&buf, "archived second"));
        assert!(has(&buf, "showing all messages · a: last 72h only"));
        state.on_key(toggle, &d);
    }
}

#[test]
fn messages_panel_notice_after_recent_rows() {
    let fresh = format!("fresh update {}", "details ".repeat(60));
    let d = message_window_data(&[(1, &fresh), (120, "old one"), (121, "old two")]);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, true);
    let (_, y) = find(&buf, "fresh update");
    let notice = "2 older than 72h hidden - a: show all";
    assert!(row_text(&buf, y + 1).contains(notice));
    assert!(!has(&buf, "old one"));
    assert!(!has(&buf, "old two"));

    let buf = render((58, 10), &state, &d, true);
    let (_, top, _, height) = panel_rect(&buf, "Messages");
    assert!(row_text(&buf, top + height - 2).contains(notice));
}

#[test]
fn messages_hit_rows_skip_the_notice() {
    let d = message_window_data(&[(120, "old first"), (1, "fresh row"), (121, "old last")]);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, false);
    let map = state.hit_map();
    let (x, y) = find(&buf, "fresh row");
    assert_eq!(hit(&map, x, y), Some(Hit::Row(RowTarget::Message(1))));
    let targets: Vec<_> = map
        .rows
        .iter()
        .filter_map(|(_, target)| match target {
            RowTarget::Message(i) => Some(*i),
            _ => None,
        })
        .collect();
    assert_eq!(targets, [1]);
    let (x, y) = find(&buf, "2 older than 72h hidden");
    assert_eq!(
        hit(&map, x, y),
        Some(Hit::Panel(HitPanel::Section(Section::Messages)))
    );
}

#[test]
fn narrow_and_tiny_no_panic() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));
    snap.inbox.push(InboxRow {
        id: 1,
        ts_ms: NOW,
        terminal: Some("t1".into()),
        kind: Some("HỎI".into()),
        text: "hello".into(),
        ..InboxRow::default()
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    for size in [(70, 20), (30, 10), (1, 1)] {
        let _ = render(size, &state, &d, false);
    }
}

#[test]
fn ascii_mode_no_box_drawing() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));
    snap.inbox.push(InboxRow {
        id: 1,
        ts_ms: NOW,
        terminal: Some("t1".into()),
        kind: Some("HỎI".into()),
        text: "hello".into(),
        ..InboxRow::default()
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t1".into());
    let buf = render((140, 40), &state, &d, true);
    let all = text(&buf);
    for ch in "╭╮╰╯│─┌┐└┘├┤┬┴┼▸●✓✗→⏎█░◐".chars() {
        assert!(
            !all.contains(ch),
            "unicode glyph {ch:?} in ascii mode:\n{all}"
        );
    }
}

#[test]
fn bridged_sections_render_titles_and_body() {
    let d = data(&[
        Section::Usage,
        Section::Budgets,
        Section::System,
        Section::Workflows,
    ]);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    for title in ["Usage", "Budgets", "System", "Workflows"] {
        assert!(has(&buf, title), "missing title {title:?}:\n{}", text(&buf));
    }
}

fn workflow(task_id: &str, state: &str) -> WorkflowView {
    WorkflowView {
        task_id: task_id.into(),
        tier: "mid".into(),
        attempt: 1,
        state: state.into(),
        terminal: "worker-1".into(),
        age_s: 30,
        last_error: None,
    }
}

#[test]
fn workflows_panel_renders_at_110() {
    let mut d = data(&[Section::Workflows]);
    d.snap
        .as_mut()
        .unwrap()
        .workflows
        .push(workflow("abc", "gate_checking"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, false);
    let (_, _, _, _) = panel_rect(&buf, "Workflows");
    assert!(has(&buf, "abc"), "missing task id:\n{}", text(&buf));
    assert!(has(&buf, "gate_checking"), "missing state:\n{}", text(&buf));
}

#[test]
fn workflows_panel_shows_headless_runs() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    store.insert_run(
        &NewRun {
            tool: "codex".into(),
            task: Some("10".into()),
            ..Default::default()
        },
        NOW - 60_000,
    )?;
    let mut d = data(&[Section::Workflows]);
    d.snap = Some(snapshot(&store, &Config::builtin(), NOW)?);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, false);
    for needle in [
        "Workflows (0 flows · 1 run)",
        "RUNS",
        "run:1 #10",
        "running",
    ] {
        assert!(has(&buf, needle), "missing {needle:?}:\n{}", text(&buf));
    }
    Ok(())
}

#[test]
fn workflows_panel_ascii_mode_has_no_box_drawing() {
    let mut d = data(&[Section::Workflows]);
    d.snap
        .as_mut()
        .unwrap()
        .workflows
        .push(workflow("abc", "gate_checking"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, true);
    let all = text(&buf);
    for ch in "╭╮╰╯│─┌┐└┘├┤┬┴┼▸●✓✗→⏎█░◐".chars() {
        assert!(
            !all.contains(ch),
            "unicode glyph {ch:?} in ascii mode:\n{all}"
        );
    }
}

#[test]
fn workflows_with_terminals_and_inbox_fit_110x40() {
    let mut d = data(&[Section::Terminals, Section::Inbox, Section::Workflows]);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(terminal("t1", "worker-1"));
    snap.inbox.push(InboxRow {
        id: 1,
        ts_ms: NOW,
        terminal: Some("t1".into()),
        kind: Some("HỎI".into()),
        text: "hello".into(),
        ..InboxRow::default()
    });
    snap.workflows.push(workflow("abc", "gate_checking"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    for size in [(110, 40), (60, 20)] {
        let buf = render(size, &state, &d, false);
        for title in ["Terminals", "Inbox", "Workflows"] {
            assert!(
                has(&buf, title),
                "missing title {title:?} at {size:?}:\n{}",
                text(&buf)
            );
        }
    }
}

#[test]
fn cmdline_short_input_shows_whole_text() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.cmd.text = "ls".into();
    state.cmd.cursor = 2;
    let buf = render((80, 24), &state, &d, false);
    let cmd_row = row_text(&buf, buf.area.height.saturating_sub(2));
    assert!(
        cmd_row.contains("agm> ls"),
        "short command cut: {cmd_row:?}"
    );
}

#[test]
fn terminals_task_sits_under_task_header() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(TermView {
        task: "TASK-XYZ".into(),
        tokens: Some(1234),
        ..terminal("t1", "worker-1")
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t1".into());
    let buf = render((220, 30), &state, &d, false);
    let char_pos = |row: &str, needle: &str| row.find(needle).map(|b| row[..b].chars().count());
    let rows: Vec<String> = (0..buf.area.height).map(|y| row_text(&buf, y)).collect();
    let header = rows
        .iter()
        .find(|r| r.contains(" task"))
        .expect("task header");
    let data_row = rows
        .iter()
        .find(|r| r.contains("TASK-XYZ"))
        .expect("task cell");
    assert_eq!(
        char_pos(header, " task").map(|p| p + 1),
        char_pos(data_row, "TASK-XYZ"),
        "task value not under its header:\n{header}\n{data_row}"
    );
}

#[test]
fn quota_panel_fits_content_not_half() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    let mut q = quota("opencode-go", 43_200, 49.0);
    q.resets_at_s = NOW / 1000 + 626 * 3_600 + 24 * 60;
    snap.quota.push(q);
    snap.terminals.push(terminal("t1", "worker-1"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((150, 40), &state, &d, false);
    let top = row_text(&buf, find(&buf, "Quota").1);
    let (term_x, _) = find(&buf, "Terminals");
    assert!(
        term_x < 75,
        "Quota should be narrower than 75 cols (Terminals started at {term_x}):\n{top}"
    );
    assert!(
        has(&buf, "opencode-go  mo ") && has(&buf, "49% left resets in 626h24m"),
        "quota row was cut:\n{}",
        text(&buf)
    );
}

#[test]
fn terminals_gets_remaining_width() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t1".into());
    let buf = render((150, 40), &state, &d, false);
    let top = row_text(&buf, find(&buf, "Quota").1);
    let quota_end = top.find("╮").map(|b| top[..b].chars().count()).unwrap();
    let term_start = top
        .match_indices("╭")
        .nth(1)
        .map(|(b, _)| top[..b].chars().count())
        .unwrap();
    assert_eq!(
        term_start,
        quota_end + 1,
        "Terminals must start right after Quota:\n{top}"
    );
    assert!(
        150 - term_start > 75,
        "Terminals should get more than half the width:\n{top}"
    );
    // Whole header tokens of the Terminals table (a substring check would let `last` satisfy `st`).
    let header = (0..buf.area.height)
        .map(|y| row_text(&buf, y))
        .find(|row| row.contains(" name ") && row.contains(" model "))
        .expect("terminals header row");
    let tokens: Vec<&str> = header
        .split(|c: char| c.is_whitespace() || c == '│')
        .filter(|t| !t.is_empty())
        .collect();
    for hdr in ["name", "app", "model", "st", "ctx", "tok", "task"] {
        assert!(
            tokens.contains(&hdr),
            "missing short header {hdr:?}: {header:?}"
        );
    }
    assert!(!tokens.contains(&"status"), "long header left: {header:?}");
}

/// Eleven agents, no inbox: the panels follow their content and Messages absorbs the rest.
fn many_terminals_no_inbox() -> GlobalData {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    for i in 0..12 {
        snap.quota.push(quota(&format!("provider-{i}"), 300, 80.0));
    }
    for i in 0..11 {
        snap.terminals
            .push(terminal(&format!("t{i}"), &format!("worker-{i}")));
    }
    d
}

#[test]
fn wide_overview_fits_content_and_inbox_is_three_rows() {
    let d = many_terminals_no_inbox();
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    for size in [(140, 40), (200, 50)] {
        let buf = render(size, &state, &d, false);
        let (_, _, _, inbox_h) = panel_rect(&buf, "Inbox (0)");
        assert_eq!(inbox_h, 3, "empty Inbox at {size:?}:\n{}", text(&buf));
        let (_, _, _, terms_h) = panel_rect(&buf, "Terminals");
        assert_eq!(terms_h, 14, "header + 11 rows + 2 borders at {size:?}");
        let (_, _, _, messages_h) = panel_rect(&buf, "Messages");
        assert!(
            messages_h > 8,
            "Messages must take the surplus instead of a fixed 8 rows: {messages_h}"
        );
        for title in ["Quota", "Terminals", "Inbox"] {
            let blanks = blank_inner_rows(&buf, title);
            assert!(
                blanks <= 1,
                "{title} has {blanks} blank inner rows at {size:?}:\n{}",
                text(&buf)
            );
        }
    }
}

fn shell(address: &str, name: &str, app: &str) -> TermView {
    TermView {
        app: app.into(),
        model: String::new(),
        effort: String::new(),
        ..terminal(address, name)
    }
}

#[test]
fn terminals_title_counts_agents_and_shells() {
    let mut d = data(&[Section::Terminals]);
    for i in 0..8 {
        d.snap
            .as_mut()
            .unwrap()
            .terminals
            .push(terminal(&format!("a{i}"), &format!("agent-{i}")));
    }
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    assert!(has(&buf, "Terminals (8 agents)"), "{}", text(&buf));

    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .push(shell("s1", "shell-1", "bash"));
    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .push(shell("s2", "shell-2", "pwsh"));
    let buf = render((140, 40), &state, &d, false);
    assert!(
        has(&buf, "Terminals (8 agents · 2 shells)"),
        "{}",
        text(&buf)
    );

    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .retain(|t| t.app == "bash" || t.app == "pwsh");
    let buf = render((140, 40), &state, &d, false);
    assert!(has(&buf, "Terminals (2 shells)"), "{}", text(&buf));
}

#[test]
fn terminals_hides_columns_that_are_all_dashes() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    for i in 0..3 {
        snap.terminals
            .push(empty_terminal(&format!("t{i}"), &format!("plain-{i}")));
    }
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let header = (0..buf.area.height)
        .map(|y| row_text(&buf, y))
        .find(|row| row.contains("name"))
        .expect("terminals header row");
    let headers: Vec<&str> = header
        .split(|c: char| c.is_whitespace() || c == '│')
        .filter(|t| !t.is_empty())
        .collect();
    for hidden in ["app", "model", "st", "ctx", "tok", "last", "task"] {
        assert!(
            !headers.contains(&hidden),
            "all-dash column {hidden:?} still shown: {header:?}"
        );
    }
    assert!(headers.contains(&"name"), "name column is always shown");
}

#[test]
fn terminals_agents_first_and_shells_dimmed() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(shell("s1", "shell-one", "bash"));
    snap.terminals.push(terminal("a1", "agent-one"));
    snap.terminals.push(shell("s2", "shell-two", "zsh"));
    snap.terminals.push(terminal("a2", "agent-two"));
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("s2".into());
    let buf = render((140, 40), &state, &d, false);
    let (_, agent1) = find(&buf, "agent-one");
    let (_, shell1) = find(&buf, "shell-one");
    let (_, agent2) = find(&buf, "agent-two");
    let (_, shell2) = find(&buf, "shell-two");
    assert!(
        agent1 < agent2 && agent2 < shell1 && shell1 < shell2,
        "visual order must be agents first, shells last: {agent1} {agent2} {shell1} {shell2}"
    );
    let th = theme(ThemeName::CatppuccinMocha);
    assert_eq!(fg_of(&buf, "shell-one"), th.muted, "shell row not dimmed");
    assert_ne!(fg_of(&buf, "agent-one"), th.muted, "agent row was dimmed");
}

#[test]
fn hit_map_records_what_the_overview_drew() {
    let mut d = data(&Section::DEFAULT);
    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .push(terminal("t1", "worker-one"));
    d.snap.as_mut().unwrap().inbox.push(InboxRow {
        id: 7,
        ts_ms: NOW,
        ..InboxRow::default()
    });
    d.snap.as_mut().unwrap().messages.push(MessageRow {
        id: 1,
        ts_ms: NOW,
        from: "t1".into(),
        to: "t2".into(),
        kind: "BÁO CÁO".into(),
        text: "distinct-message-hit".into(),
        ..MessageRow::default()
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let map = state.hit_map();

    let (tx, ty) = find(&buf, "worker-one");
    assert_eq!(
        hit(&map, tx, ty),
        Some(Hit::Row(RowTarget::Terminal("t1".into()))),
        "terminal row not hit-testable:\n{}",
        text(&buf)
    );
    let (ix, iy) = find(&buf, "#7");
    assert_eq!(
        hit(&map, ix, iy),
        Some(Hit::Row(RowTarget::Inbox(7))),
        "inbox row not hit-testable:\n{}",
        text(&buf)
    );
    let (terms_left, terms_top, _, _) = panel_rect(&buf, "Terminals");
    assert_eq!(
        hit(&map, terms_left, terms_top),
        Some(Hit::Border(BorderId::TopPairVertical)),
        "top-pair divider not recorded"
    );
    let (_, inbox_top, _, _) = panel_rect(&buf, "Inbox (1)");
    assert!(
        matches!(
            hit(&map, 5, inbox_top),
            Some(Hit::Border(BorderId::Horizontal(_)))
        ),
        "horizontal boundary not recorded: {:?}",
        hit(&map, 5, inbox_top)
    );
    let (msg_x, msg_y) = find(&buf, "distinct-message-hit");
    assert_eq!(
        hit(&map, msg_x, msg_y),
        Some(Hit::Row(RowTarget::Message(0))),
        "message row not hit-testable:\n{}",
        text(&buf)
    );
    let (_, messages_top, _, _) = panel_rect(&buf, "Messages");
    assert_eq!(
        hit(&map, 5, messages_top + 5),
        Some(Hit::Panel(HitPanel::Section(Section::Messages))),
        "messages panel not recorded"
    );
    let sections: Vec<Section> = map
        .panels
        .iter()
        .filter_map(|(_, p)| match p {
            HitPanel::Section(s) => Some(*s),
            HitPanel::Output | HitPanel::CmdLine | HitPanel::Tab(_) | HitPanel::SysSummary => None,
        })
        .collect();
    assert_eq!(
        sections,
        vec![
            Section::Quota,
            Section::Terminals,
            Section::Inbox,
            Section::Messages
        ]
    );
}

#[test]
fn hit_map_is_rebuilt_every_frame() {
    let mut d = data(&[Section::Terminals]);
    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .push(terminal("t1", "worker-one"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let _ = render((140, 40), &state, &d, false);
    assert!(state.hit_map().rows.iter().any(|(_, target)| matches!(
        target,
        RowTarget::Terminal(address) if address == "t1"
    )));

    d.snap.as_mut().unwrap().terminals = vec![terminal("t2", "worker-two")];
    let _ = render((140, 40), &state, &d, false);
    let map: HitMap = state.hit_map();
    assert!(map.rows.iter().any(|(_, target)| matches!(
        target,
        RowTarget::Terminal(address) if address == "t2"
    )));
    assert!(
        !map.rows.iter().any(|(_, target)| matches!(
            target,
            RowTarget::Terminal(address) if address == "t1"
        )),
        "stale row survived the redraw"
    );
}

#[test]
fn narrow_overview_stacks_content_fitted_panels() {
    let mut d = many_terminals_no_inbox();
    d.view = vec![Section::Inbox, Section::Terminals];
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((100, 40), &state, &d, false);
    let (_, _, _, inbox_h) = panel_rect(&buf, "Inbox (0)");
    let (_, _, _, terms_h) = panel_rect(&buf, "Terminals");
    assert_eq!(inbox_h, 3, "{}", text(&buf));
    assert_eq!(terms_h, 14, "{}", text(&buf));
    for title in ["Inbox", "Terminals"] {
        assert!(
            blank_inner_rows(&buf, title) <= 1,
            "{title} has blank rows:\n{}",
            text(&buf)
        );
    }
}

fn rect_inside(outer: ratatui::layout::Rect, inner: ratatui::layout::Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x.saturating_add(inner.width) <= outer.x.saturating_add(outer.width)
        && inner.y.saturating_add(inner.height) <= outer.y.saturating_add(outer.height)
}

fn rects_overlap(a: ratatui::layout::Rect, b: ratatui::layout::Rect) -> bool {
    a.width > 0
        && b.width > 0
        && a.height > 0
        && b.height > 0
        && a.x < b.x.saturating_add(b.width)
        && b.x < a.x.saturating_add(a.width)
        && a.y < b.y.saturating_add(b.height)
        && b.y < a.y.saturating_add(a.height)
}

fn dense_overview_data() -> GlobalData {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));
    snap.inbox.push(InboxRow {
        id: 1,
        ts_ms: NOW,
        ..InboxRow::default()
    });
    snap.messages.push(MessageRow {
        id: 1,
        ts_ms: NOW,
        from: "t1".into(),
        to: "t2".into(),
        kind: "BÁO CÁO".into(),
        text: "a message".into(),
        ..MessageRow::default()
    });
    d
}

fn assert_everything_inside_main(size: (u16, u16), d: &GlobalData) {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render(size, &state, d, false);
    let main = ratatui::layout::Rect::new(0, 0, size.0, size.1.saturating_sub(2));
    let map = state.hit_map();
    let all = map
        .panels
        .iter()
        // The command bar is deliberately below `main`, so it is the one target this check skips.
        .filter(|(_, panel)| !matches!(panel, HitPanel::CmdLine))
        .map(|(r, _)| *r)
        .chain(map.rows.iter().map(|(r, _)| *r))
        .chain(map.borders.iter().map(|(r, _)| *r));
    for rect in all {
        assert!(
            rect_inside(main, rect),
            "rect {rect:?} leaves main {main:?} at {size:?}:\n{}",
            text(&buf)
        );
    }
}

#[test]
fn every_rect_stays_inside_main_at_tiny_heights() {
    let d = dense_overview_data();
    for height in 1..=8 {
        assert_everything_inside_main((100, height), &d);
    }
    for height in 3..=10 {
        assert_everything_inside_main((140, height), &d);
    }
}

fn assert_no_panel_overlap(size: (u16, u16), d: &GlobalData) {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render(size, &state, d, false);
    let map = state.hit_map();
    for i in 0..map.panels.len() {
        for j in i + 1..map.panels.len() {
            assert!(
                !rects_overlap(map.panels[i].0, map.panels[j].0),
                "panels {:?} and {:?} overlap at {size:?}:\n{}",
                map.panels[i],
                map.panels[j],
                text(&buf)
            );
        }
    }
}

#[test]
fn no_panels_overlap_at_tiny_heights() {
    let d = dense_overview_data();
    for height in 1..=8 {
        assert_no_panel_overlap((100, height), &d);
    }
    for height in 3..=10 {
        assert_no_panel_overlap((140, height), &d);
    }
}

#[test]
fn top_pair_floor_is_one_panel_and_cap_does_not_squeeze_messages() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));

    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    for title in ["Quota", "Terminals", "Inbox"] {
        let blanks = blank_inner_rows(&buf, title);
        assert!(
            blanks <= 1,
            "{title} has {blanks} blank inner rows:\n{}",
            text(&buf)
        );
    }

    // Only 8 rows for the content area: 60% of (8 - 4) is 2, so the pair must not be
    // inflated to 6 rows — Messages keeps the space nobody else needs.
    d.view = vec![Section::Quota, Section::Terminals];
    let buf = render((140, 10), &state, &d, false);
    let (_, _, _, pair_h) = panel_rect(&buf, "Quota");
    let (_, _, _, messages_h) = panel_rect(&buf, "Messages");
    assert_eq!(
        pair_h,
        3,
        "top pair floor must be MIN_SECTION_H:\n{}",
        text(&buf)
    );
    assert!(
        messages_h >= 5,
        "Messages was squeezed to {messages_h} rows:\n{}",
        text(&buf)
    );
}

#[test]
fn tiny_heights_two_and_three_stay_inside_main() {
    let d = dense_overview_data();
    for height in [2, 3] {
        assert_everything_inside_main((140, height), &d);
        assert_no_panel_overlap((140, height), &d);
    }
}

#[test]
fn scrolled_table_row_rects_match_drawn_rows() {
    let mut d = data(&[Section::Terminals]);
    for i in 0..45 {
        d.snap
            .as_mut()
            .unwrap()
            .terminals
            .push(terminal(&format!("t{i}"), &format!("worker-{i}")));
    }
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_terminal = Some("t44".into());
    let buf = render((140, 15), &state, &d, false);
    let map = state.hit_map();
    let (x, y) = find(&buf, "worker-44");
    let rect = map
        .rows
        .iter()
        .find(|(_, target)| matches!(target, RowTarget::Terminal(address) if address == "t44"))
        .expect("selected terminal row")
        .0;
    assert_eq!(
        rect.y,
        y,
        "hit row must sit on the drawn row:\n{}",
        text(&buf)
    );
    assert_eq!(
        hit(&map, x, y),
        Some(Hit::Row(RowTarget::Terminal("t44".into()))),
        "the selected row below the first page must be hit-testable:\n{}",
        text(&buf)
    );
    let (ix, iy) = find(&buf, "worker-40");
    assert_eq!(
        hit(&map, ix, iy),
        Some(Hit::Row(RowTarget::Terminal("t40".into()))),
        "the first visible scrolled row must be hit-testable too"
    );

    let mut d = data(&[Section::Inbox]);
    for i in 0..20 {
        d.snap.as_mut().unwrap().inbox.push(InboxRow {
            id: i,
            ts_ms: NOW,
            text: format!("item-{i}"),
            ..InboxRow::default()
        });
    }
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.sel_inbox = Some(19);
    let buf = render((140, 14), &state, &d, false);
    let map = state.hit_map();
    let (ix, iy) = find(&buf, "item-19");
    assert_eq!(
        hit(&map, ix, iy),
        Some(Hit::Row(RowTarget::Inbox(19))),
        "scrolled inbox row must be hit-testable:\n{}",
        text(&buf)
    );
}

#[test]
fn empty_terminals_panel_is_three_rows() {
    let d = data(&[Section::Terminals]);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let (_, _, _, h) = panel_rect(&buf, "Terminals");
    assert_eq!(
        h,
        3,
        "empty Terminals is a border and one dash line:\n{}",
        text(&buf)
    );
}

#[test]
fn top_pair_bridged_sections_use_their_column_width() {
    let mut d = data(&[Section::Usage, Section::System]);
    let snap = d.snap.as_mut().unwrap();
    snap.usage_summary.incomplete_coverage = true;
    snap.usage_summary.four_months_start_day =
        "2026-01-01 (then a deliberately long label so the warning wraps in a half-width column)"
            .repeat(3);
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((120, 40), &state, &d, false);
    // Measured at the real 60-column width the warning wraps many times; at 120 columns it fits
    // on far fewer lines, which used to leave the panel too short for its content.
    let (_, _, _, usage_h) = panel_rect(&buf, "Usage");
    assert!(
        usage_h >= 8,
        "Usage was sized for the whole window, not its 60-column half: {usage_h}\n{}",
        text(&buf)
    );
}

#[test]
fn output_overlay_hides_covered_hit_entries() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    for i in 0..11 {
        snap.terminals
            .push(terminal(&format!("t{i}"), &format!("worker-{i}")));
    }
    d.output = Some(
        (0..40)
            .map(|i| format!("out-{i:02}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let map = state.hit_map();
    let (_, output_top, _, output_h) = panel_rect(&buf, "Output");
    let output = ratatui::layout::Rect::new(0, output_top, 140, output_h);
    assert!(
        map.panels
            .iter()
            .any(|(r, p)| *p == HitPanel::Output && *r == output),
        "the Output panel itself must be in the hit map:\n{}",
        text(&buf)
    );
    let covered = map
        .panels
        .iter()
        .map(|(r, p)| (*r, format!("{p:?}")))
        .chain(map.rows.iter().map(|(r, t)| (*r, format!("{t:?}"))))
        .chain(map.borders.iter().map(|(r, b)| (*r, format!("{b:?}"))))
        .filter(|(r, label)| {
            !matches!(label.as_str(), "Output" | "OutputTop") && r.y < output.bottom()
        })
        .collect::<Vec<_>>();
    assert!(
        covered.iter().all(|(r, _)| r.bottom() <= output_top),
        "hidden entries survived under Output: {covered:?}:\n{}",
        text(&buf)
    );
    assert_eq!(
        hit(&map, 5, output_top),
        Some(Hit::Border(BorderId::OutputTop)),
        "Output's top boundary must be draggable"
    );
    assert_eq!(
        hit(&map, 5, output_top + 2),
        Some(Hit::Panel(HitPanel::Output)),
        "clicking the Output body must not hit a hidden panel"
    );
}

#[test]
fn scrolled_message_row_rects_match_drawn_lines() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    let fillers = ['q', 'w', 'x', 'z'];
    for (i, filler) in fillers.iter().enumerate() {
        snap.messages.push(MessageRow {
            id: i as i64 + 1,
            ts_ms: NOW,
            from: format!("from{i}"),
            to: format!("to{i}"),
            kind: "BÁO CÁO".into(),
            text: format!("P{i} {}", filler.to_string().repeat(500)),
            ..MessageRow::default()
        });
    }
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    for scroll in 1..=12u16 {
        state.scroll.insert(Section::Messages, scroll);
        let buf = render((100, 30), &state, &d, false);
        let map = state.hit_map();
        let (left, top, width, height) = panel_rect(&buf, "Messages");
        let inner = ratatui::layout::Rect::new(left + 1, top + 1, width - 2, height - 2);
        let rows: Vec<(ratatui::layout::Rect, &RowTarget)> = map
            .rows
            .iter()
            .filter(|(_, target)| matches!(target, RowTarget::Message(_)))
            .map(|(rect, target)| (*rect, target))
            .collect();
        assert!(
            !rows.is_empty(),
            "scroll {scroll}: no message rows recorded:\n{}",
            text(&buf)
        );
        for (i, (rect, _)) in rows.iter().enumerate() {
            assert!(
                rect_inside(inner, *rect),
                "scroll {scroll}: message rect {rect:?} leaves Messages inner {inner:?}:\n{}",
                text(&buf)
            );
            for (other, _) in rows.iter().skip(i + 1) {
                assert!(
                    !rects_overlap(*rect, *other),
                    "scroll {scroll}: message rects {rect:?} and {other:?} overlap:\n{}",
                    text(&buf)
                );
            }
        }
        // Each drawn row carries a message header (`from{i}`) or nothing but that message's filler
        // character, so the row itself says which message must own it.
        for y in inner.y..inner.y + inner.height {
            let line = row_text(&buf, y);
            let content: String = line
                .chars()
                .skip(inner.x as usize)
                .take(inner.width as usize)
                .collect();
            if content.trim().is_empty() {
                continue;
            }
            let expected = (0..fillers.len())
                .find(|i| content.contains(&format!("from{i}")))
                .or_else(|| (0..fillers.len()).find(|i| content.contains(&format!("P{i}"))))
                .or_else(|| (0..fillers.len()).find(|i| content.chars().any(|c| c == fillers[*i])));
            let Some(i) = expected else {
                panic!(
                    "scroll {scroll}: row {y} belongs to no message: {content:?}\n{}",
                    text(&buf)
                );
            };
            assert_eq!(
                hit(&map, inner.x + 1, y),
                Some(Hit::Row(RowTarget::Message(i))),
                "scroll {scroll}: row {y} was drawn for message {i} but hit another target: {content:?}\n{}",
                text(&buf)
            );
        }
    }
}

#[test]
fn message_hit_rows_follow_ratatui_wrap_for_edge_cases() {
    let mut d = data(&[Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    let texts = [
        "1234567890   123456789".to_string(),
        "1234567890 ".to_string(),
        "漢".repeat(9),
        "AFTER-EDGE-CASES".to_string(),
    ];
    for (i, message_text) in texts.iter().enumerate() {
        snap.messages.push(MessageRow {
            id: i as i64 + 1,
            ts_ms: NOW,
            from: format!("from{i}"),
            to: format!("to{i}"),
            kind: "BÁO CÁO".into(),
            text: message_text.clone(),
            ..MessageRow::default()
        });
    }
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((12, 50), &state, &d, false);
    let map = state.hit_map();
    let (left, top, width, height) = panel_rect(&buf, "Messages");
    let inner = ratatui::layout::Rect::new(left + 1, top + 1, width - 2, height - 2);
    let tops: Vec<u16> = (0..texts.len())
        .map(|i| find(&buf, &format!("from{i}")).1)
        .collect();
    for (i, &message_top) in tops.iter().enumerate() {
        let rect = map
            .rows
            .iter()
            .find(|(_, target)| matches!(target, RowTarget::Message(m) if *m == i))
            .map(|(rect, _)| *rect)
            .unwrap_or_else(|| panic!("no hit row for message {i}:\n{}", text(&buf)));
        assert_eq!(
            rect.y,
            message_top,
            "message {i} rect must start where its header was drawn:\n{}",
            text(&buf)
        );
        let Some(&next_top) = tops.get(i + 1) else {
            break;
        };
        assert_eq!(
            rect.height,
            next_top - message_top,
            "message {i} rect must cover exactly the rows ratatui drew (multi-space, trailing \
             space, wide chars):\n{}",
            text(&buf)
        );
        for y in message_top..next_top {
            assert_eq!(
                hit(&map, inner.x + 1, y),
                Some(Hit::Row(RowTarget::Message(i))),
                "row {y} was drawn for message {i} but hit another target:\n{}",
                text(&buf)
            );
        }
    }
    assert_eq!(
        hit(&map, inner.x + 1, *tops.last().unwrap()),
        Some(Hit::Row(RowTarget::Message(texts.len() - 1))),
        "the last message's first drawn line must be hit-testable:\n{}",
        text(&buf)
    );
}

fn assert_no_row_overlap(size: (u16, u16), d: &GlobalData) {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render(size, &state, d, false);
    let map = state.hit_map();
    for i in 0..map.rows.len() {
        for j in i + 1..map.rows.len() {
            assert!(
                !rects_overlap(map.rows[i].0, map.rows[j].0),
                "rows {:?} and {:?} overlap at {size:?}:\n{}",
                map.rows[i],
                map.rows[j],
                text(&buf)
            );
        }
    }
}

#[test]
fn row_rects_never_overlap() {
    let d = dense_overview_data();
    for height in 1..=10 {
        assert_no_row_overlap((100, height), &d);
        assert_no_row_overlap((140, height), &d);
    }
}

#[test]
fn zero_sized_panels_are_not_recorded_in_the_hit_map() {
    let mut d = data(&[Section::Quota, Section::Terminals]);
    let long_provider = "p".repeat(300);
    d.snap
        .as_mut()
        .unwrap()
        .quota
        .push(quota(&long_provider, 300, 80.0));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let _buf = render((120, 30), &state, &d, false);
    let map = state.hit_map();
    assert!(
        map.panels
            .iter()
            .all(|(rect, _)| rect.width > 0 && rect.height > 0),
        "a zero-sized panel reached the hit map: {:?}",
        map.panels
    );
    assert!(
        !map.panels
            .iter()
            .any(|(_, panel)| *panel == HitPanel::Section(Section::Terminals)),
        "the 0-column Terminals panel must not be recorded: {:?}",
        map.panels
    );
}

#[test]
fn dropped_sections_have_no_hit_entries() {
    // 100x8 leaves 6 content rows: Quota survives with 2 rows, Terminals and Inbox are dropped,
    // Messages keeps its 4 rows.
    let d = dense_overview_data();
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((100, 8), &state, &d, false);
    let map = state.hit_map();
    for dropped in [Section::Terminals, Section::Inbox] {
        assert!(
            !map.panels
                .iter()
                .any(|(_, panel)| *panel == HitPanel::Section(dropped)),
            "{dropped:?} was dropped from the layout but is still a panel:\n{}",
            text(&buf)
        );
    }
    assert!(
        !map.rows
            .iter()
            .any(|(_, target)| matches!(target, RowTarget::Terminal(_) | RowTarget::Inbox(_))),
        "a dropped table still recorded rows:\n{}",
        text(&buf)
    );
    let visible = [
        Section::Quota,
        Section::Terminals,
        Section::Inbox,
        Section::Messages,
    ];
    let dropped_index = |sec: Section| visible.iter().position(|s| *s == sec).unwrap();
    for dropped in [Section::Terminals, Section::Inbox] {
        let index = dropped_index(dropped);
        assert!(
            !map.borders
                .iter()
                .any(|(_, border)| *border == BorderId::Horizontal(index)),
            "a dropped section left Horizontal({index}) in the hit map:\n{}",
            text(&buf)
        );
    }
    assert!(
        map.panels
            .iter()
            .any(|(_, panel)| *panel == HitPanel::Section(Section::Messages)),
        "Messages must still be drawn:\n{}",
        text(&buf)
    );
}

#[test]
fn message_row_rects_follow_wrapped_height() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.messages.push(MessageRow {
        id: 1,
        ts_ms: NOW,
        from: "t1".into(),
        to: "t2".into(),
        kind: "BÁO CÁO".into(),
        text: "x".repeat(250),
        ..MessageRow::default()
    });
    snap.messages.push(MessageRow {
        id: 2,
        ts_ms: NOW,
        from: "t1".into(),
        to: "t2".into(),
        kind: "BÁO CÁO".into(),
        text: "second-message".into(),
        ..MessageRow::default()
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((100, 30), &state, &d, false);
    let map = state.hit_map();
    let r0 = map
        .rows
        .iter()
        .find(|(_, target)| matches!(target, RowTarget::Message(0)))
        .expect("message 0 row")
        .0;
    let r1 = map
        .rows
        .iter()
        .find(|(_, target)| matches!(target, RowTarget::Message(1)))
        .expect("message 1 row")
        .0;
    assert!(
        r0.height >= 3,
        "a 250-cell message wraps into header + 3 text rows, got {r0:?}:\n{}",
        text(&buf)
    );
    assert_eq!(r1.y, r0.y + r0.height, "rows must be stacked without gaps");
    let (x, y) = find(&buf, "second-message");
    assert_eq!(
        hit(&map, x, y),
        Some(Hit::Row(RowTarget::Message(1))),
        "message 1 rect is not where its text was drawn:\n{}",
        text(&buf)
    );
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn down(column: u16, row: u16) -> MouseEvent {
    mouse(MouseEventKind::Down(MouseButton::Left), column, row)
}

fn drag(column: u16, row: u16) -> MouseEvent {
    mouse(MouseEventKind::Drag(MouseButton::Left), column, row)
}

fn up(column: u16, row: u16) -> MouseEvent {
    mouse(MouseEventKind::Up(MouseButton::Left), column, row)
}

/// Every recorded horizontal boundary must sit on the bottom row of the group it resizes:
/// `Horizontal(2)` is the pair's lower edge, `Horizontal(3)` Inbox's.
#[test]
fn horizontal_borders_match_the_group_above_them() {
    let d = dense_overview_data();

    // Wide: the first two sections are one group, so its boundary is Horizontal(2).
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let map = state.hit_map();

    let (_, qy, _, qh) = panel_rect(&buf, "Quota");
    let (_, ty, _, th) = panel_rect(&buf, "Terminals");
    let (_, iy, _, ih) = panel_rect(&buf, "Inbox");
    let (_, my, _, _) = panel_rect(&buf, "Messages");
    assert_eq!(qy + qh, ty + th, "the top pair shares one height");

    let mut borders: Vec<(u16, BorderId)> = map
        .borders
        .iter()
        .filter_map(|(rect, id)| match id {
            BorderId::Horizontal(i) => Some((rect.y, BorderId::Horizontal(*i))),
            _ => None,
        })
        .collect();
    borders.sort_by_key(|(y, _)| *y);
    assert_eq!(
        borders,
        vec![
            (qy + qh, BorderId::Horizontal(2)),
            (iy + ih, BorderId::Horizontal(3)),
        ],
        "each Horizontal(i) belongs to the group that ends on its row"
    );
    assert_eq!(iy, qy + qh, "Inbox starts on the pair's lower boundary");
    assert_eq!(my, iy + ih, "Messages starts on Inbox's lower boundary");

    // Narrow: every stacked group gets its own boundary: Horizontal(1) above Terminals,
    // Horizontal(2) above Inbox and Horizontal(3) above Messages.
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((100, 40), &state, &d, false);
    let map = state.hit_map();
    let (_, qy, _, qh) = panel_rect(&buf, "Quota");
    let (_, ty, _, th) = panel_rect(&buf, "Terminals");
    let (_, iy, _, ih) = panel_rect(&buf, "Inbox");
    let (_, my, _, _) = panel_rect(&buf, "Messages");
    assert_eq!(ty, qy + qh, "Terminals starts below Quota");
    assert_eq!(iy, ty + th, "Inbox starts below Terminals");
    assert_eq!(my, iy + ih, "Messages starts below Inbox");

    let mut borders: Vec<(u16, BorderId)> = map
        .borders
        .iter()
        .filter_map(|(rect, id)| match id {
            BorderId::Horizontal(i) => Some((rect.y, BorderId::Horizontal(*i))),
            _ => None,
        })
        .collect();
    borders.sort_by_key(|(y, _)| *y);
    assert_eq!(
        borders,
        vec![
            (ty, BorderId::Horizontal(1)),
            (iy, BorderId::Horizontal(2)),
            (my, BorderId::Horizontal(3)),
        ],
        "the narrow layout has a boundary above every stacked group"
    );
}

#[test]
fn mouse_drag_changes_the_next_frames_rects() {
    // Enough terminals that the pair really wants more rows than its floor.
    let mut d = dense_overview_data();
    let snap = d.snap.as_mut().unwrap();
    for i in 2..=8 {
        snap.terminals
            .push(terminal(&format!("t{i}"), &format!("worker-{i}")));
    }
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);

    let (_, qy, _, qh) = panel_rect(&buf, "Quota");
    let (_, iy, _, ih) = panel_rect(&buf, "Inbox");
    let (_, _, _, mh) = panel_rect(&buf, "Messages");
    assert!(qh > 3, "the pair needs room before it can shrink: {qh}");
    assert_eq!(iy, qy + qh);

    // Drag the pair / Inbox boundary four rows up through `on_mouse`.
    let boundary = state
        .hit_map()
        .borders
        .iter()
        .find_map(|(rect, id)| (*id == BorderId::Horizontal(2)).then_some(rect.y))
        .expect("pair boundary recorded");
    assert_eq!(boundary, qy + qh);
    let target = boundary - 4;
    let (changed, effect) = state.on_mouse(down(5, boundary), &d, 1_000);
    assert!(!changed, "a plain border click only arms the drag");
    assert_eq!(effect, GEffect::None);
    let (changed, effect) = state.on_mouse(drag(5, target), &d, 1_100);
    assert!(changed);
    assert_eq!(effect, GEffect::None);

    let buf = render((140, 40), &state, &d, false);
    let (_, qy2, _, qh2) = panel_rect(&buf, "Quota");
    let (_, ty2, _, th2) = panel_rect(&buf, "Terminals");
    let (_, iy2, _, ih2) = panel_rect(&buf, "Inbox");
    let (_, _, _, mh2) = panel_rect(&buf, "Messages");
    assert_eq!(qy2 + qh2, target, "Quota bottom follows the pointer");
    assert_eq!(ty2 + th2, target, "both top-pair panels shrink together");
    assert_eq!(iy2, target, "the group below starts on the new boundary");
    assert_eq!(ih2, ih, "Inbox keeps its content-fitted height");
    assert!(mh2 > mh, "Messages absorbed the freed rows");

    let (_, effect) = state.on_mouse(up(5, target), &d, 1_200);
    match effect {
        GEffect::SaveLayout(text) => assert!(text.contains("h2="), "{text}"),
        other => panic!("Up did not persist the layout: {other:?}"),
    }
}

#[test]
fn mouse_drag_top_pair_divider_changes_drawn_widths() {
    let d = dense_overview_data();
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);

    let (qx, qy, qw, _) = panel_rect(&buf, "Quota");
    let (tx, _, _, _) = panel_rect(&buf, "Terminals");
    assert_eq!(tx, qx + qw, "Terminals starts where Quota ends");
    let (border_x, border_w) = state
        .hit_map()
        .borders
        .iter()
        .find_map(|(rect, id)| (*id == BorderId::TopPairVertical).then_some((rect.x, rect.width)))
        .expect("top-pair divider recorded");
    assert!(border_w >= 1);

    state.on_mouse(down(border_x, qy + 1), &d, 1_000);
    let (changed, _) = state.on_mouse(drag(90, qy + 1), &d, 1_100);
    assert!(changed);
    let (_, effect) = state.on_mouse(up(90, qy + 1), &d, 1_200);
    assert!(matches!(effect, GEffect::SaveLayout(_)));

    let buf = render((140, 40), &state, &d, false);
    let (_, _, qw2, _) = panel_rect(&buf, "Quota");
    let (tx2, _, tw2, _) = panel_rect(&buf, "Terminals");
    assert_eq!(qw2, 90, "the left panel takes the dragged width");
    assert_eq!(tx2, 90, "the right panel starts on the divider");
    assert_eq!(tw2, 50);
}

#[test]
fn border_drag_is_ignored_in_a_window_too_short_for_the_floors() {
    // 40x10 leaves an 8-row content area: three groups plus Messages cannot keep their floors,
    // so `apply_height_overrides` ignores every stored ratio. Dragging must not arm either.
    let d = dense_overview_data();
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let before = text(&render((40, 10), &state, &d, false));

    let (id, boundary) = state
        .hit_map()
        .borders
        .iter()
        .find_map(|(rect, id)| matches!(id, BorderId::Horizontal(_)).then_some((*id, *rect)))
        .expect("a horizontal boundary is still drawn in the cramped layout");
    let x = boundary.x + boundary.width / 2;
    let target = boundary.y.saturating_sub(2);

    let (changed, effect) = state.on_mouse(down(x, boundary.y), &d, 1_000);
    assert!(!changed, "{id:?} reported a change when only arming");
    assert_eq!(effect, GEffect::None);
    let (changed, effect) = state.on_mouse(drag(x, target), &d, 1_100);
    assert!(
        !changed,
        "{id:?} moved in a window too short for its floors"
    );
    assert_eq!(effect, GEffect::None);
    let (changed, effect) = state.on_mouse(up(x, target), &d, 1_200);
    assert!(!changed);
    assert_eq!(effect, GEffect::None, "{id:?} was persisted");
    assert!(
        state.layout.is_empty(),
        "a no-op drag stored a stale override: {:?}",
        state.layout
    );
    assert_eq!(
        text(&render((40, 10), &state, &d, false)),
        before,
        "the cramped frame changed after an ignored drag"
    );
}

#[test]
fn layout_override_survives_window_shrinks_end_to_end() {
    let d = dense_overview_data();
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.layout.set_top_pair_width(0.4);
    state.layout.set_height(2, 0.5);
    state.layout.set_height(3, 0.3);

    // The stored ratios are applied to the drawn frame, not just to a unit-test vector.
    let buf = render((140, 40), &state, &d, false);
    let (_, qy, qw, qh) = panel_rect(&buf, "Quota");
    let (_, my, _, mh) = panel_rect(&buf, "Messages");
    assert_eq!(qw, 56, "40 % of 140 columns goes to the left panel");
    assert_eq!(qh, 19, "half of the 38-row content area goes to the pair");
    assert_eq!(my, qy + qh + (panel_rect(&buf, "Inbox").3));
    assert!(mh >= 4, "Messages keeps its floor: {mh}");

    // A much shorter, narrower window recomputes the same ratios instead of replaying rows.
    for size in [(100, 17), (40, 10)] {
        let buf = render(size, &state, &d, false);
        let main = ratatui::layout::Rect::new(0, 0, size.0, size.1.saturating_sub(2));
        let map = state.hit_map();
        let rects = map
            .panels
            .iter()
            .filter(|(_, panel)| !matches!(panel, HitPanel::CmdLine))
            .map(|(rect, _)| *rect)
            .chain(map.borders.iter().map(|(rect, _)| *rect))
            .chain(map.rows.iter().map(|(rect, _)| *rect));
        for rect in rects {
            assert!(
                rect_inside(main, rect),
                "{rect:?} leaves main {main:?} at {size:?}:\n{}",
                text(&buf)
            );
        }
        for i in 0..map.panels.len() {
            for j in i + 1..map.panels.len() {
                assert!(
                    !rects_overlap(map.panels[i].0, map.panels[j].0),
                    "panels {:?} and {:?} overlap at {size:?}:\n{}",
                    map.panels[i],
                    map.panels[j],
                    text(&buf)
                );
            }
        }
        // Rendering a smaller frame never drops the user's ratios.
        assert_eq!(state.layout.top_pair_width, Some(0.4));
        assert_eq!(state.layout.height(2), Some(0.5));
        assert_eq!(state.layout.height(3), Some(0.3));
    }
}

fn terminals_header_tokens(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| row_text(buf, y))
        .find(|row| row.contains(" name ") && row.contains(" model "))
        .expect("terminals header row")
        .split(|c: char| c.is_whitespace() || c == '│')
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

#[test]
fn terminals_dir_column_uses_leftover_width() {
    let mut d = data(&[Section::Terminals]);
    d.snap
        .as_mut()
        .unwrap()
        .terminals
        .push(terminal("t1", "worker-one"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);

    let tokens = terminals_header_tokens(&buf);
    let order = [
        "name", "app", "model", "dir", "st", "ctx", "tok", "last", "task",
    ];
    let positions: Vec<usize> = order
        .iter()
        .map(|hdr| {
            tokens
                .iter()
                .position(|t| t == hdr)
                .unwrap_or_else(|| panic!("missing {hdr:?} in {tokens:?}:\n{}", text(&buf)))
        })
        .collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "wrong header order: {tokens:?}"
    );
    let (_, y) = find(&buf, "worker-one");
    assert!(
        row_text(&buf, y).contains("D:/p/agmag"),
        "dir not on the terminal row:\n{}",
        text(&buf)
    );
}

#[test]
fn terminals_dir_hidden_when_every_cwd_is_empty() {
    let mut d = data(&[Section::Terminals]);
    d.snap.as_mut().unwrap().terminals.push(TermView {
        cwd: String::new(),
        ..terminal("t1", "worker-one")
    });
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((140, 40), &state, &d, false);
    let tokens = terminals_header_tokens(&buf);
    assert!(!tokens.iter().any(|t| t == "dir"), "dir header: {tokens:?}");
}

#[test]
fn terminals_dir_never_steals_existing_columns() {
    let mut d = data(&Section::DEFAULT);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("claude", 300, 80.0));
    snap.terminals.push(terminal("t1", "worker-1"));
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((150, 40), &state, &d, false);

    let tokens = terminals_header_tokens(&buf);
    for hdr in ["name", "app", "model", "st", "ctx", "tok", "task"] {
        assert!(
            tokens.iter().any(|t| t == hdr),
            "dir stole {hdr:?}: {tokens:?}"
        );
    }
    let (_, y) = find(&buf, "worker-1");
    if tokens.iter().any(|t| t == "dir") {
        assert!(
            row_text(&buf, y).contains("D:/p"),
            "dir cell not on the terminal row:\n{}",
            text(&buf)
        );
    }
}

fn long_cwd_terminal() -> TermView {
    TermView {
        cwd: "D:/Project/agmag.wt/a-very-long-worktree-name/sub".into(),
        ..terminal("t1", "worker-one")
    }
}

#[test]
fn terminals_dir_is_shortened_not_wrapped() {
    let mut d = data(&[Section::Terminals]);
    d.snap.as_mut().unwrap().terminals.push(long_cwd_terminal());
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, false);

    let (_, y) = find(&buf, "worker-one");
    let row = row_text(&buf, y);
    let cell = row
        .split_whitespace()
        .find(|part| part.starts_with("…/"))
        .unwrap_or_else(|| panic!("no shortened dir cell:\n{row}\n{}", text(&buf)));
    assert!(cell.starts_with("…/"), "cell: {cell:?}");
    assert_eq!(
        content_rows(&buf)
            .filter(|&row_y| row_text(&buf, row_y).contains('…'))
            .count(),
        1,
        "dir wrapped onto more than one line:\n{}",
        text(&buf)
    );
}

#[test]
fn dir_column_ascii_mode() {
    let mut d = data(&[Section::Terminals]);
    d.snap.as_mut().unwrap().terminals.push(long_cwd_terminal());
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &d, true);

    let (_, y) = find(&buf, "worker-one");
    let row = row_text(&buf, y);
    let cell = row
        .split_whitespace()
        .find(|part| part.starts_with(".../"))
        .unwrap_or_else(|| panic!("no ascii dir cell:\n{row}\n{}", text(&buf)));
    assert!(cell.starts_with(".../"), "cell: {cell:?}");
    assert!(!text(&buf).contains('…'), "unicode ellipsis in ascii mode");
}

fn sample_system() -> SysStats {
    SysStats {
        cpu: Some(CpuStats {
            usage_percent: 23.0,
            logical_cores: 4,
            per_core_percent: vec![23.0; 4],
        }),
        memory: Some(MemStats::new(100, 61, 0, 0)),
        disks: vec![DiskStats::new("C:\\", "NTFS", 100, 22, false)],
        agents: Vec::new(),
    }
}

fn data_with_system() -> GlobalData {
    let mut d = data(&Section::DEFAULT);
    d.snap.as_mut().unwrap().system = Some(sample_system());
    d
}

fn top_bar_x(buf: &Buffer, text: &str) -> u16 {
    let line = row_text(buf, 0);
    let byte = line
        .find(text)
        .unwrap_or_else(|| panic!("missing {text:?}: {line}"));
    line[..byte].chars().count() as u16
}

#[test]
fn top_bar_styles_active_padding_inactive_parts_and_hovered_label() {
    let d = data_with_system();
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let palette = theme(state.theme);
    let buf = render((160, 30), &state, &d, false);
    let active = top_bar_x(&buf, " ⌂ Overview ");
    for x in active..active + 12 {
        let cell = &buf[(x, 0)];
        assert_eq!(cell.fg, palette.accent);
        assert!(cell.modifier.contains(Modifier::BOLD | Modifier::REVERSED));
    }

    let icon = top_bar_x(&buf, "◔ Quota");
    let label = icon + 2;
    let ev = MouseEvent {
        kind: MouseEventKind::Moved,
        column: icon - 1,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    state.on_mouse(ev, &d, NOW);
    let hovered = render((160, 30), &state, &d, false);
    for x in label..label + 5 {
        assert!(hovered[(x, 0)].modifier.contains(Modifier::UNDERLINED));
        assert_eq!(hovered[(x, 0)].fg, palette.selected);
    }
    assert_eq!(buf[(label, 0)].fg, palette.muted);
    assert_eq!(hovered[(icon, 0)].fg, palette.accent);
    for x in [icon - 1, icon, icon + 1, label + 5] {
        assert!(!hovered[(x, 0)].modifier.contains(Modifier::UNDERLINED));
    }
}

#[test]
fn top_bar_hover_is_suppressed_by_popup_and_output() {
    for popup in [true, false] {
        let mut d = data_with_system();
        let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
        // Hover works on a single-section view as well as on Overview.
        state.set_tab(ViewTab::Section(Section::Usage), &d);
        let buf = render((160, 30), &state, &d, false);
        let quota = top_bar_x(&buf, "Quota");
        let ev = MouseEvent {
            kind: MouseEventKind::Moved,
            column: quota,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(state.on_mouse(ev, &d, NOW), (true, GEffect::None));

        if popup {
            state.popup = Some(Popup::Confirm {
                prompt: "Confirm?".into(),
                input: String::new(),
            });
        } else {
            d.output = Some("Output".into());
        }
        let buf = render((160, 30), &state, &d, false);
        assert!(!buf[(quota, 0)].modifier.contains(Modifier::UNDERLINED));
        assert_eq!(state.on_mouse(ev, &d, NOW), (false, GEffect::None));

        state.popup = None;
        d.output = None;
        let buf = render((160, 30), &state, &d, false);
        assert!(!buf[(quota, 0)].modifier.contains(Modifier::UNDERLINED));
    }
}

#[test]
fn top_bar_count_colors_follow_inbox_urgency_and_active_workflows() {
    let mut d = data_with_system();
    let snap = d.snap.as_mut().unwrap();
    snap.terminals.push(terminal("agent", "worker"));
    snap.inbox.push(InboxRow {
        source: "message".into(),
        kind: Some("REPORT".into()),
        ..InboxRow::default()
    });
    snap.workflows.push(WorkflowView {
        task_id: "task".into(),
        tier: "1".into(),
        attempt: 1,
        state: "working".into(),
        terminal: "-".into(),
        age_s: 0,
        last_error: None,
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let palette = theme(state.theme);
    let buf = render((160, 30), &state, &d, false);
    for (name, color) in [
        ("Terminals 1", palette.muted),
        ("Inbox 1", palette.muted),
        ("Workflows 1", palette.warn),
    ] {
        let x = top_bar_x(&buf, name) + name.len() as u16 - 1;
        assert_eq!(buf[(x, 0)].fg, color, "{name}");
        assert!(!buf[(x, 0)].modifier.contains(Modifier::BOLD));
    }

    d.snap.as_mut().unwrap().inbox[0].kind = Some("QUESTION".into());
    let buf = render((160, 30), &state, &d, false);
    let x = top_bar_x(&buf, "Inbox 1") + 6;
    assert_eq!(buf[(x, 0)].fg, palette.error);
    assert!(buf[(x, 0)].modifier.contains(Modifier::BOLD));

    state.set_tab(ViewTab::Section(Section::Inbox), &d);
    let buf = render((160, 30), &state, &d, false);
    let x = top_bar_x(&buf, "Inbox 1") + 6;
    assert_eq!(buf[(x, 0)].fg, palette.error);
    assert_eq!(buf[(x, 0)].bg, palette.accent);
    assert!(buf[(x, 0)].modifier.contains(Modifier::BOLD));
    assert!(!buf[(x, 0)].modifier.contains(Modifier::REVERSED));
}

#[test]
fn tab_counts_from_snapshot_count_live_agents_open_inbox_and_unfinished_runs() {
    let mut data = data_with_system();
    let snap = data.snap.as_mut().unwrap();
    snap.terminals = vec![
        terminal("agent", "worker"),
        TermView {
            app: "pwsh".into(),
            ..empty_terminal("shell", "shell")
        },
    ];
    snap.workflows = [
        "working",
        "queued",
        "paused",
        "needs_attention",
        "ready",
        "cancelled",
    ]
    .into_iter()
    .map(|state| WorkflowView {
        task_id: state.into(),
        tier: "1".into(),
        attempt: 1,
        state: state.into(),
        terminal: "-".into(),
        age_s: 0,
        last_error: None,
    })
    .collect();
    snap.inbox = vec![
        InboxRow {
            source: "message".into(),
            kind: Some("REPORT".into()),
            ..InboxRow::default()
        },
        InboxRow {
            source: "message".into(),
            kind: Some("QUESTION".into()),
            resolved_ms: Some(NOW),
            ..InboxRow::default()
        },
    ];
    let counts = TabCounts {
        terminals: 1,
        inbox: 1,
        inbox_urgent: false,
        // paused and needs_attention runs are unfinished and need the user most.
        workflows: 4,
    };
    assert_eq!(TabCounts::from_snapshot(Some(snap)), counts);
    for (source, kind) in [
        ("message", "HỎI"),
        ("message", "blocked"),
        ("blocked", "permission"),
    ] {
        snap.inbox.push(InboxRow {
            source: source.into(),
            kind: Some(kind.into()),
            ..InboxRow::default()
        });
        assert_eq!(
            TabCounts::from_snapshot(Some(snap)),
            TabCounts {
                inbox: 2,
                inbox_urgent: true,
                ..counts
            }
        );
        snap.inbox.pop();
    }
    assert_eq!(TabCounts::from_snapshot(None), TabCounts::default());

    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let top = row_text(&render((200, 30), &state, &data, false), 0);
    for badge in ["▣ Terminals 1", "✉ Inbox 1", "⇄ Workflows 4"] {
        assert!(top.contains(badge), "{top}");
    }
}

#[test]
fn top_bar_at_110_shows_compact_labels_and_badge() {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((110, 30), &state, &data_with_system(), false);
    let top = row_text(&buf, 0);
    // Tabs sit next to each other (2 blank cells between labels), which leaves room for cpu/ram.
    assert!(top.starts_with(" ⌂ Over  ◔ Quota  ∑ Usage"), "{top}");
    assert!(top.ends_with("● BUSY  cpu 23%  ram 61% "), "{top}");
    let palette = theme(state.theme);
    for x in 0..8 {
        let cell = &buf[(x, 0)];
        assert!(cell.modifier.contains(Modifier::BOLD | Modifier::REVERSED));
        assert_eq!(cell.fg, palette.accent);
    }
    assert_eq!(buf[(12, 0)].fg, palette.muted);
    assert_eq!(buf[(85, 0)].fg, palette.warn);
    assert!(buf[(85, 0)].modifier.contains(Modifier::BOLD));
    assert_eq!(buf[(0, 1)].symbol(), "╭");
}

#[test]
fn top_bar_at_80_keeps_icons_and_the_active_label() {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((80, 24), &state, &data_with_system(), false);
    let top = row_text(&buf, 0);
    assert!(top.starts_with(" ⌂ Over  ◔  ∑  ▣  $  ✉  ⚙  ⇄  ≡ "), "{top}");
    assert!(top.ends_with("● BUSY "), "{top}");
}

#[test]
fn top_bar_ascii_has_no_hints_or_icons() {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let buf = render((200, 30), &state, &data_with_system(), true);
    let top = row_text(&buf, 0);
    assert!(top.starts_with(" Overview  Quota  Usage"), "{top}");
    assert!(top.contains("[BUSY]"), "{top}");
    assert!(top.is_ascii(), "{top}");
    assert!(
        !text(&buf)
            .chars()
            .any(|c| ('\u{2500}'..='\u{257f}').contains(&c))
    );
}

#[test]
fn no_top_bar_below_twelve_rows() {
    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let d = data(&Section::DEFAULT);
    let short = render((140, 11), &state, &d, false);
    assert!(row_text(&short, 0).contains('╭'));
    assert!(!row_text(&short, 0).contains("Overview"));
    let tall = render((140, 12), &state, &d, false);
    assert!(row_text(&tall, 0).contains("Overview"));
}

#[test]
fn tab_slots_and_sys_are_hit_targets() {
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    let d = data_with_system();
    render((110, 30), &state, &d, false);
    let map = state.hit_map();
    for ((start, end), tab) in [
        (0, 7),
        (8, 16),
        (17, 25),
        (26, 34),
        (35, 42),
        (43, 51),
        (52, 58),
        (59, 67),
        (68, 75),
    ]
    .into_iter()
    .zip(ViewTab::ALL)
    {
        for x in [start, end] {
            assert_eq!(hit(&map, x, 0), Some(Hit::Panel(HitPanel::Tab(tab))));
        }
    }
    for x in [85, 108] {
        assert_eq!(hit(&map, x, 0), Some(Hit::Panel(HitPanel::SysSummary)));
    }
    // Tabs touch each other now; only the space between the last tab and the summary is empty.
    for x in [76, 84, 109] {
        assert_eq!(hit(&map, x, 0), None, "gap at {x} is not clickable");
    }

    let mut ev = MouseEvent {
        kind: MouseEventKind::Moved,
        column: 58,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    assert_eq!(state.on_mouse(ev, &d, NOW), (true, GEffect::None));
    assert_eq!(state.hover_tab, Some(ViewTab::Section(Section::System)));
    ev.column = 103;
    assert_eq!(state.on_mouse(ev, &d, NOW), (true, GEffect::None));
    assert_eq!(state.hover_tab, None);
    ev.kind = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(state.on_mouse(ev, &d, NOW), (true, GEffect::None));
    assert_eq!(state.tab, ViewTab::Section(Section::System));
}

#[test]
fn single_tab_fills_the_main_area() {
    let d = data(&Section::DEFAULT);
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.set_tab(ViewTab::Section(Section::Workflows), &d);
    let buf = render((110, 30), &state, &d, false);
    let map = state.hit_map();
    let sections: Vec<_> = map
        .panels
        .iter()
        .filter(|(_, panel)| matches!(panel, HitPanel::Section(_)))
        .copied()
        .collect();
    assert_eq!(
        sections,
        [(
            Rect::new(0, 1, 110, 27),
            HitPanel::Section(Section::Workflows)
        )]
    );
    assert!(map.borders.is_empty());
    assert!(row_text(&buf, 1).contains("Workflows"));
    assert!(!(1..28).any(|y| row_text(&buf, y).contains("Messages")));
}

#[test]
fn terminals_tab_shows_longer_dirs() {
    const CWD: &str = "D:/Project/agmag.wt/a-very-long-worktree-name";
    let mut d = data(&[Section::Terminals]);
    d.snap.as_mut().unwrap().terminals.push(TermView {
        cwd: CWD.into(),
        ..empty_terminal("t1", "worker-one")
    });
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.set_tab(ViewTab::Section(Section::Terminals), &d);
    let buf = render((110, 30), &state, &d, false);
    assert!(has(&buf, CWD), "{}", text(&buf));
    state.set_tab(ViewTab::Overview, &d);
    let overview = render((110, 30), &state, &d, false);
    let row = row_text(&overview, find(&overview, "worker-one").1);
    assert!(row.contains("…/") && !row.contains(CWD), "{row}");
}

#[test]
fn output_overlay_on_a_single_tab() {
    let mut d = data(&Section::DEFAULT);
    d.output = Some("single-tab output".into());
    let mut state = GlobalState::new(ThemeName::CatppuccinMocha);
    state.set_tab(ViewTab::Section(Section::Usage), &d);
    let buf = render((110, 30), &state, &d, false);
    let map = state.hit_map();
    assert_eq!(panel_rect(&buf, "Output"), (0, 15, 110, 13));
    assert!(row_text(&buf, 16).contains("single-tab output"));
    assert!(
        map.panels
            .contains(&(Rect::new(0, 1, 110, 14), HitPanel::Section(Section::Usage)))
    );
    assert_eq!(
        map.borders,
        [(Rect::new(0, 15, 110, 1), BorderId::OutputTop)]
    );
    assert_eq!(hit(&map, 5, 16), Some(Hit::Panel(HitPanel::Output)));
}

#[test]
fn global_board_distinguishes_win_and_wsl_terminals_and_quota_at_80_and_110() {
    let mut d = data(&[Section::Quota, Section::Terminals]);
    let snap = d.snap.as_mut().unwrap();
    snap.quota.push(quota("codex", 300, 78.0));
    snap.quota.push(quota("codex@wsl", 300, 64.0));
    snap.quota.push(quota("agy-gemini", 300, 90.0));
    snap.quota.push(quota("agy-gemini@wsl", 300, 55.0));
    snap.quota.push(quota("agy-3p@wsl", 10_080, 40.0));
    snap.terminals.push(TermView {
        app: "codex".into(),
        account: "win".into(),
        model: "gpt-6.1-sol".into(),
        effort: "high".into(),
        cwd: "D:/Project/agmag".into(),
        ..terminal("t1", "codex-a")
    });
    snap.terminals.push(TermView {
        app: "codex".into(),
        account: "wsl".into(),
        model: "gpt-6.1-sol".into(),
        effort: "high".into(),
        cwd: "D:/Project/agmag".into(),
        ..terminal("t2", "codex-b")
    });

    let state = GlobalState::new(ThemeName::CatppuccinMocha);
    let th = theme(state.theme);
    for size in [(80, 30), (110, 30)] {
        let buf = render(size, &state, &d, false);
        for provider in [
            "codex",
            "codex@wsl",
            "agy-gemini",
            "agy-gemini@wsl",
            "agy-3p@wsl",
        ] {
            assert!(
                has(&buf, provider),
                "{size:?}: missing quota provider {provider:?}:\n{}",
                text(&buf)
            );
        }
        // Window columns align across short (`codex`) and long (`agy-gemini@wsl`) providers.
        let codex_row = row_text(&buf, find(&buf, "codex ").1);
        let wsl_row = row_text(&buf, find(&buf, "agy-gemini@wsl").1);
        assert_eq!(
            codex_row
                .find(" 5h ")
                .map(|b| codex_row[..b].chars().count()),
            wsl_row.find(" 5h ").map(|b| wsl_row[..b].chars().count()),
            "{size:?}: quota columns misaligned:\n{codex_row}\n{wsl_row}"
        );
        let (at_x, at_y) = find(&buf, "@wsl");
        assert_eq!(buf[(at_x, at_y)].fg, th.accent);
        assert!(buf[(at_x, at_y)].modifier.contains(Modifier::BOLD));

        let headers = terminals_header_tokens(&buf);
        let order = ["name", "acct", "app", "model"];
        let pos: Vec<usize> = order
            .iter()
            .map(|h| {
                headers
                    .iter()
                    .position(|t| t == h)
                    .unwrap_or_else(|| panic!("{size:?}: missing {h:?} in {headers:?}"))
            })
            .collect();
        assert!(
            pos.windows(2).all(|w| w[0] < w[1]),
            "{size:?}: wrong header order: {headers:?}"
        );

        let (_, win_row_y) = find(&buf, "codex-a");
        let (_, wsl_row_y) = find(&buf, "codex-b");
        assert!(
            row_text(&buf, win_row_y).contains(" win "),
            "{size:?}: missing win account on codex-a:\n{}",
            text(&buf)
        );
        assert!(
            row_text(&buf, wsl_row_y).contains(" wsl "),
            "{size:?}: missing wsl account on codex-b:\n{}",
            text(&buf)
        );
        let (win_x, _) = find(&buf, " win ");
        assert_eq!(buf[(win_x + 1, win_row_y)].fg, th.muted);
        let (wsl_x, _) = find(&buf, " wsl ");
        assert_eq!(buf[(wsl_x + 1, wsl_row_y)].fg, th.accent);
        assert!(
            buf[(wsl_x + 1, wsl_row_y)]
                .modifier
                .contains(Modifier::BOLD)
        );
    }

    // ASCII mode keeps account labels intact without Unicode glyphs.
    let ascii_buf = render((80, 30), &state, &d, true);
    assert!(has(&ascii_buf, "agy-gemini@wsl"), "{}", text(&ascii_buf));
    assert!(has(&ascii_buf, " wsl "), "{}", text(&ascii_buf));
}
