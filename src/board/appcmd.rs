//! Commands handled by the full-screen app itself, before the shared dispatcher.

use super::topbar::ViewTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseArg {
    Rearm,
    On,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCmd {
    Mouse(MouseArg),
    Tab(Option<ViewTab>),
    Msgs(Option<bool>),
}

/// `None` means the line goes to the shared dispatcher.
pub fn parse_app_command(line: &str) -> Option<Result<AppCmd, String>> {
    let line = line.trim();
    let (command, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    match command {
        "mouse" => {
            let mut args = args.split_whitespace();
            Some(match (args.next(), args.next()) {
                (None, None) => Ok(AppCmd::Mouse(MouseArg::Rearm)),
                (Some("on"), None) => Ok(AppCmd::Mouse(MouseArg::On)),
                (Some("off"), None) => Ok(AppCmd::Mouse(MouseArg::Off)),
                _ => Err("usage: mouse [on|off]".into()),
            })
        }
        "tab" if args.is_empty() => Some(Ok(AppCmd::Tab(None))),
        "tab" => Some(ViewTab::parse(args).map(|tab| AppCmd::Tab(Some(tab)))),
        "msgs" => Some(match args.trim() {
            "" => Ok(AppCmd::Msgs(None)),
            "all" => Ok(AppCmd::Msgs(Some(true))),
            "recent" => Ok(AppCmd::Msgs(Some(false))),
            _ => Err("usage: msgs [all|recent]".into()),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tab_variants() {
        use crate::dashboard::Section;

        for (line, expected) in [
            ("tab", Some(Ok(AppCmd::Tab(None)))),
            (
                "tab t",
                Some(Ok(AppCmd::Tab(Some(ViewTab::Section(Section::Terminals))))),
            ),
            ("tab 1", Some(Ok(AppCmd::Tab(Some(ViewTab::Overview))))),
            ("table", None),
        ] {
            assert_eq!(parse_app_command(line), expected, "{line:?}");
        }

        let error = parse_app_command("tab nope").unwrap().unwrap_err();
        assert!(error.contains("unknown tab"), "{error}");
    }

    #[test]
    fn parse_msgs_variants() {
        use AppCmd::Msgs;

        for (line, expected) in [
            ("msgs", Some(Ok(Msgs(None)))),
            ("msgs   all", Some(Ok(Msgs(Some(true))))),
            ("msgs recent", Some(Ok(Msgs(Some(false))))),
            ("msgs x", Some(Err("usage: msgs [all|recent]".into()))),
            (
                "msgs all recent",
                Some(Err("usage: msgs [all|recent]".into())),
            ),
            ("msgsx", None),
        ] {
            assert_eq!(parse_app_command(line), expected, "{line:?}");
        }
    }

    #[test]
    fn parse_mouse_variants() {
        use AppCmd::Mouse;
        use MouseArg::{Off, On, Rearm};

        for (line, expected) in [
            ("mouse", Some(Ok(Mouse(Rearm)))),
            ("  mouse  ", Some(Ok(Mouse(Rearm)))),
            ("mouse on", Some(Ok(Mouse(On)))),
            ("mouse off", Some(Ok(Mouse(Off)))),
            ("mouse x", Some(Err("usage: mouse [on|off]".into()))),
            ("mouse on off", Some(Err("usage: mouse [on|off]".into()))),
            ("Mouse", None),
            ("mousey", None),
            ("view terminals", None),
            ("", None),
        ] {
            assert_eq!(parse_app_command(line), expected, "{line:?}");
        }
    }
}
