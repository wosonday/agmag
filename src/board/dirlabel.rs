//! Short working-directory labels for the Terminals table. No I/O.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::dashboard::sanitize_one_line;

/// One clean, forward-slash path; a trailing slash is dropped except on a root (`/` or `C:/`).
fn normalize(raw: &str) -> String {
    let path = sanitize_one_line(raw).trim().replace('\\', "/");
    if path.len() > 1 && path.ends_with('/') && !(path.len() == 3 && path.as_bytes()[1] == b':') {
        path[..path.len() - 1].to_string()
    } else {
        path
    }
}

/// `path` is under `home`, and only at a component boundary. Drive-letter homes ignore ASCII case.
fn under_home(path: &str, home: &str) -> bool {
    if path.len() < home.len() {
        return false;
    }
    if path.len() > home.len() && path.as_bytes()[home.len()] != b'/' {
        return false;
    }
    let drive =
        home.len() >= 2 && home.as_bytes()[0].is_ascii_alphabetic() && home.as_bytes()[1] == b':';
    let base = &path.as_bytes()[..home.len()];
    if drive {
        base.iter()
            .zip(home.as_bytes())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    } else {
        base == home.as_bytes()
    }
}

/// Longest suffix of `s` that fits in `budget` cells, never splitting a wide character.
fn right_cells(s: &str, budget: usize) -> String {
    let mut used = 0;
    let mut start = s.len();
    for (i, ch) in s.char_indices().rev() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + width > budget {
            break;
        }
        used += width;
        start = i;
    }
    s[start..].to_string()
}

/// Short working-directory label, bounded by `max_cells` display cells.
pub fn short_dir(cwd: &str, home: Option<&str>, max_cells: usize, ascii: bool) -> String {
    if max_cells == 0 {
        return String::new();
    }
    let mut path = normalize(cwd);
    if path.is_empty() {
        return "-".to_string();
    }
    if let Some(home) = home {
        let home = normalize(home);
        if !home.is_empty() && under_home(&path, &home) {
            path = match &path[home.len()..] {
                "" => "~".to_string(),
                rest => format!("~{rest}"),
            };
        }
    }
    if path.width() <= max_cells {
        return path;
    }

    let ellipsis = if ascii { "..." } else { "…" };
    let ew = ellipsis.width();
    let (last, parent) = match path.rsplit_once('/') {
        Some((before, last)) => (last, before.rsplit('/').next().unwrap_or("")),
        None => (path.as_str(), ""),
    };
    if !parent.is_empty() {
        let candidate = format!("{ellipsis}/{parent}/{last}");
        if candidate.width() <= max_cells {
            return candidate;
        }
    }
    let candidate = format!("{ellipsis}/{last}");
    if candidate.width() <= max_cells {
        return candidate;
    }
    if ew > max_cells {
        right_cells(last, max_cells)
    } else {
        format!("{ellipsis}{}", right_cells(last, max_cells - ew))
    }
}

#[cfg(test)]
mod tests {
    use super::short_dir;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn empty_is_dash() {
        assert_eq!(short_dir("", None, 28, false), "-");
        assert_eq!(short_dir("   ", None, 28, false), "-");
    }

    #[test]
    fn backslashes_and_trailing_slash() {
        assert_eq!(
            short_dir("D:\\Project\\agmag.wt\\tui-ux\\", None, 28, false),
            "D:/Project/agmag.wt/tui-ux"
        );
        assert_eq!(short_dir("/", None, 28, false), "/");
        assert_eq!(short_dir("C:\\", None, 28, false), "C:/");
    }

    #[test]
    fn home_becomes_tilde() {
        assert_eq!(
            short_dir(
                "C:\\Users\\Thanh\\proj",
                Some("c:\\users\\thanh"),
                28,
                false
            ),
            "~/proj"
        );
        assert_eq!(
            short_dir("C:\\Users\\Thanh", Some("c:\\users\\thanh"), 28, false),
            "~"
        );
        assert_eq!(short_dir("/home/a/x", Some("/home/a"), 28, false), "~/x");
        assert_eq!(
            short_dir("/home/ab/x", Some("/home/a"), 28, false),
            "/home/ab/x"
        );
        assert_eq!(
            short_dir("/Home/a/x", Some("/home/a"), 28, false),
            "/Home/a/x"
        );
    }

    #[test]
    fn shortens_from_the_left() {
        assert_eq!(
            short_dir("D:/Project/agmag.wt/tui-ux", None, 20, false),
            "…/agmag.wt/tui-ux"
        );
        assert_eq!(
            short_dir("D:/Project/agmag.wt/tui-ux", None, 10, false),
            "…/tui-ux"
        );
        assert_eq!(
            short_dir("D:/Project/agmag.wt/tui-ux", None, 5, false),
            "…i-ux"
        );
        assert_eq!(
            short_dir("D:/Project/agmag.wt/tui-ux", None, 10, true),
            ".../tui-ux"
        );
    }

    #[test]
    fn wide_chars_never_split() {
        assert_eq!(short_dir("C:/dự-án/漢字漢字", None, 7, false), "…字漢字");
        for max in 1..=30 {
            let out = short_dir("C:/dự-án/漢字漢字", None, max, false);
            assert!(
                out.width() <= max,
                "max {max}: {out} is {} cells",
                out.width()
            );
        }
    }

    #[test]
    fn hostile_text_is_sanitized() {
        let out = short_dir("D:/x\x1b[31m/y\n\x07z", None, 28, false);
        assert!(!out.chars().any(char::is_control), "{out:?}");
        assert!(!out.contains('\x1b'), "{out:?}");
    }

    #[test]
    fn max_zero_is_empty() {
        assert_eq!(short_dir("D:/x", None, 0, false), "");
    }
}
