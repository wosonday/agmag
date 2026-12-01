//! Commands handled by the full-screen app itself, before the shared dispatcher.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseArg {
    Rearm,
    On,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCmd {
    Mouse(MouseArg),
}

/// `None` means the line goes to the shared dispatcher.
pub fn parse_app_command(line: &str) -> Option<Result<AppCmd, String>> {
    let mut words = line.split_whitespace();
    if words.next()? != "mouse" {
        return None;
    }

    let arg = match (words.next(), words.next()) {
        (None, None) => MouseArg::Rearm,
        (Some("on"), None) => MouseArg::On,
        (Some("off"), None) => MouseArg::Off,
        _ => return Some(Err("usage: mouse [on|off]".into())),
    };
    Some(Ok(AppCmd::Mouse(arg)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
