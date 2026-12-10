use std::fs;
use std::path::Path;

use walkdir::WalkDir;

/// Skip the item after a `#[cfg(test)]` line: from the next line, count braces until
/// the depth returns to zero.
fn skip_item(lines: &[&str], mut index: usize) -> usize {
    let mut depth = 0usize;
    while index < lines.len() {
        let (open, close) = code_braces(lines[index]);
        depth += open;
        depth = depth.saturating_sub(close);
        index += 1;
        if depth == 0 {
            break;
        }
    }
    index
}

/// Count `{` and `}` in code only: not inside a `// comment`, a `"string"` or a `'{'` char literal.
/// A heuristic for one line; multi-line and raw strings are not tracked.
fn code_braces(line: &str) -> (usize, usize) {
    let chars: Vec<char> = line.chars().collect();
    let (mut open, mut close, mut in_str, mut i) = (0, 0, false, 0);
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            match c {
                '\\' => i += 1,
                '"' => in_str = false,
                _ => {}
            }
        } else {
            match c {
                '"' => in_str = true,
                '/' if chars.get(i + 1) == Some(&'/') => break,
                '\'' if chars.get(i + 2) == Some(&'\'') => i += 2,
                '{' => open += 1,
                '}' => close += 1,
                _ => {}
            }
        }
        i += 1;
    }
    (open, close)
}

/// The part of `rest` before the next builder on the same line, and whether one was found.
fn until_next_builder(rest: &str) -> (&str, bool) {
    let cut = [rest.find("quiet_command("), rest.find("Command::new(")]
        .into_iter()
        .flatten()
        .min();
    match cut {
        Some(at) => (&rest[..at], true),
        None => (rest, false),
    }
}

fn missing_stdin(src_root: &Path) -> Vec<String> {
    let proc_source = src_root.join("proc.rs");
    let mut failures = Vec::new();
    for entry in WalkDir::new(src_root).sort_by_file_name() {
        let entry = entry.expect("walk Rust source tree");
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let source = fs::read_to_string(path).expect("read Rust source file");
        let lines: Vec<_> = source.lines().collect();
        let mut index = 0;
        while index < lines.len() {
            let line = lines[index];
            // Test modules are exempt; code after them is scanned again.
            if line.trim_start().starts_with("#[cfg(test)]") {
                index = skip_item(&lines, index + 1);
                continue;
            }
            // Only the factory itself is exempt: it returns a builder without spawning it.
            if path == proc_source
                && (line.trim_start().starts_with("pub fn quiet_command(")
                    || line.trim() == "let command = Command::new(program);")
            {
                index += 1;
                continue;
            }
            let constructors: Vec<_> = line
                .match_indices("quiet_command(")
                .chain(line.match_indices("Command::new("))
                .collect();
            for (offset, constructor) in constructors {
                let indent = line.len() - line.trim_start().len();
                // A later builder on the same line must not vouch for this one either.
                let (rest, cut) = until_next_builder(&line[offset + constructor.len()..]);
                let next_lines = lines[index + 1..].iter().take(79).take_while(|next| {
                    let trimmed = next.trim_start();
                    let starts_function = ["fn ", "pub fn ", "pub(crate) fn "]
                        .iter()
                        .any(|prefix| trimmed.starts_with(prefix));
                    // Attributes inside a function can precede the stdin setting.
                    let starts_item =
                        trimmed.starts_with("#[") && next.len() - trimmed.len() < indent;
                    // A later builder must not vouch for an earlier one.
                    let starts_builder =
                        next.contains("quiet_command(") || next.contains("Command::new(");
                    !starts_function && !starts_item && !starts_builder
                });
                let isolated = std::iter::once(rest)
                    .chain(next_lines.copied().filter(|_| !cut))
                    .any(|line| line.contains(".stdin(") || line.contains(".output()"));
                if !isolated {
                    let relative = path.strip_prefix(src_root).unwrap_or(path);
                    failures.push(format!("{}:{}", relative.display(), index + 1));
                }
            }
            index += 1;
        }
    }
    failures
}

#[test]
fn spawned_children_never_inherit_stdin() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let failures = missing_stdin(&root.join("src"));
    assert!(
        failures.is_empty(),
        "Commands missing explicit stdin or .output():\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[test]
fn stdin_scan_checks_code_after_a_test_module() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\nfn f() {\n    let _ = quiet_command(\"git\").status();\n}\n",
    )?;
    assert_eq!(missing_stdin(&src), ["x.rs:6"]);
    Ok(())
}

#[test]
fn stdin_scan_does_not_credit_the_next_builder() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "fn f() {\n    quiet_command(\"a\").status();\n    quiet_command(\"b\").output();\n}\n",
    )?;
    assert_eq!(missing_stdin(&src), ["x.rs:2"]);
    Ok(())
}

#[test]
fn stdin_scan_accepts_explicit_stdin() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "fn f() {\n    quiet_command(\"git\").stdin(Stdio::null()).status();\n}\n#[cfg(test)]\nmod tests {\n    fn t() { quiet_command(\"git\").status(); }\n}\n",
    )?;
    assert!(missing_stdin(&src).is_empty());
    Ok(())
}

#[test]
fn stdin_scan_ignores_a_brace_in_a_test_module_comment() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "#[cfg(test)]\nmod tests {\n    // {\n}\nfn f() {\n    let _ = quiet_command(\"git\").status();\n}\n",
    )?;
    assert_eq!(missing_stdin(&src), ["x.rs:6"]);
    Ok(())
}

#[test]
fn stdin_scan_ignores_a_brace_in_a_test_module_string() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "#[cfg(test)]\nmod tests {\n    const CLOSE: &str = \"}\";\n    fn t() { let _ = quiet_command(\"git\").status(); }\n}\n",
    )?;
    assert!(missing_stdin(&src).is_empty());
    Ok(())
}

#[test]
fn stdin_scan_does_not_credit_a_later_builder_on_the_same_line() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("x.rs"),
        "fn f() {\n    quiet_command(\"a\").status(); quiet_command(\"b\").output();\n}\n",
    )?;
    assert_eq!(missing_stdin(&src), ["x.rs:2"]);
    Ok(())
}
