//! Console mouse capture: drift detection, re-arming and the `mouse` command's state.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::terminal::enable_raw_mode;
use ratatui::crossterm::{QueueableCommand, execute};

pub(crate) const CONSOLE_PROCESSED_INPUT: u32 = 0x0001;
pub(crate) const CONSOLE_LINE_INPUT: u32 = 0x0002;
pub(crate) const CONSOLE_ECHO_INPUT: u32 = 0x0004;
pub(crate) const CONSOLE_MOUSE_INPUT: u32 = 0x0010;
pub(crate) const CONSOLE_QUICK_EDIT: u32 = 0x0040;
pub(crate) const CONSOLE_VT_INPUT: u32 = 0x0200;
const COOKED_INPUT: u32 = CONSOLE_PROCESSED_INPUT | CONSOLE_LINE_INPUT | CONSOLE_ECHO_INPUT;

static WANTED: AtomicBool = AtomicBool::new(false);
static EVER_ENABLED: AtomicBool = AtomicBool::new(false);
static FIXES: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reassert {
    Tick,
    Command,
    Resize,
    ScreenSwitch,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseAction {
    Nothing,
    Reapply,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseStatus {
    pub wanted: bool,
    pub console_mode: Option<u32>,
    pub fixes: u32,
}

impl MouseStatus {
    #[allow(dead_code, reason = "used by the planned mouse command")]
    pub fn describe(&self) -> String {
        if !self.wanted {
            return "mouse off · type `mouse on` to re-enable".into();
        }

        let mut text = String::from("mouse on");
        if let Some(mode) = self.console_mode {
            let _ = write!(text, " · console input {mode:#06x}");
        }
        if self.fixes > 0 {
            let times = if self.fixes == 1 { "time" } else { "times" };
            let _ = write!(text, " · re-armed {} {times} this session", self.fixes);
        }
        text
    }
}

pub(crate) fn console_mode_drifted(mode: u32, mouse_wanted: bool) -> bool {
    mode & COOKED_INPUT != 0
        || (mouse_wanted
            && (mode & CONSOLE_MOUSE_INPUT == 0
                || mode & (CONSOLE_QUICK_EDIT | CONSOLE_VT_INPUT) != 0))
}

pub(crate) fn reassert_action(
    reason: Reassert,
    windows: bool,
    drifted: Option<bool>,
    wanted: bool,
) -> MouseAction {
    match reason {
        Reassert::Manual if wanted => MouseAction::Toggle,
        Reassert::Manual if windows => MouseAction::Reapply,
        _ if windows && drifted.unwrap_or(reason != Reassert::Tick) => MouseAction::Reapply,
        Reassert::Command | Reassert::Resize | Reassert::ScreenSwitch if !windows && wanted => {
            MouseAction::Reapply
        }
        _ => MouseAction::Nothing,
    }
}

pub(crate) fn init_from_env(env_value: Option<&str>) {
    WANTED.store(super::mouse_enabled(env_value), Relaxed);
    EVER_ENABLED.store(false, Relaxed);
    FIXES.store(0, Relaxed);
}

pub(crate) fn wanted() -> bool {
    WANTED.load(Relaxed)
}

pub(crate) fn enable_on_enter() -> io::Result<()> {
    if wanted() {
        enable_capture()?;
    }
    Ok(())
}

fn enable_capture() -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.queue(EnableMouseCapture)?;
    // Keep cleanup armed even if flushing the capture command fails.
    EVER_ENABLED.store(true, Relaxed);
    stdout.flush()
}

pub(crate) fn disable_on_leave() -> io::Result<()> {
    if EVER_ENABLED.load(Relaxed) {
        execute!(io::stdout(), DisableMouseCapture)?;
    }
    Ok(())
}

fn apply(action: MouseAction, wanted: bool) -> io::Result<()> {
    match action {
        MouseAction::Nothing => return Ok(()),
        MouseAction::Toggle => disable_on_leave()?,
        MouseAction::Reapply => {}
    }
    enable_raw_mode()?;
    if wanted {
        enable_capture()?;
    }
    Ok(())
}

pub(crate) fn reassert(reason: Reassert) {
    let wanted = wanted();
    #[cfg(windows)]
    if reason == Reassert::Tick {
        let _ = console_input_mode(Some(wanted));
        return;
    }

    let drifted = console_input_mode(None).map(|mode| console_mode_drifted(mode, wanted));
    let action = reassert_action(reason, cfg!(windows), drifted, wanted);
    if apply(action, wanted).is_ok() && action == MouseAction::Reapply && drifted == Some(true) {
        FIXES.fetch_add(1, Relaxed);
    }
}

#[allow(dead_code, reason = "used by the planned mouse command")]
pub(crate) fn rearm() -> io::Result<()> {
    let wanted = wanted();
    apply(
        reassert_action(Reassert::Manual, cfg!(windows), None, wanted),
        wanted,
    )
}

#[allow(dead_code, reason = "used by the planned mouse command")]
pub(crate) fn set_mouse(on: bool) -> io::Result<()> {
    if on {
        apply(MouseAction::Reapply, true)?;
        WANTED.store(true, Relaxed);
        Ok(())
    } else {
        WANTED.store(false, Relaxed);
        disable_on_leave()
    }
}

#[allow(dead_code, reason = "used by the planned mouse command")]
pub(crate) fn status() -> MouseStatus {
    MouseStatus {
        wanted: wanted(),
        console_mode: console_input_mode(None),
        fixes: FIXES.load(Relaxed),
    }
}

#[cfg(any(windows, test))]
fn restored_console_mode(mode: u32, wanted: bool) -> u32 {
    if wanted {
        // Match crossterm's mouse mode: mouse, window events and extended flags.
        CONSOLE_MOUSE_INPUT | 0x0008 | 0x0080
    } else {
        mode & !COOKED_INPUT
    }
}

#[cfg(windows)]
fn console_input_mode(repair_for: Option<bool>) -> Option<u32> {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
    };

    // SAFETY: Win32 reads/writes the process's stdin mode. `mode` is a valid out-parameter.
    unsafe {
        let handle = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(handle, &mut mode) == 0 {
            return None;
        }
        // The refresh tick already has the mode, so avoid crossterm re-reading it to repair it.
        if let Some(wanted) = repair_for
            && console_mode_drifted(mode, wanted)
            && SetConsoleMode(handle, restored_console_mode(mode, wanted)) != 0
        {
            FIXES.fetch_add(1, Relaxed);
        }
        Some(mode)
    }
}

