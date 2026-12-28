//! Full-screen `agm tui`: hosts the global screen and the project board as two screens.
//!
//! The loop owns the terminal, loading and the refresh cadence; both screens are pure state plus
//! `on_key`, so what they do is testable without a console.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Position, Rect};

use super::appcmd::{AppCmd, MouseArg, parse_app_command};
use super::cmd::{Dispatched, NoteKind, Outcome};
use super::global::{
    CmdKey, Focus, GEffect, GlobalData, GlobalState, LAYOUT_SETTING_KEY, LayoutOverride, Popup,
};
use super::global_view;
use super::mouse::{self, Reassert};
use super::state::{Mode, Panel};
use super::topbar::ViewTab;
use super::{BoardKeyResult, BoardScreen, theme};
use crate::config::{Config, QuotaPolicyReloader, TuiCfg};
use crate::dashboard::{self, Section};
use crate::hc::Hc;
use crate::project::{self, ProjectKey, RootCache};
use crate::store::Store;

/// The screen the app currently shows.
enum Screen {
    Global,
    Board(Box<BoardScreen>),
}

impl Screen {
    fn kind(&self) -> ScreenKind {
        match self {
            Screen::Global => ScreenKind::Global,
            Screen::Board(_) => ScreenKind::Board,
        }
    }
}

/// The screen as a plain value, so the refresh decision stays testable without a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenKind {
    Global,
    Board,
}

/// Which data sources one tick of the loop refreshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RefreshTargets {
    pub global: bool,
    pub board: bool,
}

/// The board screen reloads only itself; the global data is loaded while the global screen is
/// shown (and therefore again on the first tick after the board returns to it), not every board
/// tick.
pub(crate) fn refresh_targets(screen: ScreenKind) -> RefreshTargets {
    match screen {
        ScreenKind::Global => RefreshTargets {
            global: true,
            board: false,
        },
        ScreenKind::Board => RefreshTargets {
            global: false,
            board: true,
        },
    }
}

/// What one key on the global screen asks the loop to do next.
enum AppAction {
    Stay,
    /// Refresh the global data (and with it the selections) before drawing again.
    Refresh,
    Mouse(MouseArg),
    OpenBoard(ProjectKey),
    Quit,
}

/// What the loop does after a key: redraw at once, refresh first, or switch screens / leave.
enum Next {
    Redraw,
    /// The event changed nothing visible: keep the current frame, no redraw.
    Skip,
    Restart,
    /// Back to the global screen, adopting the board's (possibly changed) theme.
    Global(theme::ThemeName),
    Board(ProjectKey),
    Quit,
}

/// The overview's `?` help, shown in the Output panel. The footer line stays as it is (it must
/// still fit 100 columns).
const OVERVIEW_HELP: &str = "overview help
click focus/select · wheel scroll · double-click open board / prefill reply
drag a border to resize · double-click a border resets it · `layout reset` clears all
Shift+drag selects text · AGM_MOUSE=0 disables mouse capture
mouse: `mouse` re-arms capture and shows its state · `mouse off` / `mouse on`
tabs: click a tab · [ ] previous/next · 1-9 on a panel · `tab <name>` · esc back to Overview
messages: a old msgs (Messages focused) · `msgs [all|recent]`
tab panels · ↑↓ select · ⏎ open · r reply · d done · s send · t theme · ? help · q quit";

enum CfgSource<'a> {
    Static(&'a Config),
    Reload(&'a mut QuotaPolicyReloader),
}

impl CfgSource<'_> {
    fn refresh(&mut self) {
        if let Self::Reload(reloader) = self {
            reloader.refresh();
        }
    }

    fn config(&self) -> &Config {
        match self {
            Self::Static(cfg) => cfg,
            Self::Reload(reloader) => reloader.config(),
        }
    }
}

/// Runs the app until the user quits. `dispatch` runs one command line (shared with `--plain`).
/// Caller must have passed the human-only check.
pub fn run_app(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    refresh_s: u64,
    scan: &mut dyn FnMut(&Store) -> Result<()>,
    initial_view: Vec<Section>,
    dispatch: &mut dyn FnMut(&str) -> Dispatched,
) -> Result<()> {
    run_app_inner(
        store,
        CfgSource::Static(cfg),
        hc,
        refresh_s,
        scan,
        initial_view,
        &mut |line, _| dispatch(line),
    )
}

/// Like [`run_app`], but hot-reloads `[policy].disabled_quota_providers` on every refresh tick
/// through the shared [`QuotaPolicyReloader`].
pub fn run_app_reloaded(
    store: &Store,
    reloader: &mut QuotaPolicyReloader,
    hc: &dyn Hc,
    refresh_s: u64,
    scan: &mut dyn FnMut(&Store) -> Result<()>,
    initial_view: Vec<Section>,
    dispatch: &mut dyn FnMut(&str, &Config) -> Dispatched,
) -> Result<()> {
    run_app_inner(
        store,
        CfgSource::Reload(reloader),
        hc,
        refresh_s,
        scan,
        initial_view,
        dispatch,
    )
}

fn run_app_inner(
    store: &Store,
    mut cfg_src: CfgSource<'_>,
    hc: &dyn Hc,
    refresh_s: u64,
    scan: &mut dyn FnMut(&Store) -> Result<()>,
    initial_view: Vec<Section>,
    dispatch: &mut dyn FnMut(&str, &Config) -> Dispatched,
) -> Result<()> {
    let theme_name = store
        .setting(theme::SETTING_KEY)?
        .and_then(|s| theme::ThemeName::parse(&s))
        .unwrap_or_default();
    let mut state = GlobalState::new(theme_name);
    state.home = dirs::home_dir().map(|p| p.to_string_lossy().into_owned());
    state.layout = saved_layout(store)?;
    let mut data = GlobalData {
        view: initial_view,
        ..GlobalData::default()
    };
    let mut global = GlobalSide::new();
    let mut screen = Screen::Global;
    let refresh = Duration::from_secs(refresh_s.max(1));

    super::with_console(|| -> Result<()> {
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        terminal.clear()?;
        let ascii = std::env::var("AGM_ASCII").as_deref() == Ok("1");
        let mut board_cmd_focus = false;

        loop {
            let _ = scan(store);
            cfg_src.refresh();
            let cfg = cfg_src.config();
            let targets = refresh_targets(screen.kind());
            if targets.global {
                global.refresh(store, cfg, &mut state, &mut data, super::clock_ms());
            }
            if targets.board
                && let Screen::Board(board) = &mut screen
            {
                board.refresh(store, cfg, super::clock_ms());
            }
            mouse::reassert(Reassert::Tick);
            draw(
                &mut terminal,
                &mut screen,
                &state,
                &data,
                board_cmd_focus,
                ascii,
            )?;

            let until = Instant::now() + refresh;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() || !event::poll(left)? {
                    break;
                }
                match event::read()? {
                    Event::Key(key) => {
                        // `ctrl+c` quits the whole app from either screen.
                        if is_ctrl_c(&key) {
                            return Ok(());
                        }
                        let next = if let Screen::Board(board) = &mut screen {
                            let cfg = cfg_src.config();
                            let mut scoped_dispatch = |line: &str| dispatch(line, cfg);
                            handle_board_key(
                                key,
                                board,
                                store,
                                hc,
                                &mut state,
                                &mut data,
                                &mut board_cmd_focus,
                                &mut scoped_dispatch,
                                super::clock_ms(),
                            )
                        } else {
                            let action = {
                                let cfg = cfg_src.config();
                                let mut scoped_dispatch = |line: &str| dispatch(line, cfg);
                                handle_global_key(
                                    key,
                                    store,
                                    &mut state,
                                    &mut data,
                                    &mut scoped_dispatch,
                                )
                            };
                            match action {
                                AppAction::Stay => Next::Redraw,
                                AppAction::Mouse(arg) => {
                                    state.note = Some(run_mouse_command(arg));
                                    Next::Redraw
                                }
                                AppAction::Refresh => {
                                    // Commands change what the snapshot holds (done, kill, reply):
                                    // reload before the next key can act on a stale row, keeping
                                    // the note / output / popup the command just produced.
                                    cfg_src.refresh();
                                    global.refresh(
                                        store,
                                        cfg_src.config(),
                                        &mut state,
                                        &mut data,
                                        super::clock_ms(),
                                    );
                                    mouse::reassert(Reassert::Command);
                                    Next::Redraw
                                }
                                AppAction::Quit => Next::Quit,
                                AppAction::OpenBoard(key) => Next::Board(key),
                            }
                        };
                        match next {
                            Next::Skip => {}
                            Next::Quit => return Ok(()),
                            Next::Redraw => {
                                draw(
                                    &mut terminal,
                                    &mut screen,
                                    &state,
                                    &data,
                                    board_cmd_focus,
                                    ascii,
                                )?;
                            }
                            Next::Restart => {
                                mouse::reassert(Reassert::Command);
                                break;
                            }
                            Next::Global(board_theme) => {
                                // `q` / `esc` in the board returns to the global screen, never out
                                // of the app (builder-check answer 5). `t` in the board applies to
                                // the whole app, so the global screen adopts its theme.
                                screen = Screen::Global;
                                state.theme = board_theme;
                                board_cmd_focus = false;
                                data.output = None;
                                state.output_scroll = 0;
                                mouse::reassert(Reassert::ScreenSwitch);
                                break;
                            }
                            Next::Board(key) => {
                                data.output = None;
                                state.output_scroll = 0;
                                board_cmd_focus = false;
                                screen = Screen::Board(Box::new(BoardScreen::new(
                                    Some(key),
                                    state.theme,
                                )));
                                mouse::reassert(Reassert::ScreenSwitch);
                                break;
                            }
                        }
                    }
                    Event::Mouse(mouse) => {
                        let next = handle_mouse(
                            mouse,
                            &mut screen,
                            store,
                            hc,
                            &mut state,
                            &data,
                            &mut board_cmd_focus,
                            super::clock_ms(),
                        );
                        match next {
                            Next::Skip => {}
                            Next::Quit => return Ok(()),
                            Next::Redraw => {
                                draw(
                                    &mut terminal,
                                    &mut screen,
                                    &state,
                                    &data,
                                    board_cmd_focus,
                                    ascii,
                                )?;
                            }
                            Next::Restart => {
                                mouse::reassert(Reassert::Command);
                                break;
                            }
                            Next::Global(board_theme) => {
                                screen = Screen::Global;
                                state.theme = board_theme;
                                state.focus = Focus::CmdLine;
                                board_cmd_focus = false;
                                data.output = None;
                                state.output_scroll = 0;
                                mouse::reassert(Reassert::ScreenSwitch);
                                break;
                            }
                            Next::Board(key) => {
                                data.output = None;
                                state.output_scroll = 0;
                                board_cmd_focus = false;
                                screen = Screen::Board(Box::new(BoardScreen::new(
                                    Some(key),
                                    state.theme,
                                )));
                                mouse::reassert(Reassert::ScreenSwitch);
                                break;
                            }
                        }
                    }
                    Event::Resize(_, _) => {
                        mouse::reassert(Reassert::Resize);
                        draw(
                            &mut terminal,
                            &mut screen,
                            &state,
                            &data,
                            board_cmd_focus,
                            ascii,
                        )?;
                    }
                    _ => {}
                }
            }
        }
    })
}

/// The global screen's loop-side state: resolved-root cache, CPU baseline, last refresh error.
struct GlobalSide {
    cache: RootCache,
    /// RAM/CPU/disk for the SYSTEM section and the header; kept across frames because CPU % is a
    /// difference between two samples (the same sampler `--plain` keeps).
    sampler: Option<crate::sysmon::SysSampler>,
    /// Text of the error note the last failed refresh left (cleared by the next good refresh).
    refresh_note: Option<String>,
}

impl GlobalSide {
    fn new() -> Self {
        Self {
            cache: RootCache::new(),
            sampler: crate::sysmon::SysSampler::new(),
            refresh_note: None,
        }
    }

    /// Loads one frame; a failure keeps the last good data and shows the error in the footer,
    /// exactly like the board's refresh.
    fn refresh(
        &mut self,
        store: &Store,
        cfg: &Config,
        state: &mut GlobalState,
        data: &mut GlobalData,
        now_ms: i64,
    ) {
        match load_global(store, cfg, &mut self.cache, self.sampler.as_mut(), now_ms) {
            Ok((snap, project_of)) => {
                data.snap = Some(snap);
                data.project_of = project_of;
                data.now_ms = now_ms;
                if state.note.as_ref().map(|(_, text)| text.as_str())
                    == self.refresh_note.as_deref()
                {
                    state.note = None;
                }
                self.refresh_note = None;
            }
            Err(e) => {
                let text = format!("error: {e:#}");
                state.note = Some((NoteKind::Err, text.clone()));
                self.refresh_note = Some(text);
            }
        }
        state.sync(data);
    }
}

/// Everything the global screen shows: the dashboard snapshot and terminal address → project.
fn load_global(
    store: &Store,
    cfg: &Config,
    cache: &mut RootCache,
    sampler: Option<&mut crate::sysmon::SysSampler>,
    now_ms: i64,
) -> Result<(dashboard::Snapshot, HashMap<String, ProjectKey>)> {
    let mut snap = dashboard::snapshot(store, cfg, now_ms)?;
    // The database has no RAM/CPU/disk readings; `agm tui --plain` fills them in, so does the app.
    snap.system = sampler.map(|m| m.sample());
    let terms = store.terminals(false)?;
    let inbox = store.inbox(true)?;
    let roots = project::compute_roots(&terms, &snap, cache, &project::git_common_root);
    let (projects, _) = project::list_projects(&terms, &inbox, &roots);
    let by_root: HashMap<&str, &ProjectKey> = projects
        .iter()
        .map(|p| (p.key.root.as_str(), &p.key))
        .collect();
    let project_of = roots
        .iter()
        .filter_map(|(address, root)| {
            by_root
                .get(root.as_str())
                .map(|key| (address.clone(), (*key).clone()))
        })
        .collect();
    Ok((snap, project_of))
}

/// Persists one layout text (empty = reset) and reports the result as a footer note. The `layout
/// reset` command and both `SaveLayout` effects share it, so their wording can never drift.
fn save_layout(store: &Store, state: &mut GlobalState, text: &str) {
    state.note = Some(match store.set_setting(LAYOUT_SETTING_KEY, text) {
        Ok(()) => (
            NoteKind::Ok,
            if text.is_empty() {
                "layout reset".into()
            } else {
                "layout saved".into()
            },
        ),
        Err(e) => (NoteKind::Err, format!("error: {e:#}")),
    });
}

fn run_mouse_command(arg: MouseArg) -> (NoteKind, String) {
    let result = match arg {
        MouseArg::Rearm => mouse::rearm(),
        MouseArg::On => mouse::set_mouse(true),
        MouseArg::Off => mouse::set_mouse(false),
    };
    match result {
        Ok(()) => (NoteKind::Ok, mouse::status().describe()),
        Err(err) => (NoteKind::Err, format!("mouse: {err}")),
    }
}

fn run_msgs_command(
    show_old: Option<bool>,
    state: &mut GlobalState,
    data: &mut GlobalData,
) -> (NoteKind, String) {
    let show_old = show_old.unwrap_or(!state.show_old_messages);
    state.set_show_old_messages(show_old);
    data.output = None;
    state.output_scroll = 0;

    let max_age_h = data.snap.as_ref().map_or_else(
        || TuiCfg::default().messages_max_age_h,
        |snap| snap.messages_window.max_age_h,
    );
    let note = if show_old || max_age_h == 0 {
        "messages: all".into()
    } else {
        format!("messages: last {max_age_h}h")
    };
    (NoteKind::Ok, note)
}

fn tab_list_note(tab: ViewTab) -> (NoteKind, String) {
    let names = ViewTab::ALL.map(ViewTab::name).join(" ");
    (NoteKind::Ok, format!("tabs: {names} (now: {})", tab.name()))
}

pub(crate) fn switches_to_overview(line: &str) -> bool {
    matches!(
        dashboard::parse_command(line),
        Ok(dashboard::TuiCmd::View(Some(_)))
    )
}

/// One key on the global screen: `GlobalState::on_key` plus what only the loop can do (dispatch,
/// persisting the theme, closing the Output panel, quitting).
fn handle_global_key(
    key: KeyEvent,
    store: &Store,
    state: &mut GlobalState,
    data: &mut GlobalData,
    dispatch: &mut dyn FnMut(&str) -> Dispatched,
) -> AppAction {
    // The Output panel closes on `esc` as well as on the next command (builder-check answer 1).
    // Windows emits a Release for every key; only Press/Repeat may act.
    if key.kind != KeyEventKind::Release && key.code == KeyCode::Esc && state.popup.is_none() {
        state.output_scroll = 0;
        if data.output.take().is_some() {
            return AppAction::Stay;
        }
        if state.cmd.text.is_empty() && state.tab != ViewTab::Overview {
            state.set_tab(ViewTab::Overview, data);
            return AppAction::Stay;
        }
    }
    match state.on_key(key, data) {
        GEffect::None => AppAction::Stay,
        GEffect::Run(line) => {
            match parse_app_command(&line) {
                Some(Ok(AppCmd::Mouse(arg))) => {
                    data.output = None;
                    state.output_scroll = 0;
                    state.note = None;
                    return AppAction::Mouse(arg);
                }
                Some(Ok(AppCmd::Tab(tab))) => {
                    data.output = None;
                    state.output_scroll = 0;
                    state.note = if let Some(tab) = tab {
                        state.set_tab(tab, data);
                        None
                    } else {
                        Some(tab_list_note(state.tab))
                    };
                    return AppAction::Stay;
                }
                Some(Ok(AppCmd::Msgs(show_old))) => {
                    state.note = Some(run_msgs_command(show_old, state, data));
                    return AppAction::Stay;
                }
                Some(Err(text)) => {
                    state.note = Some((NoteKind::Err, text));
                    return AppAction::Stay;
                }
                None => {}
            }
            // `layout reset` belongs to the overview itself (T3): it clears the drag overrides
            // and saves the empty layout, without reaching the shared command dispatcher.
            if line.split_whitespace().eq(["layout", "reset"]) {
                state.layout.clear();
                // Like every other command, reset closes the Output panel instead of leaving the
                // help/result text covering the screen.
                data.output = None;
                state.output_scroll = 0;
                save_layout(store, state, "");
                return AppAction::Stay;
            }
            let dispatched = dispatch(&line);
            let quit = dispatched.outcome == Outcome::Quit;
            let refresh = effect_requests_refresh(&dispatched.outcome);
            let board = apply_dispatched(state, data, dispatched);
            if switches_to_overview(&line) {
                state.set_tab(ViewTab::Overview, data);
            }
            if quit {
                AppAction::Quit
            } else if let Some(key) = board {
                AppAction::OpenBoard(key)
            } else if refresh {
                AppAction::Refresh
            } else {
                AppAction::Stay
            }
        }
        GEffect::OpenBoard(address) => {
            // The row's name makes the "has no project" note readable; the address when unnamed.
            let name = terminal_label(data, &address);
            match terminal_project(data, &address, &name) {
                Ok(key) => AppAction::OpenBoard(key),
                Err(text) => {
                    state.note = Some((NoteKind::Warn, text));
                    AppAction::Stay
                }
            }
        }
        GEffect::SaveTheme(name) => {
            state.note = Some(match store.set_setting(theme::SETTING_KEY, name.as_str()) {
                Ok(()) => (NoteKind::Ok, format!("theme: {}", name.as_str())),
                Err(e) => (NoteKind::Err, format!("error: {e:#}")),
            });
            AppAction::Stay
        }
        GEffect::SaveLayout(text) => {
            save_layout(store, state, &text);
            AppAction::Stay
        }
        GEffect::ShowHelp => {
            state.note = None;
            data.output = Some(OVERVIEW_HELP.into());
            state.output_scroll = 0;
            AppAction::Stay
        }
        GEffect::Quit => AppAction::Quit,
    }
}