#[cfg(not(windows))]
fn console_input_mode(_repair_for: Option<bool>) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_detects_cooked_quickedit_vt_and_lost_mouse() {
        for (mode, wanted, expected) in [
            (0x0098, true, false),
            (0x01F7, true, true),
            (0x0098 & !0x0010, true, true),
            (0x0098 | 0x0040, true, true),
            (0x0098 | 0x0200, true, true),
            (0x0000, false, false),
            (0x0001, false, true),
            (0x0002, false, true),
            (0x0004, false, true),
            (0x0007, false, true),
            (0x0040, false, false),
        ] {
            assert_eq!(
                console_mode_drifted(mode, wanted),
                expected,
                "input mode {mode:#06x}, mouse wanted {wanted}"
            );
        }
    }

    #[test]
    fn restores_windows_console_mode() {
        assert_eq!(restored_console_mode(0x0277, true), 0x0098);
        assert_eq!(restored_console_mode(0x004f, false), 0x0048);
    }

    #[test]
    fn reassert_action_table() {
        use MouseAction::{Nothing, Reapply, Toggle};
        use Reassert::{Command, Manual, Resize, ScreenSwitch, Tick};

        for (reason, windows, drifted, wanted, expected) in [
            (Tick, true, Some(true), true, Reapply),
            (Tick, true, Some(false), true, Nothing),
            (Tick, true, None, true, Nothing),
            (Command, true, None, true, Reapply),
            (Resize, true, Some(false), true, Nothing),
            (ScreenSwitch, true, None, true, Reapply),
            (Manual, true, Some(false), true, Toggle),
            (Manual, true, Some(false), false, Reapply),
            (Tick, true, Some(true), false, Reapply),
            (Tick, false, None, true, Nothing),
            (Command, false, None, true, Reapply),
            (Resize, false, None, true, Reapply),
            (ScreenSwitch, false, None, true, Reapply),
            (Command, false, None, false, Nothing),
            (Manual, false, None, true, Toggle),
            (Manual, false, None, false, Nothing),
        ] {
            assert_eq!(
                reassert_action(reason, windows, drifted, wanted),
                expected,
                "{reason:?}, Windows {windows}, drifted {drifted:?}, mouse wanted {wanted}"
            );
        }
    }

    #[test]
    fn describe_texts() {
        let mut status = MouseStatus {
            wanted: true,
            console_mode: Some(0x0098),
            fixes: 2,
        };
        assert_eq!(
            status.describe(),
            "mouse on · console input 0x0098 · re-armed 2 times this session"
        );
        status.fixes = 0;
        assert_eq!(status.describe(), "mouse on · console input 0x0098");
        status.console_mode = None;
        assert_eq!(status.describe(), "mouse on");
        status.wanted = false;
        let off = status.describe();
        assert!(off.starts_with("mouse off"));
        assert!(off.contains("mouse on"));
    }
}