/// Whether dispatching this outcome must refresh the global data before the next key.
///
/// Everything except leaving the screen (`Quit`) and switching to the board (`OpenBoard`) can
/// change the snapshot, so the loop reloads it immediately instead of waiting for the next tick.
pub(crate) fn effect_requests_refresh(outcome: &Outcome) -> bool {
    !matches!(outcome, Outcome::Quit | Outcome::OpenBoard(_))
}

/// Applies one dispatch result to the global screen; returns the project whose board to open.
pub(crate) fn apply_dispatched(
    state: &mut GlobalState,
    data: &mut GlobalData,
    dispatched: Dispatched,
) -> Option<ProjectKey> {
    // One command replaces the previous result, exactly as one line does in `--plain`.
    state.note = None;
    data.output = None;
    data.view = dispatched.view;
    match dispatched.outcome {
        Outcome::Note(kind, text) => state.note = Some((kind, text)),
        Outcome::Shown(text) => {
            data.output = Some(text);
            state.output_scroll = 0;
        }
        Outcome::NeedsConfirm(prompt) => {
            state.popup = Some(Popup::Confirm {
                prompt,
                input: String::new(),
            });
        }
        Outcome::OpenBoard(key) => return Some(key),
        Outcome::Quit | Outcome::None => {}
    }
    None
}

/// The overview layout saved under `LAYOUT_SETTING_KEY`; a corrupt value falls back to the
/// content-fitted defaults instead of breaking the screen.
fn saved_layout(store: &Store) -> Result<LayoutOverride> {
    Ok(store
        .setting(LAYOUT_SETTING_KEY)?
        .and_then(|text| LayoutOverride::parse(&text))
        .unwrap_or_default())
}

/// The project whose board a terminal row opens; `<name> has no project` when unknown.
pub(crate) fn terminal_project(
    data: &GlobalData,
    address: &str,
    name: &str,
) -> Result<ProjectKey, String> {
    match data.project_of.get(address) {
        Some(key) => Ok(key.clone()),
        None if name.is_empty() => Err(format!("{address} has no project")),
        None => Err(format!("{name} has no project")),
    }
}

/// The label of a terminal row (its name, else its address), for notes and messages.
fn terminal_label(data: &GlobalData, address: &str) -> String {
    data.snap
        .as_ref()
        .and_then(|snap| snap.terminals.iter().find(|t| t.address == address))
        .map(|t| {
            if t.name.is_empty() {
                t.address.clone()
            } else {
                t.name.clone()
            }
        })
        .unwrap_or_else(|| address.to_string())
}

/// The key that quits the app from either screen. Windows also emits Release for `ctrl+c`.
fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.kind != KeyEventKind::Release
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
}

fn draw(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    screen: &mut Screen,
    state: &GlobalState,
    data: &GlobalData,
    board_cmd_focus: bool,
    ascii: bool,
) -> Result<()> {
    terminal.draw(|frame| draw_frame(frame, screen, state, data, board_cmd_focus, ascii))?;
    Ok(())
}

fn draw_frame(
    frame: &mut ratatui::Frame,
    screen: &mut Screen,
    state: &GlobalState,
    data: &GlobalData,
    board_cmd_focus: bool,
    ascii: bool,
) {
    match screen {
        Screen::Global => {
            let palette = theme::theme(state.theme);
            global_view::draw_global(frame, state, data, &palette, ascii);
        }
        Screen::Board(board) => {
            let area = frame.area();
            if area.width == 0 || area.height == 0 {
                return;
            }
            let palette = theme::theme(board.theme());
            let footer_h = area.height.min(1);
            let cmd_h = area.height.saturating_sub(1).min(1);
            let main_h = area.height.saturating_sub(footer_h + cmd_h);
            let board_area = Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height.saturating_sub(1),
            };
            let main_area = Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: main_h,
            };
            let cmd_area = Rect {
                x: area.x,
                y: area.y + main_h,
                width: area.width,
                height: cmd_h,
            };
            let footer_area = Rect {
                x: area.x,
                y: area.y + main_h + cmd_h,
                width: area.width,
                height: footer_h,
            };
            board.hit_map = super::view::draw_in(
                frame,
                board_area,
                &board.state,
                &board.data,
                &palette,
                ascii,
            );
            if let Some(output) = &data.output {
                global_view::draw_output_overlay(
                    frame,
                    main_area,
                    output,
                    state.output_scroll,
                    &palette,
                    ascii,
                );
                // The Output panel covers the board: nothing under it may stay hit-testable.
                board.hit_map.begin_overlay(main_area);
            }
            let mut cursor = global_view::draw_cmdline_bar(
                frame,
                cmd_area,
                &state.cmd,
                state.popup.is_none() && board_cmd_focus,
                &palette,
            );
            let board_note = board.state.note.as_ref().map(|n| {
                (
                    if n.ok { NoteKind::Ok } else { NoteKind::Err },
                    n.text.clone(),
                )
            });
            let note = state.note.as_ref().or(board_note.as_ref());
            let help = if ascii {
                " up/down select  tab panel  enter open  r reply  d done  s send  / filter  : cmd  t theme  q back"
            } else {
                " ↑↓ select  tab panel  ⏎ open  r reply  d done  s send  / filter  : cmd  t theme  q back"
            };
            global_view::draw_footer_bar(frame, footer_area, note, help, &palette);
            if let Some(pos) = global_view::draw_confirm_popup(frame, area, state, &palette, ascii)
            {
                cursor = Some(pos);
            }
            if state.popup.is_some() {
                // A confirm popup is modal: nothing on the board stays hit-testable (the empty
                // overlay rect contains no point), matching how the board's own popups behave.
                board.hit_map.begin_overlay(Rect::default());
            }
            if let Some(pos) = cursor {
                let x = pos.x.min(area.right().saturating_sub(1));
                let y = pos.y.min(area.bottom().saturating_sub(1));
                frame.set_cursor_position(Position::new(x, y));
            }
        }
    }
}

fn run_board_dispatch(
    line: &str,
    board: &mut Box<BoardScreen>,
    state: &mut GlobalState,
    data: &mut GlobalData,
    board_cmd_focus: &mut bool,
    dispatch: &mut dyn FnMut(&str) -> Dispatched,
) -> Next {
    if let Some(command) = parse_app_command(line) {
        state.note = Some(match command {
            Ok(AppCmd::Mouse(arg)) => run_mouse_command(arg),
            Ok(AppCmd::Tab(Some(tab))) => {
                state.set_tab(tab, data);
                state.note = None;
                return Next::Global(board.theme());
            }
            Ok(AppCmd::Tab(None)) => tab_list_note(state.tab),
            Ok(AppCmd::Msgs(show_old)) => run_msgs_command(show_old, state, data),
            Err(text) => (NoteKind::Err, text),
        });
        return Next::Redraw;
    }
    let dispatched = dispatch(line);
    let quit = dispatched.outcome == Outcome::Quit;
    let refresh = effect_requests_refresh(&dispatched.outcome);
    let open_board = apply_dispatched(state, data, dispatched);
    if quit {
        Next::Quit
    } else if let Some(key) = open_board {
        **board = BoardScreen::new(Some(key), board.theme());
        *board_cmd_focus = false;
        data.output = None;
        state.output_scroll = 0;
        Next::Restart
    } else if refresh {
        Next::Restart
    } else {
        Next::Redraw
    }
}

/// Routes one mouse event: the board has its own handler, the overview acts on the hit map of the
/// last frame. Ignoring an event must not force a redraw.
#[allow(
    clippy::too_many_arguments,
    reason = "mouse routing needs both overview state and the board handler inputs"
)]
fn handle_mouse(
    mouse: event::MouseEvent,
    screen: &mut Screen,
    store: &Store,
    hc: &dyn Hc,
    state: &mut GlobalState,
    data: &GlobalData,
    board_cmd_focus: &mut bool,
    now_ms: i64,
) -> Next {
    match screen {
        Screen::Board(board) => handle_board_mouse(
            mouse,
            board,
            store,
            hc,
            state,
            data,
            board_cmd_focus,
            now_ms,
        ),
        Screen::Global => {
            let (changed, effect) = state.on_mouse(mouse, data, now_ms);
            match effect {
                GEffect::None => {
                    if changed {
                        Next::Redraw
                    } else {
                        Next::Skip
                    }
                }
                GEffect::OpenBoard(address) => {
                    // Same resolution as ⏎ on a terminal row.
                    let name = terminal_label(data, &address);
                    match terminal_project(data, &address, &name) {
                        Ok(key) => Next::Board(key),
                        Err(text) => {
                            state.note = Some((NoteKind::Warn, text));
                            Next::Redraw
                        }
                    }
                }
                GEffect::SaveLayout(text) => {
                    save_layout(store, state, &text);
                    Next::Redraw
                }
                // The overview's mouse never sends or quits (anti-goal): never dispatch it.
                GEffect::Run(_) | GEffect::SaveTheme(_) | GEffect::ShowHelp | GEffect::Quit => {
                    if changed {
                        Next::Redraw
                    } else {
                        Next::Skip
                    }
                }
            }
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "popup, command focus and output state gate calls to the board mouse handler"
)]
fn handle_board_mouse(
    mouse: event::MouseEvent,
    board: &mut Box<BoardScreen>,
    store: &Store,
    hc: &dyn Hc,
    state: &mut GlobalState,
    data: &GlobalData,
    board_cmd_focus: &mut bool,
    now_ms: i64,
) -> Next {
    // Popups, the board command bar and the Output panel all own the mouse while they are up.
    if state.popup.is_some() || *board_cmd_focus || data.output.is_some() {
        return Next::Skip;
    }
    let redraw = board.on_mouse(mouse, store, hc, now_ms);
    if board.needs_refresh() {
        Next::Restart
    } else if redraw {
        Next::Redraw
    } else {
        Next::Skip
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "keys can trigger board actions or dispatch commands from the bar or a popup"
)]
fn handle_board_key(
    key: KeyEvent,
    board: &mut Box<BoardScreen>,
    store: &Store,
    hc: &dyn Hc,
    state: &mut GlobalState,
    data: &mut GlobalData,
    board_cmd_focus: &mut bool,
    dispatch: &mut dyn FnMut(&str) -> Dispatched,
    now_ms: i64,
) -> Next {
    if key.kind == KeyEventKind::Release {
        return Next::Redraw;
    }
    if state.popup.is_some() {
        return match state.handle_popup_key(key) {
            GEffect::Run(line) => {
                run_board_dispatch(&line, board, state, data, board_cmd_focus, dispatch)
            }
            GEffect::Quit => Next::Quit,
            _ => Next::Redraw,
        };
    }
    if *board_cmd_focus {
        return match state.cmd.on_key(key) {
            CmdKey::Submit(line) => {
                run_board_dispatch(&line, board, state, data, board_cmd_focus, dispatch)
            }
            CmdKey::Esc => {
                *board_cmd_focus = false;
                data.output = None;
                state.output_scroll = 0;
                Next::Redraw
            }
            CmdKey::Edited | CmdKey::SubmitEmpty => Next::Redraw,
            CmdKey::Unhandled => match key.code {
                KeyCode::PageUp => {
                    if data.output.is_some() {
                        state.output_scroll = state.output_scroll.saturating_sub(5);
                    }
                    Next::Redraw
                }
                KeyCode::PageDown => {
                    if data.output.is_some() {
                        state.output_scroll = state.output_scroll.saturating_add(5);
                    }
                    Next::Redraw
                }
                KeyCode::Tab => {
                    *board_cmd_focus = false;
                    board.state.panel = Panel::Orchestration;
                    Next::Redraw
                }
                KeyCode::BackTab => {
                    *board_cmd_focus = false;
                    board.state.panel = Panel::Inbox;
                    Next::Redraw
                }
                _ => Next::Redraw,
            },
        };
    }
    if data.output.is_some() && key.code == KeyCode::Esc {
        data.output = None;
        state.output_scroll = 0;
        return Next::Redraw;
    }
    if board.state.mode == Mode::Normal {
        state.note = None;
        if key.code == KeyCode::Char(':')
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
        {
            *board_cmd_focus = true;
            return Next::Redraw;
        }
        if key.code == KeyCode::Tab && board.state.panel == Panel::Inbox {
            *board_cmd_focus = true;
            return Next::Redraw;
        }
        // Shift+Tab from the first board panel wraps to the command bar (mirror of Tab from Inbox).
        if key.code == KeyCode::BackTab && board.state.panel == Panel::Orchestration {
            *board_cmd_focus = true;
            return Next::Redraw;
        }
    }
    match board.on_key(key, store, hc, now_ms) {
        BoardKeyResult::Leave => {
            state.focus = Focus::CmdLine;
            Next::Global(board.theme())
        }
        BoardKeyResult::Stay if board.needs_refresh() => Next::Restart,
        BoardKeyResult::Stay => Next::Redraw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pk(name: &str) -> ProjectKey {
        ProjectKey {
            root: format!("/repo/{name}"),
            name: name.into(),
        }
    }

    fn dispatched(outcome: Outcome, view: Vec<Section>) -> Dispatched {
        Dispatched { outcome, view }
    }

    #[test]
    fn mouse_line_returns_a_mouse_action_and_never_dispatches() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.note = Some((NoteKind::Ok, "previous note".into()));
        state.output_scroll = 9;
        let mut data = GlobalData {
            output: Some("previous output".into()),
            ..GlobalData::default()
        };
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");

        for c in "mouse off".chars() {
            handle_global_key(
                key_ev(KeyCode::Char(c)),
                &store,
                &mut state,
                &mut data,
                &mut dispatch,
            );
        }
        let action = handle_global_key(
            key_ev(KeyCode::Enter),
            &store,
            &mut state,
            &mut data,
            &mut dispatch,
        );

        assert!(matches!(action, AppAction::Mouse(MouseArg::Off)));
        assert!(data.output.is_none());
        assert_eq!(state.output_scroll, 0);
        assert!(state.note.is_none());
    }

    #[test]
    fn mouse_usage_error_is_a_note() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");

        for c in "mouse x".chars() {
            handle_global_key(
                key_ev(KeyCode::Char(c)),
                &store,
                &mut state,
                &mut data,
                &mut dispatch,
            );
        }
        let action = handle_global_key(
            key_ev(KeyCode::Enter),
            &store,
            &mut state,
            &mut data,
            &mut dispatch,
        );

        assert!(matches!(action, AppAction::Stay));
        assert_eq!(
            state.note,
            Some((NoteKind::Err, "usage: mouse [on|off]".into()))
        );
    }

    #[test]
    fn board_bar_mouse_never_dispatches() {
        let theme = theme::ThemeName::CatppuccinMocha;
        let mut board = Box::new(BoardScreen::new(Some(pk("project")), theme));
        let mut state = GlobalState::new(theme);
        let mut data = GlobalData::default();
        let mut board_cmd_focus = true;
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");

        let next = run_board_dispatch(
            "mouse",
            &mut board,
            &mut state,
            &mut data,
            &mut board_cmd_focus,
            &mut dispatch,
        );

        assert!(matches!(next, Next::Redraw));
        assert!(state.note.is_some());
    }

    fn enter_global_command(
        line: &str,
        state: &mut GlobalState,
        data: &mut GlobalData,
        dispatch: &mut dyn FnMut(&str) -> Dispatched,
    ) -> AppAction {
        let store = Store::open_in_memory().unwrap();
        state.focus = Focus::CmdLine;
        for c in line.chars() {
            handle_global_key(key_ev(KeyCode::Char(c)), &store, state, data, dispatch);
        }
        handle_global_key(key_ev(KeyCode::Enter), &store, state, data, dispatch)
    }

    #[test]
    fn msgs_command_updates_window_without_dispatch() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData {
            output: Some("previous output".into()),
            ..GlobalData::default()
        };
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");
        assert!(OVERVIEW_HELP.contains("a old msgs"));
        for (line, show_all, note) in [
            ("msgs all", true, "messages: all"),
            ("msgs recent", false, "messages: last 72h"),
            ("msgs", true, "messages: all"),
        ] {
            let action = enter_global_command(line, &mut state, &mut data, &mut dispatch);
            assert!(matches!(action, AppAction::Stay));
            assert_eq!(state.show_old_messages, show_all);
            assert_eq!(state.note, Some((NoteKind::Ok, note.into())));
            assert!(data.output.is_none());
        }

        data = overview_data();
        data.snap.as_mut().unwrap().messages_window.max_age_h = 24;
        enter_global_command("msgs recent", &mut state, &mut data, &mut dispatch);
        assert_eq!(
            state.note,
            Some((NoteKind::Ok, "messages: last 24h".into()))
        );
    }

    #[test]
    fn tab_command_switches_without_dispatch() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.output_scroll = 9;
        let mut data = GlobalData {
            output: Some("previous output".into()),
            ..GlobalData::default()
        };

        let action = enter_global_command("tab inbox", &mut state, &mut data, &mut |line| {
            panic!("unexpected dispatch: {line}")
        });

        assert!(matches!(action, AppAction::Stay));
        assert_eq!(state.tab, ViewTab::Section(Section::Inbox));
        assert_eq!(state.focus, Focus::Panel(Section::Inbox));
        assert!(data.output.is_none());
        assert_eq!(state.output_scroll, 0);
    }

    #[test]
    fn bare_tab_lists_tabs() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();

        let action = enter_global_command("tab", &mut state, &mut data, &mut |line| {
            panic!("unexpected dispatch: {line}")
        });

        assert!(matches!(action, AppAction::Stay));
        let (kind, note) = state.note.expect("tab list");
        assert_eq!(kind, NoteKind::Ok);
        assert_eq!(
            note,
            "tabs: overview quota usage terminals budgets inbox system workflows messages (now: overview)"
        );
    }

    #[test]
    fn unknown_tab_is_an_error_note() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();

        let action = enter_global_command("tab nope", &mut state, &mut data, &mut |line| {
            panic!("unexpected dispatch: {line}")
        });

        assert!(matches!(action, AppAction::Stay));
        let (kind, note) = state.note.expect("unknown-tab error");
        assert_eq!(kind, NoteKind::Err);
        assert!(note.contains("unknown tab"), "{note}");
        assert_eq!(state.tab, ViewTab::Overview);
    }

    #[test]
    fn view_with_sections_returns_to_overview() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        state.set_tab(ViewTab::Section(Section::Usage), &data);
        let mut lines = Vec::new();

        enter_global_command("view terminals inbox", &mut state, &mut data, &mut |line| {
            lines.push(line.to_owned());
            dispatched(Outcome::None, vec![Section::Terminals, Section::Inbox])
        });

        assert_eq!(lines, ["view terminals inbox"]);
        assert_eq!(state.tab, ViewTab::Overview);
        assert_eq!(data.view, [Section::Terminals, Section::Inbox]);
    }

    #[test]
    fn view_alone_keeps_the_tab() {
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let tab = ViewTab::Section(Section::Usage);
        state.set_tab(tab, &data);

        for command in ["view", "view nope"] {
            let mut lines = Vec::new();
            enter_global_command(command, &mut state, &mut data, &mut |line| {
                lines.push(line.to_owned());
                dispatched(Outcome::None, vec![Section::Terminals])
            });

            assert_eq!(lines, [command]);
            assert_eq!(state.tab, tab);
        }
    }

    #[test]
    fn esc_returns_to_overview_only_when_idle() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let tab = ViewTab::Section(Section::Quota);
        state.set_tab(tab, &data);
        let mut lines = Vec::new();
        let mut esc = |state: &mut GlobalState, data: &mut GlobalData| {
            handle_global_key(key_ev(KeyCode::Esc), &store, state, data, &mut |line| {
                lines.push(line.to_owned());
                dispatched(Outcome::None, vec![])
            })
        };

        state.popup = Some(Popup::Confirm {
            prompt: "confirm?".into(),
            input: "y".into(),
        });
        esc(&mut state, &mut data);
        assert!(state.popup.is_none());
        assert_eq!(state.tab, tab);

        state.focus = Focus::CmdLine;
        state.cmd.text = "draft".into();
        state.cmd.cursor = 5;
        data.output = Some("previous output".into());
        state.output_scroll = 3;
        esc(&mut state, &mut data);
        assert!(data.output.is_none());
        assert_eq!(state.output_scroll, 0);
        assert_eq!(state.cmd.text, "draft");
        assert_eq!(state.tab, tab);

        esc(&mut state, &mut data);
        assert!(state.cmd.text.is_empty());
        assert_eq!(state.tab, tab);

        esc(&mut state, &mut data);
        assert_eq!(state.tab, ViewTab::Overview);
        assert_eq!(lines, [""]);
    }

    #[test]
    fn board_bar_tab_returns_to_global_on_that_tab() {
        let theme = theme::ThemeName::CatppuccinMocha;
        let mut board = Box::new(BoardScreen::new(Some(pk("project")), theme));
        let mut state = GlobalState::new(theme);
        let mut data = GlobalData::default();
        let mut board_cmd_focus = true;
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");

        let next = run_board_dispatch(
            "tab workflows",
            &mut board,
            &mut state,
            &mut data,
            &mut board_cmd_focus,
            &mut dispatch,
        );

        assert!(matches!(next, Next::Global(t) if t == theme));
        assert_eq!(state.tab, ViewTab::Section(Section::Workflows));
        assert_eq!(state.focus, Focus::Panel(Section::Workflows));
    }

    #[test]
    fn overview_help_lists_tabs() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.focus = Focus::Panel(Section::Terminals);
        let mut data = GlobalData::default();

        handle_global_key(
            key_ev(KeyCode::Char('?')),
            &store,
            &mut state,
            &mut data,
            &mut |line| panic!("unexpected dispatch: {line}"),
        );

        let help = data.output.as_deref().expect("overview help");
        for needle in [
            "[ ]",
            "1-9",
            "tab <name>",
            "esc",
            "click",
            "wheel",
            "double-click",
            "drag",
            "layout reset",
            "Shift+drag",
            "AGM_MOUSE=0",
        ] {
            assert!(help.contains(needle), "{needle:?} missing from:\n{help}");
        }
        assert!(help.lines().all(|line| line.chars().count() <= 100));
    }

    #[test]
    fn layout_reset_command_clears_and_persists() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.layout.set_top_pair_width(0.5);
        state.layout.set_height(2, 0.3);
        store
            .set_setting(LAYOUT_SETTING_KEY, &state.layout.to_string())
            .unwrap();
        let mut data = GlobalData::default();
        let mut recorded = Vec::new();
        let mut fake_dispatch = |line: &str| {
            recorded.push(line.to_string());
            dispatched(Outcome::None, vec![])
        };

        for c in "layout reset".chars() {
            handle_global_key(
                key_ev(KeyCode::Char(c)),
                &store,
                &mut state,
                &mut data,
                &mut fake_dispatch,
            );
        }
        let action = handle_global_key(
            key_ev(KeyCode::Enter),
            &store,
            &mut state,
            &mut data,
            &mut fake_dispatch,
        );

        assert!(matches!(action, AppAction::Stay));
        assert!(
            recorded.is_empty(),
            "`layout reset` is an app action, not a dispatch: {recorded:?}"
        );
        assert!(state.layout.is_empty());
        assert_eq!(
            store.setting(LAYOUT_SETTING_KEY).unwrap().as_deref(),
            Some(""),
            "the cleared layout must be persisted"
        );
        assert!(
            matches!(&state.note, Some((NoteKind::Ok, text)) if text.contains("layout reset")),
            "{:?}",
            state.note
        );
    }

    #[test]
    fn layout_reset_with_extra_spaces_closes_the_output_overlay() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.layout.set_top_pair_width(0.5);
        store
            .set_setting(LAYOUT_SETTING_KEY, &state.layout.to_string())
            .unwrap();
        let mut data = GlobalData {
            output: Some("overview help".into()),
            ..GlobalData::default()
        };
        state.output_scroll = 9;
        let mut recorded = Vec::new();
        let mut fake_dispatch = |line: &str| {
            recorded.push(line.to_string());
            dispatched(Outcome::None, vec![])
        };

        for c in "  layout   reset  ".chars() {
            handle_global_key(
                key_ev(KeyCode::Char(c)),
                &store,
                &mut state,
                &mut data,
                &mut fake_dispatch,
            );
        }
        let action = handle_global_key(
            key_ev(KeyCode::Enter),
            &store,
            &mut state,
            &mut data,
            &mut fake_dispatch,
        );

        assert!(matches!(action, AppAction::Stay));
        assert!(
            recorded.is_empty(),
            "spaced `layout reset` reached the dispatcher: {recorded:?}"
        );
        assert!(state.layout.is_empty());
        assert_eq!(
            store.setting(LAYOUT_SETTING_KEY).unwrap().as_deref(),
            Some(""),
            "the cleared layout must be persisted"
        );
        assert_eq!(
            data.output, None,
            "layout reset must close the Output panel"
        );
        assert_eq!(state.output_scroll, 0);
    }

    #[test]
    fn saved_layout_roundtrips_and_ignores_garbage() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(saved_layout(&store).unwrap(), LayoutOverride::default());

        store
            .set_setting(LAYOUT_SETTING_KEY, "w=0.5000;h2=0.2500")
            .unwrap();
        let loaded = saved_layout(&store).unwrap();
        assert_eq!(loaded.top_pair_width, Some(0.5));
        assert_eq!(loaded.height(2), Some(0.25));

        // A corrupt setting is ignored: the overview falls back to content fitting.
        store.set_setting(LAYOUT_SETTING_KEY, "garbage").unwrap();
        assert_eq!(saved_layout(&store).unwrap(), LayoutOverride::default());
    }

    #[test]
    fn save_layout_note_matches_the_stored_text() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);

        save_layout(&store, &mut state, "h2=0.5000");
        assert_eq!(
            store.setting(LAYOUT_SETTING_KEY).unwrap().as_deref(),
            Some("h2=0.5000")
        );
        assert_eq!(state.note, Some((NoteKind::Ok, "layout saved".into())));

        save_layout(&store, &mut state, "");
        assert_eq!(
            store.setting(LAYOUT_SETTING_KEY).unwrap().as_deref(),
            Some("")
        );
        assert_eq!(state.note, Some((NoteKind::Ok, "layout reset".into())));
    }

    #[test]
    fn apply_dispatched_maps_each_outcome() {
        let mut state = GlobalState::new(theme::ThemeName::default());
        let mut data = GlobalData::default();
        let view = vec![Section::Quota, Section::Inbox];

        // Note: a footer note, the Output panel closed, the current view kept.
        let opened = apply_dispatched(
            &mut state,
            &mut data,
            dispatched(
                Outcome::Note(NoteKind::Ok, "killed t1".into()),
                view.clone(),
            ),
        );
        assert_eq!(opened, None);
        assert_eq!(
            state.note,
            Some((NoteKind::Ok, "killed t1".to_string())),
            "a Note must become the footer note"
        );
        assert_eq!(data.output, None, "a Note must close the Output panel");
        assert_eq!(data.view, view, "every result carries the current view");

        // Shown: the text goes to the Output panel, the footer note is cleared (as in --plain).
        apply_dispatched(
            &mut state,
            &mut data,
            dispatched(Outcome::Shown("cleanup 1 t2".into()), view.clone()),
        );
        assert_eq!(data.output.as_deref(), Some("cleanup 1 t2"));
        assert_eq!(state.note, None);

        // NeedsConfirm: a popup with an empty input, no Output text.
        apply_dispatched(
            &mut state,
            &mut data,
            dispatched(
                Outcome::NeedsConfirm("kill t1? type y then enter".into()),
                view.clone(),
            ),
        );
        assert_eq!(
            state.popup,
            Some(Popup::Confirm {
                prompt: "kill t1? type y then enter".into(),
                input: String::new(),
            })
        );
        assert_eq!(data.output, None);

        // OpenBoard: returns the project to open and closes the Output panel.
        let opened = apply_dispatched(
            &mut state,
            &mut data,
            dispatched(Outcome::OpenBoard(pk("shop")), vec![Section::Usage]),
        );
        assert_eq!(opened, Some(pk("shop")));
        assert_eq!(data.output, None);
        assert_eq!(data.view, vec![Section::Usage], "view is replaced too");

        // Quit and None: nothing to open, no note invented.
        assert_eq!(
            apply_dispatched(
                &mut state,
                &mut data,
                dispatched(Outcome::Quit, view.clone())
            ),
            None
        );
        assert_eq!(state.note, None);
        assert_eq!(
            apply_dispatched(
                &mut state,
                &mut data,
                dispatched(Outcome::None, view.clone())
            ),
            None
        );
        assert_eq!(data.view, view);
    }

    #[test]
    fn run_effect_requests_refresh() {
        for outcome in [
            Outcome::Note(NoteKind::Ok, "killed t1".into()),
            Outcome::Shown("cleanup list".into()),
            Outcome::NeedsConfirm("kill t1?".into()),
            Outcome::None,
        ] {
            assert!(
                effect_requests_refresh(&outcome),
                "{outcome:?} should refresh right after dispatching"
            );
        }
        for outcome in [Outcome::Quit, Outcome::OpenBoard(pk("shop"))] {
            assert!(
                !effect_requests_refresh(&outcome),
                "{outcome:?} must not refresh the global data"
            );
        }
    }

    #[test]
    fn board_tick_skips_the_global_refresh() {
        assert_eq!(
            refresh_targets(ScreenKind::Global),
            RefreshTargets {
                global: true,
                board: false,
            }
        );
        // Leaving the board switches the screen back to Global, whose tick refreshes there.
        assert_eq!(
            refresh_targets(ScreenKind::Board),
            RefreshTargets {
                global: false,
                board: true,
            }
        );
    }

    #[test]
    fn terminal_without_project_is_warn() {
        let mut data = GlobalData::default();
        // The message names the terminal the user selected, not its address.
        assert_eq!(
            terminal_project(&data, "t9", "worker-b"),
            Err("worker-b has no project".to_string())
        );

        data.project_of.insert("t9".into(), pk("agmag"));
        assert_eq!(terminal_project(&data, "t9", "worker-b"), Ok(pk("agmag")));

        // An unnamed terminal falls back to its address in the message.
        assert_eq!(
            terminal_project(&data, "t7", ""),
            Err("t7 has no project".to_string())
        );
    }

    fn key_ev(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    struct FakeHc;

    impl Hc for FakeHc {
        fn ls(&self, _all: bool) -> Result<Vec<serde_json::Value>> {
            Ok(vec![])
        }
        fn get(&self, _terminal: &str) -> Result<serde_json::Value> {
            Ok(serde_json::Value::Null)
        }
        fn send(
            &self,
            _terminal: &str,
            _text: &str,
            _if_idle: bool,
            _force: bool,
        ) -> Result<serde_json::Value> {
            Ok(serde_json::Value::Null)
        }
        fn run(&self, _spec: &crate::hc::RunSpec) -> Result<serde_json::Value> {
            Ok(serde_json::Value::Null)
        }
        fn kill(&self, _terminal: &str) -> Result<()> {
            Ok(())
        }
        fn interrupt(&self, _terminal: &str) -> Result<()> {
            Ok(())
        }
    }

    fn fake_board_screen() -> Box<BoardScreen> {
        Box::new(BoardScreen::new(
            Some(pk("agmag")),
            theme::ThemeName::CatppuccinMocha,
        ))
    }

    #[test]
    fn board_in_app_shows_command_bar() {
        let mut screen = Screen::Board(fake_board_screen());
        let state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let data = GlobalData::default();
        let backend = ratatui::backend::TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| draw_frame(f, &mut screen, &state, &data, false, false))
            .unwrap();
        let buf = terminal.backend().buffer();
        let cmd_row: String = (0..buf.area.width).map(|x| buf[(x, 22)].symbol()).collect();
        assert!(
            cmd_row.contains("agm> "),
            "board screen in app missing command bar on row above footer: {cmd_row:?}"
        );
    }

    #[test]
    fn output_overlay_hides_the_board_from_mouse() {
        let mut screen = Screen::Board(fake_board_screen());
        let state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let data = GlobalData {
            output: Some("cleanup 1 t2".into()),
            ..GlobalData::default()
        };
        let backend = ratatui::backend::TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| draw_frame(f, &mut screen, &state, &data, false, false))
            .unwrap();
        let Screen::Board(board) = &screen else {
            panic!("screen changed")
        };
        // The Output panel covers the board area (command bar and footer stay visible).
        assert_eq!(board.hit_map.overlay, Some(Rect::new(0, 0, 100, 22)));
        assert!(
            board.hit_map.panels.is_empty() && board.hit_map.inbox_rows.is_empty(),
            "board targets stayed hit-testable under the Output panel"
        );
        assert!(
            crate::board::view::hit(&board.hit_map, 1, 1).is_none(),
            "a click under the Output panel still reached the board"
        );
    }

    fn mouse_ev(kind: event::MouseEventKind, column: u16, row: u16) -> event::MouseEvent {
        event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn global_mouse_motion_redraws_only_when_the_hovered_tab_changes() {
        use event::MouseEventKind::{Drag, Moved};

        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let data = GlobalData::default();
        let mut screen = Screen::Global;
        state.push_panel(Rect::new(2, 0, 8, 1), HitPanel::Tab(ViewTab::Overview));
        state.push_panel(
            Rect::new(12, 0, 8, 1),
            HitPanel::Tab(ViewTab::Section(Section::Inbox)),
        );

        for (kind, column, row, redraw) in [
            (Moved, 10, 0, false),
            (Moved, 12, 0, true),
            (Moved, 19, 0, false),
            (Moved, 10, 0, true),
            (Moved, 11, 0, false),
            (Drag(event::MouseButton::Left), 12, 0, true),
            (Moved, 2, 0, true),
            (Moved, 2, 1, true),
            (Moved, 3, 1, false),
        ] {
            let next = handle_mouse(
                mouse_ev(kind, column, row),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                0,
            );
            assert!(
                matches!((next, redraw), (Next::Redraw, true) | (Next::Skip, false)),
                "{kind:?} at ({column}, {row}), expected redraw: {redraw}"
            );
        }
        assert_eq!(state.tab, ViewTab::Overview);
    }

    #[test]
    fn mouse_events_that_change_nothing_skip_the_redraw() {
        use event::{MouseButton, MouseEventKind};

        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let data = GlobalData::default();
        let mut cmd_focus = false;

        // The overview's mouse belongs to T3: ignoring it must not repaint the frame.
        let mut screen = Screen::Global;
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::Moved, 1, 1),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                0
            ),
            Next::Skip
        ));

        // On the board, events the state ignores do not repaint either.
        let mut board = fake_board_screen();
        board.hit_map = crate::board::state::BoardHitMap {
            panels: vec![(Rect::new(0, 0, 20, 10), crate::board::state::Panel::Detail)],
            ..Default::default()
        };
        let mut screen = Screen::Board(board);
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Down(MouseButton::Right),
            MouseEventKind::Down(MouseButton::Middle),
        ] {
            assert!(
                matches!(
                    handle_mouse(
                        mouse_ev(kind, 1, 1),
                        &mut screen,
                        &store,
                        &FakeHc,
                        &mut state,
                        &data,
                        &mut cmd_focus,
                        0
                    ),
                    Next::Skip
                ),
                "{kind:?} forced a redraw"
            );
        }

        // A click that moves the focus does repaint.
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), 1, 1),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                10
            ),
            Next::Redraw
        ));
    }

    #[test]
    fn board_mouse_is_blocked_by_a_popup_or_the_command_bar() {
        use event::{MouseButton, MouseEventKind};

        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut board = fake_board_screen();
        board.hit_map = crate::board::state::BoardHitMap {
            panels: vec![
                (Rect::new(0, 0, 20, 10), crate::board::state::Panel::Detail),
                (Rect::new(20, 0, 20, 10), crate::board::state::Panel::Inbox),
            ],
            ..Default::default()
        };
        let mut cmd_focus = false;

        // Baseline: a click on another panel moves the focus and asks for a redraw.
        assert!(matches!(
            handle_board_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), 1, 1),
                &mut board,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                10
            ),
            Next::Redraw
        ));
        assert_eq!(board.state.panel, Panel::Detail);

        // While the board command bar has the focus the mouse does nothing and nothing redraws.
        board.state.panel = Panel::Orchestration;
        cmd_focus = true;
        assert!(matches!(
            handle_board_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), 1, 1),
                &mut board,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                20
            ),
            Next::Skip
        ));
        assert_eq!(board.state.panel, Panel::Orchestration);
        cmd_focus = false;

        // A global popup blocks the mouse the same way (it can only be answered by keys).
        let popup = Popup::Confirm {
            prompt: "kill t1?".into(),
            input: String::new(),
        };
        state.popup = Some(popup.clone());
        assert!(matches!(
            handle_board_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), 1, 1),
                &mut board,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                30
            ),
            Next::Skip
        ));
        assert_eq!(board.state.panel, Panel::Orchestration);
        assert_eq!(state.popup, Some(popup));

        // An open Output panel is modal too: `Tab` can leave the command bar while it stays open,
        // and then a click on the panel text must not reach the board under it.
        state.popup = None;
        data.output = Some("cleanup 1 t2".into());
        // A different target than every earlier click, so this is a plain (not double) click.
        assert!(matches!(
            handle_board_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), 21, 1),
                &mut board,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut cmd_focus,
                40
            ),
            Next::Skip
        ));
        assert_eq!(board.state.panel, Panel::Orchestration);
    }

    fn press(
        code: KeyCode,
        board: &mut Box<BoardScreen>,
        state: &mut GlobalState,
        data: &mut GlobalData,
        cmd_focus: &mut bool,
        dispatch: &mut dyn FnMut(&str) -> Dispatched,
    ) -> Next {
        let store = Store::open_in_memory().unwrap();
        handle_board_key(
            key_ev(code),
            board,
            &store,
            &FakeHc,
            state,
            data,
            cmd_focus,
            dispatch,
            0,
        )
    }

    #[test]
    fn tab_from_board_command_bar_goes_to_orchestration() {
        let mut board = fake_board_screen();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut cmd_focus = true;
        let mut noop = |_: &str| Dispatched {
            outcome: Outcome::None,
            view: vec![],
        };
        press(
            KeyCode::Tab,
            &mut board,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut noop,
        );
        assert!(!cmd_focus);
        assert_eq!(board.state.panel, Panel::Orchestration);
    }

    #[test]
    fn backtab_from_orchestration_focuses_board_command_bar() {
        let mut board = fake_board_screen();
        board.state.panel = Panel::Orchestration;
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut cmd_focus = false;
        let mut noop = |_: &str| Dispatched {
            outcome: Outcome::None,
            view: vec![],
        };
        press(
            KeyCode::BackTab,
            &mut board,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut noop,
        );
        assert!(
            cmd_focus,
            "shift+tab from the first panel must reach the command bar"
        );
    }

    #[test]
    fn open_board_from_board_bar_clears_output() {
        let mut board = fake_board_screen();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData {
            output: Some("old list".into()),
            ..GlobalData::default()
        };
        state.output_scroll = 3;
        let mut cmd_focus = true;
        let mut open = |_: &str| Dispatched {
            outcome: Outcome::OpenBoard(pk("other")),
            view: vec![],
        };
        for c in "cd other".chars() {
            press(
                KeyCode::Char(c),
                &mut board,
                &mut state,
                &mut data,
                &mut cmd_focus,
                &mut open,
            );
        }
        press(
            KeyCode::Enter,
            &mut board,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut open,
        );
        assert_eq!(
            data.output, None,
            "old Output overlay must not cover the new board"
        );
        assert_eq!(state.output_scroll, 0);
    }

    #[test]
    fn colon_focuses_board_command_bar() {
        let store = Store::open_in_memory().unwrap();
        let hc = FakeHc;
        let mut board = fake_board_screen();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut cmd_focus = false;
        let mut noop = |_: &str| Dispatched {
            outcome: Outcome::None,
            view: vec![],
        };
        let next = handle_board_key(
            key_ev(KeyCode::Char(':')),
            &mut board,
            &store,
            &hc,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut noop,
            0,
        );
        assert!(matches!(next, Next::Redraw));
        assert!(cmd_focus, "':' must focus the board command bar");
    }

    #[test]
    fn board_command_bar_enter_runs_dispatch() {
        let store = Store::open_in_memory().unwrap();
        let hc = FakeHc;
        let mut board = fake_board_screen();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut cmd_focus = true;
        let mut recorded = Vec::new();
        let mut fake_dispatch = |line: &str| {
            recorded.push(line.to_string());
            Dispatched {
                outcome: Outcome::Note(NoteKind::Ok, "ok-note".into()),
                view: vec![],
            }
        };
        for c in "ls".chars() {
            handle_board_key(
                key_ev(KeyCode::Char(c)),
                &mut board,
                &store,
                &hc,
                &mut state,
                &mut data,
                &mut cmd_focus,
                &mut fake_dispatch,
                0,
            );
        }
        let next = handle_board_key(
            key_ev(KeyCode::Enter),
            &mut board,
            &store,
            &hc,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut fake_dispatch,
            0,
        );
        assert_eq!(recorded, vec!["ls".to_string()]);
        assert_eq!(state.note, Some((NoteKind::Ok, "ok-note".into())));
        assert!(matches!(next, Next::Restart));
    }

    #[test]
    fn esc_returns_to_board_keys() {
        let store = Store::open_in_memory().unwrap();
        let hc = FakeHc;
        let mut board = fake_board_screen();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut data = GlobalData::default();
        let mut cmd_focus = true;
        let mut noop = |_: &str| Dispatched {
            outcome: Outcome::None,
            view: vec![],
        };
        let next = handle_board_key(
            key_ev(KeyCode::Esc),
            &mut board,
            &store,
            &hc,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut noop,
            0,
        );
        assert!(
            matches!(next, Next::Redraw),
            "esc in board command bar must stay on board, not leave"
        );
        assert!(!cmd_focus, "esc must return focus to board panels");
        // Pressing 'q' now that we're unfocused runs the board key (leaves board).
        let next = handle_board_key(
            key_ev(KeyCode::Char('q')),
            &mut board,
            &store,
            &hc,
            &mut state,
            &mut data,
            &mut cmd_focus,
            &mut noop,
            0,
        );
        assert!(matches!(next, Next::Global(_)));
    }

    use crate::board::global::{BorderId, HitPanel, RowTarget};
    use crate::dashboard::{Snapshot, TermView};
    use crate::report::{UsageBucket, UsageSummary};
    use crate::store::{InboxRow, MessageRow};
    use ratatui::crossterm::event::{MouseButton, MouseEventKind};

    fn ov_term(address: &str, name: &str) -> TermView {
        TermView {
            address: address.into(),
            name: name.into(),
            app: "claude".into(),
            account: crate::config::DEFAULT_ACCOUNT.into(),
            status: "working".into(),
            task: String::new(),
            model: String::new(),
            effort: String::new(),
            cwd: String::new(),
            place: String::new(),
            last_msg: None,
            tokens: None,
            context_pct: None,
            handoff_state: "active".into(),
        }
    }

    fn ov_inbox(id: i64) -> InboxRow {
        InboxRow {
            id,
            ts_ms: 0,
            terminal: Some("t1".into()),
            source: "source".into(),
            kind: Some("question".into()),
            text: format!("item {id}"),
            resolved_ms: None,
            reply: None,
        }
    }

    fn overview_data() -> GlobalData {
        let snap = Snapshot {
            now_s: 0,
            policy_on: true,
            quota: Vec::new(),
            quota_has_disabled: false,
            usage_summary: UsageSummary {
                now_ms: 0,
                offset_label: String::new(),
                four_months_start_ms: 0,
                four_months_start_day: String::new(),
                last_24h: UsageBucket::default(),
                today: UsageBucket::default(),
                this_month: UsageBucket::default(),
                recent_months: Vec::new(),
                covered_since_ms: None,
                incomplete_coverage: false,
            },
            terminals: vec![ov_term("t1", "worker-1"), ov_term("t2", "worker-2")],
            live_rotation_pairs: Vec::new(),
            budgets: Vec::new(),
            workflows: Vec::new(),
            runs: Vec::new(),
            inbox: vec![ov_inbox(7), ov_inbox(8)],
            messages: vec![MessageRow {
                id: 1,
                ts_ms: 0,
                from: "t1".into(),
                to: "t2".into(),
                kind: "REPORT".into(),
                text: "hello".into(),
                ..MessageRow::default()
            }],
            messages_window: Default::default(),
            system: None,
        };
        GlobalData {
            snap: Some(snap),
            view: vec![Section::Terminals, Section::Inbox],
            project_of: HashMap::new(),
            output: None,
            now_ms: 0,
        }
    }

    fn draw_overview(state: &GlobalState, data: &GlobalData) -> Screen {
        let mut screen = Screen::Global;
        let backend = ratatui::backend::TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| draw_frame(f, &mut screen, state, data, false, false))
            .unwrap();
        screen
    }

    /// The middle of every recorded target, plus the footer row.
    fn overview_targets(state: &GlobalState) -> Vec<(u16, u16)> {
        let map = state.hit_map();
        let mut coords = Vec::new();
        for (rect, _) in &map.panels {
            coords.push((rect.x + rect.width / 2, rect.y + rect.height / 2));
        }
        for (rect, _) in &map.rows {
            coords.push((rect.x + rect.width / 2, rect.y + rect.height / 2));
        }
        for (rect, _) in &map.borders {
            coords.push((rect.x + rect.width / 2, rect.y));
        }
        coords.push((0, 39));
        coords
    }

    #[test]
    fn overview_help_lists_mouse_layout_and_escape_hatches() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.focus = Focus::Panel(Section::Terminals);
        let mut data = GlobalData::default();
        let mut noop = |_: &str| dispatched(Outcome::None, vec![]);
        let action = handle_global_key(
            key_ev(KeyCode::Char('?')),
            &store,
            &mut state,
            &mut data,
            &mut noop,
        );
        assert!(matches!(action, AppAction::Stay));
        let help = data
            .output
            .as_deref()
            .expect("`?` must show the overview help in the Output panel");
        for needle in [
            "click",
            "wheel",
            "double-click",
            "drag",
            "layout reset",
            "Shift+drag",
            "AGM_MOUSE=0",
        ] {
            assert!(
                help.contains(needle),
                "{needle:?} missing from the overview help:\n{help}"
            );
        }
        assert!(
            help.lines().all(|line| line.chars().count() <= 100),
            "the help must stay readable (and the footer line is not touched):\n{help}"
        );
    }

    #[test]
    fn overview_help_mentions_the_mouse_command() {
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        state.focus = Focus::Panel(Section::Terminals);
        let mut data = GlobalData::default();
        let mut dispatch = |line: &str| panic!("unexpected dispatch: {line}");

        handle_global_key(
            key_ev(KeyCode::Char('?')),
            &store,
            &mut state,
            &mut data,
            &mut dispatch,
        );

        let help = data.output.as_deref().expect("overview help");
        assert!(help.contains("`mouse`"), "{help}");
        assert!(help.lines().all(|line| line.chars().count() <= 100));
    }

    #[test]
    fn overview_mouse_redraws_only_when_something_changed() {
        let store = Store::open_in_memory().unwrap();
        let data = overview_data();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut screen = draw_overview(&state, &data);
        let map = state.hit_map();
        let panel = map
            .panels
            .iter()
            .find(|(_, panel)| matches!(panel, HitPanel::Section(_)))
            .expect("a section panel")
            .0;
        let point = (panel.x + panel.width / 2, panel.y + panel.height / 2);

        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Down(MouseButton::Right),
        ] {
            let next = handle_mouse(
                mouse_ev(kind, point.0, point.1),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                1_000,
            );
            assert!(matches!(next, Next::Skip), "{kind:?} forced a redraw");
        }

        // A click on a panel moves the focus and repaints.
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), point.0, point.1),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                2_000,
            ),
            Next::Redraw
        ));
        assert!(matches!(state.focus, Focus::Panel(_)));

        // A wheel outside every panel (the footer) changes nothing.
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::ScrollDown, 139, 39),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                3_000,
            ),
            Next::Skip
        ));
    }

    #[test]
    fn overview_mouse_never_dispatches_or_confirms() {
        let store = Store::open_in_memory().unwrap();
        let data = overview_data();
        let probe = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        draw_overview(&probe, &data);
        let coords = overview_targets(&probe);
        let kinds = [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Down(MouseButton::Right),
            MouseEventKind::Down(MouseButton::Middle),
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Right),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Moved,
            MouseEventKind::ScrollUp,
            MouseEventKind::ScrollDown,
        ];

        for kind in kinds {
            for &(column, row) in &coords {
                let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
                let mut screen = draw_overview(&state, &data);
                let (_, effect) = state
                    .clone()
                    .on_mouse(mouse_ev(kind, column, row), &data, 1_000);
                assert!(
                    !matches!(
                        effect,
                        GEffect::Run(_) | GEffect::Quit | GEffect::SaveTheme(_)
                    ),
                    "{kind:?} at {column},{row} produced {effect:?}"
                );
                let next = handle_mouse(
                    mouse_ev(kind, column, row),
                    &mut screen,
                    &store,
                    &FakeHc,
                    &mut state,
                    &data,
                    &mut false,
                    1_000,
                );
                assert!(
                    !matches!(next, Next::Quit | Next::Restart),
                    "{kind:?} at {column},{row} quit or restarted the loop"
                );
                assert!(
                    state.popup.is_none(),
                    "{kind:?} at {column},{row} opened a confirmation popup"
                );
            }
        }

        // The same two downs within 400 ms on every target: still no dispatch.
        for &(column, row) in &coords {
            let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
            let mut screen = draw_overview(&state, &data);
            for now in [1_000, 1_200] {
                let (_, effect) = state.clone().on_mouse(
                    mouse_ev(MouseEventKind::Down(MouseButton::Left), column, row),
                    &data,
                    now,
                );
                assert!(
                    !matches!(
                        effect,
                        GEffect::Run(_) | GEffect::Quit | GEffect::SaveTheme(_)
                    ),
                    "a double-click at {column},{row} produced {effect:?}"
                );
                let next = handle_mouse(
                    mouse_ev(MouseEventKind::Down(MouseButton::Left), column, row),
                    &mut screen,
                    &store,
                    &FakeHc,
                    &mut state,
                    &data,
                    &mut false,
                    now,
                );
                assert!(
                    !matches!(next, Next::Quit | Next::Restart),
                    "a double-click at {column},{row} quit or restarted the loop"
                );
            }
            assert!(
                state.popup.is_none(),
                "a double-click at {column},{row} opened a confirmation popup"
            );
        }

        // Down → Drag → Up on every target: still no dispatch (a border may only save the layout).
        for &(column, row) in &coords {
            let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
            let mut screen = draw_overview(&state, &data);
            for (kind, now) in [
                (MouseEventKind::Down(MouseButton::Left), 3_000),
                (MouseEventKind::Drag(MouseButton::Left), 3_100),
                (MouseEventKind::Up(MouseButton::Left), 3_200),
            ] {
                let (_, effect) = state
                    .clone()
                    .on_mouse(mouse_ev(kind, column, row), &data, now);
                assert!(
                    !matches!(
                        effect,
                        GEffect::Run(_) | GEffect::Quit | GEffect::SaveTheme(_)
                    ),
                    "{kind:?} at {column},{row} produced {effect:?}"
                );
                let next = handle_mouse(
                    mouse_ev(kind, column, row),
                    &mut screen,
                    &store,
                    &FakeHc,
                    &mut state,
                    &data,
                    &mut false,
                    now,
                );
                assert!(
                    !matches!(next, Next::Quit | Next::Restart),
                    "{kind:?} at {column},{row} quit or restarted the loop"
                );
                assert!(
                    state.popup.is_none(),
                    "{kind:?} at {column},{row} opened a confirmation popup"
                );
            }
        }
    }

    #[test]
    fn overview_mouse_never_confirms_a_popup() {
        let store = Store::open_in_memory().unwrap();
        let data = overview_data();
        let probe = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        draw_overview(&probe, &data);
        let coords = overview_targets(&probe);
        let popup = Popup::Confirm {
            prompt: "kill t1?".into(),
            input: "y".into(),
        };

        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Moved,
            MouseEventKind::ScrollUp,
            MouseEventKind::ScrollDown,
        ] {
            for &(column, row) in &coords {
                let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
                state.popup = Some(popup.clone());
                let mut screen = draw_overview(&state, &data);
                let next = handle_mouse(
                    mouse_ev(kind, column, row),
                    &mut screen,
                    &store,
                    &FakeHc,
                    &mut state,
                    &data,
                    &mut false,
                    1_000,
                );
                assert!(
                    matches!(next, Next::Skip),
                    "{kind:?} at {column},{row} acted under a popup"
                );
                assert_eq!(state.popup, Some(popup.clone()));
                assert_eq!(state.cmd.text, "", "a mouse event typed into the popup");
            }
        }
    }

    #[test]
    fn overview_mouse_is_modal_under_the_output_overlay() {
        let store = Store::open_in_memory().unwrap();
        let mut data = overview_data();
        // Enough rows that some terminal row stays visible above the overlay.
        for i in 3..=9 {
            data.snap
                .as_mut()
                .unwrap()
                .terminals
                .push(ov_term(&format!("t{i}"), &format!("worker-{i}")));
        }
        data.output = Some("cleanup 1 t2".into());
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut screen = draw_overview(&state, &data);
        let map = state.hit_map();
        let output = map
            .panels
            .iter()
            .find(|(_, panel)| matches!(panel, HitPanel::Output))
            .expect("Output panel")
            .0;
        let output_point = (output.x + output.width / 2, output.y + output.height / 2);

        // The Output panel scrolls; that is the only reaction the overlay allows.
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::ScrollDown, output_point.0, output_point.1),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                1_000,
            ),
            Next::Redraw
        ));
        assert_eq!(state.output_scroll, 1);

        // A terminal row under the overlay stays unreachable, even for a double-click.
        let row = map
            .rows
            .iter()
            .find(|(_, target)| matches!(target, RowTarget::Terminal(_)))
            .expect("terminal row")
            .0;
        let point = (row.x + row.width / 2, row.y + row.height / 2);
        for now in [2_000, 2_100] {
            assert!(matches!(
                handle_mouse(
                    mouse_ev(MouseEventKind::Down(MouseButton::Left), point.0, point.1),
                    &mut screen,
                    &store,
                    &FakeHc,
                    &mut state,
                    &data,
                    &mut false,
                    now,
                ),
                Next::Skip
            ));
        }
    }

    #[test]
    fn overview_drag_persists_through_handle_mouse() {
        let mut data = overview_data();
        for i in 3..=9 {
            data.snap
                .as_mut()
                .unwrap()
                .terminals
                .push(ov_term(&format!("t{i}"), &format!("worker-{i}")));
        }
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut screen = draw_overview(&state, &data);
        let (column, boundary) = state
            .hit_map()
            .borders
            .iter()
            .find_map(|(rect, id)| (*id == BorderId::Horizontal(2)).then_some((rect.x + 5, rect.y)))
            .expect("pair boundary");

        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::Down(MouseButton::Left), column, boundary),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                1_000,
            ),
            Next::Skip
        ));
        assert!(matches!(
            handle_mouse(
                mouse_ev(
                    MouseEventKind::Drag(MouseButton::Left),
                    column,
                    boundary - 3
                ),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                1_100,
            ),
            Next::Redraw
        ));
        assert!(matches!(
            handle_mouse(
                mouse_ev(MouseEventKind::Up(MouseButton::Left), column, boundary - 3),
                &mut screen,
                &store,
                &FakeHc,
                &mut state,
                &data,
                &mut false,
                1_200,
            ),
            Next::Redraw
        ));
        let saved = store.setting(LAYOUT_SETTING_KEY).unwrap();
        assert!(
            saved.as_deref().is_some_and(|text| text.contains("h2=")),
            "the drag was not persisted: {saved:?}"
        );
        assert!(
            matches!(&state.note, Some((NoteKind::Ok, text)) if text.contains("layout saved")),
            "{:?}",
            state.note
        );
    }

    #[test]
    fn overview_mouse_double_click_opens_the_board() {
        let mut data = overview_data();
        data.project_of.insert("t1".into(), pk("agmag"));
        let store = Store::open_in_memory().unwrap();
        let mut state = GlobalState::new(theme::ThemeName::CatppuccinMocha);
        let mut screen = draw_overview(&state, &data);
        let row = state
            .hit_map()
            .rows
            .iter()
            .find(|(_, target)| matches!(target, RowTarget::Terminal(address) if address == "t1"))
            .expect("t1 row")
            .0;
        let point = (row.x + row.width / 2, row.y + row.height / 2);

        handle_mouse(
            mouse_ev(MouseEventKind::Down(MouseButton::Left), point.0, point.1),
            &mut screen,
            &store,
            &FakeHc,
            &mut state,
            &data,
            &mut false,
            1_000,
        );
        let next = handle_mouse(
            mouse_ev(MouseEventKind::Down(MouseButton::Left), point.0, point.1),
            &mut screen,
            &store,
            &FakeHc,
            &mut state,
            &data,
            &mut false,
            1_200,
        );
        assert!(matches!(next, Next::Board(key) if key == pk("agmag")));
    }
}
