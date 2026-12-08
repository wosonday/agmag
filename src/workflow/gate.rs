use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::de::IgnoredAny;

use crate::proc::{self, KillReport};

use super::meta::{GateShell, resolve_shell_program, shell_invocation, split_gate};

pub struct GateJob {
    pub task_id: String,
    pub cwd: String,
    pub cmd: String,
    pub shell: GateShell,
    pub timeout: Duration,
}

pub struct GateOutcome {
    pub ok: bool,
    pub output: String,
}

pub trait GateExec {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome>;
}

pub struct ShellGate;

impl GateExec for ShellGate {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let outcome = run_gate(&job).unwrap_or_else(|err| GateOutcome {
                ok: false,
                output: format!("gate {}: {err:#}", job.task_id),
            });
            let _ = tx.send(outcome);
        });
        rx
    }
}

fn run_gate(job: &GateJob) -> Result<GateOutcome> {
    let shell = job.shell.resolve();
    let program = resolve_shell_program(shell)
        .with_context(|| format!("gate shell {} not found on PATH", shell.as_str()))?;
    let mut outcome = GateOutcome {
        ok: true,
        output: String::new(),
    };
    for segment in split_gate(&job.cmd) {
        let invocation = shell_invocation(shell, program.clone(), &segment);
        let mut command = Command::new(invocation.program);
        command.args(invocation.args);
        if let Some(raw_arg) = invocation.raw_arg {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.raw_arg(raw_arg);
            }
            #[cfg(unix)]
            command.arg(raw_arg);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .current_dir(&job.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("start gate segment: {segment}"))?;
        let started = Instant::now();
        let stdout = start_reader(child.stdout.take().context("gate stdout missing")?);
        let stderr = start_reader(child.stderr.take().context("gate stderr missing")?);
        let remaining = || job.timeout.saturating_sub(started.elapsed());
        while !proc::gate_shell_exited(&mut child).context("poll gate shell")? {
            let wait = remaining();
            if wait.is_zero() {
                // The shell may exit at any moment; kill_gate_tree keeps its identity
                // (Windows handle / unreaped Unix PID) until the whole tree is cleaned.
                let report = proc::kill_gate_tree(&mut child);
                return Ok(cleanup_failure(
                    format!(
                        "gate timed out after {} s: {segment}",
                        job.timeout.as_secs()
                    ),
                    report,
                ));
            }
            thread::sleep(wait.min(Duration::from_millis(200)));
        }
        let output = stdout.recv_timeout(remaining()).and_then(|stdout| {
            stderr
                .recv_timeout(remaining())
                .map(|stderr| (stdout, stderr))
        });
        if matches!(output, Err(RecvTimeoutError::Timeout)) {
            let report = proc::kill_exited_gate_tree(&child).ok();
            child.wait().context("reap gate shell")?;
            return Ok(cleanup_failure(
                format!("gate output still held open after exit: {segment}"),
                report,
            ));
        }
        let status = child.wait().context("reap gate shell")?;
        let (stdout, stderr) = output.context("gate output reader disconnected")?;
        let stdout = stdout.context("read gate stdout")?;
        let stderr = stderr.context("read gate stderr")?;
        outcome = GateOutcome {
            ok: status.success(),
            output: format!(
                "$ {segment}\nexit {}\n{stdout}\n{stderr}",
                status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| status.to_string())
            ),
        };
        if !outcome.ok {
            break;
        }
    }
    Ok(outcome)
}

fn cleanup_failure(mut output: String, report: Option<KillReport>) -> GateOutcome {
    match report {
        Some(report) if !report.survivors.is_empty() => {
            output.push_str(&format!("\nsurviving process PIDs: {:?}", report.survivors));
        }
        None => output.push_str("\ncould not verify gate process cleanup"),
        _ => {}
    }
    GateOutcome { ok: false, output }
}

fn start_reader(reader: impl Read + Send + 'static) -> Receiver<io::Result<String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(read_tail(reader));
    });
    rx
}

fn read_tail(mut reader: impl Read) -> io::Result<String> {
    const LIMIT: usize = 64 * 1024;
    let mut tail = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        tail.extend_from_slice(&buffer[..count]);
        if tail.len() > LIMIT {
            tail.drain(..tail.len() - LIMIT);
        }
    }
    Ok(String::from_utf8_lossy(&tail).into_owned())
}

/// Check lint suppressions, whole-file configs, and protected paths without reading blobs.
pub fn lint_bypass_violations(diff: &str) -> Vec<String> {
    lint_bypass_violations_with_files(diff, |_, _| None)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// Check a zero-context diff, looking up each side of section-scoped config changes.
/// Suppression matching is textual, so a token inside a string literal also counts.
pub fn lint_bypass_violations_with_files(
    diff: &str,
    mut file_at: impl FnMut(Side, &str) -> Option<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let diff = diff.strip_prefix("diff --git ").unwrap_or(diff);
    for file in diff.split("\ndiff --git ") {
        let mut lines = file.lines().peekable();
        let (mut old_path, mut new_path) =
            diff_header_paths(lines.peek().copied().unwrap_or_default());
        while let Some(line) = lines.next_if(|line| !line.starts_with("@@")) {
            if let Some(rest) = line.strip_prefix("--- ") {
                old_path = header_path(rest, "a/");
            } else if let Some(rest) = line.strip_prefix("+++ ") {
                new_path = header_path(rest, "b/");
                break;
            } else if let Some(rest) = line.strip_prefix("rename from ") {
                old_path = decode_path(rest);
            } else if let Some(rest) = line.strip_prefix("rename to ") {
                new_path = decode_path(rest);
            }
        }

        let old = old_path.as_deref();
        let new = new_path.as_deref();
        for path in old.into_iter().chain(new.filter(|_| old != new)) {
            if is_protected_path(path) {
                out.push(format!("{path}: protected path changed"));
            }
            if is_whole_file_config(path)
                || scoped_config_changed(path, |side| {
                    let side_path = match side {
                        Side::Base => old,
                        Side::Head => new,
                    };
                    side_path
                        .filter(|&p| p == path)
                        .and_then(|p| file_at(side, p))
                })
            {
                out.push(format!("{path}: lint/CI config changed"));
            }
        }
        if let Some(path) = new_path {
            scan_added_suppressions(&path, lines, &mut out);
        }
    }
    out
}

fn scan_added_suppressions<'a>(
    path: &str,
    lines: impl Iterator<Item = &'a str>,
    out: &mut Vec<String>,
) {
    const BAD: [&str; 3] = ["eslint-disable", "@ts-ignore", "@ts-nocheck"];
    const JS_TS: [&str; 8] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];
    let mut pending_cfg_attr = None;
    for line in lines {
        let Some(added) = line.strip_prefix('+') else {
            if !line.starts_with(['-', '\\']) {
                pending_cfg_attr = None;
            }
            continue;
        };
        let mut report = |line: &str| {
            let text: String = line.trim().chars().take(200).collect();
            out.push(format!("{path}: {text}"));
        };
        if path.ends_with(".rs") {
            scan_rust_suppressions(added, &mut pending_cfg_attr, report);
        } else if (JS_TS.iter().any(|ext| path.ends_with(ext))
            && BAD.iter().any(|token| added.contains(token)))
            || ((path.ends_with(".py") || path.ends_with(".pyi")) && has_python_suppression(added))
        {
            report(added);
        }
    }
}

pub fn commit_prefix_violations(task_id: &str, commits: &[(String, String, bool)]) -> Vec<String> {
    let prefix = format!("{task_id}:");
    commits
        .iter()
        .filter(|(_, subject, only_agents)| !only_agents && !subject.starts_with(&prefix))
        .map(|(sha, _, _)| format!("commit {sha}: subject must start with '{prefix}'"))
        .collect()
}

fn scoped_config_changed(path: &str, mut file_at: impl FnMut(Side) -> Option<String>) -> bool {
    let name = file_name(path);
    let prefixes: &[&[&str]] = match name {
        "Cargo.toml" => &[&["lints"], &["workspace", "lints"]],
        "pyproject.toml" => &[
            &["tool", "ruff"],
            &["tool", "mypy"],
            &["tool", "pyright"],
            &["tool", "pytest"],
        ],
        "package.json" => &[],
        _ => return false,
    };
    let base = file_at(Side::Base);
    let head = file_at(Side::Head);
    if base == head {
        return false;
    }
    let base = base.as_deref().unwrap_or_default();
    let head = head.as_deref().unwrap_or_default();
    if name == "package.json" {
        return package_scripts(base) != package_scripts(head);
    }
    match (
        protected_toml_entries(base, prefixes),
        protected_toml_entries(head, prefixes),
    ) {
        (Some(base), Some(head)) => base != head,
        _ => true,
    }
}

type TomlEntry = (Vec<String>, String);

fn protected_toml_entries(text: &str, prefixes: &[&[&str]]) -> Option<Vec<TomlEntry>> {
    let is_protected = |path: &[String]| {
        prefixes.iter().any(|prefix| {
            path.get(..prefix.len())
                .is_some_and(|start| start == *prefix)
        })
    };
    let mut entries: Vec<TomlEntry> = Vec::new();
    let mut table = Vec::new();
    let mut protected_table = false;
    let mut after_protected_table = false;
    let mut protected_key = false;
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    while let Some(raw) = rest.split_inclusive('\n').next() {
        let line = raw.trim();
        if let Some((path, marker)) = toml_header(line) {
            after_protected_table = protected_table;
            protected_table = is_protected(&path);
            table = path;
            if protected_table {
                entries.push((table.clone(), marker.into()));
            }
            protected_key = false;
        } else if let Some((key, equals)) = toml_key(raw) {
            let path: Vec<_> = table.iter().cloned().chain(key).collect();
            protected_key = is_protected(&path);
            let value = rest[equals + 1..].trim_start_matches([' ', '\t']);
            let value_end = toml_value_end(value);
            if toml::de::DeValue::parse(value[..value_end].trim_end()).is_err() {
                if protected_key || protected_table || after_protected_table {
                    return None;
                }
            } else {
                let suffix_len = value[value_end..]
                    .split_inclusive('\n')
                    .next()
                    .map_or(0, str::len);
                let end = rest.len() - value.len() + value_end + suffix_len;
                if protected_key {
                    // Keep the source formatting within each entry, apart from trailing whitespace.
                    let value = rest[..end]
                        .lines()
                        .map(str::trim_end)
                        .collect::<Vec<_>>()
                        .join("\n");
                    entries.push((path, value));
                }
                after_protected_table = false;
                rest = &rest[end..];
                continue;
            }
        } else if !line.is_empty()
            && !line.starts_with('#')
            && (protected_table || after_protected_table)
        {
            return None;
        } else if protected_key && let Some((_, value)) = entries.last_mut() {
            value.push('\n');
            value.push_str(raw.trim_end());
        }
        rest = &rest[raw.len()..];
    }
    entries.sort_unstable();
    Some(entries)
}

fn toml_header(line: &str) -> Option<(Vec<String>, &'static str)> {
    let (body, close, marker) = if let Some(body) = line.strip_prefix("[[") {
        (body, "]]", "[[]]")
    } else {
        (line.strip_prefix('[')?, "]", "[]")
    };
    body.match_indices(close).find_map(|(end, _)| {
        let tail = body[end + close.len()..].trim_start();
        if tail.is_empty() || tail.starts_with('#') {
            toml_path(&body[..end]).map(|path| (path, marker))
        } else {
            None
        }
    })
}

fn toml_key(line: &str) -> Option<(Vec<String>, usize)> {
    line.match_indices('=')
        .find_map(|(end, _)| toml_path(&line[..end]).map(|path| (path, end)))
}

fn toml_path(key: &str) -> Option<Vec<String>> {
    // A dummy assignment lets the TOML parser decode quoted and dotted keys.
    use toml::de::{DeTable, DeValue};

    let assignment = format!("{key} = true");
    let mut table = DeTable::parse(&assignment).ok()?.into_inner();
    let mut path = Vec::new();
    while table.len() == 1 {
        let (segment, value) = table.into_iter().next()?;
        path.push(segment.into_inner().into_owned());
        let span = value.span();
        match value.into_inner() {
            DeValue::Table(nested) => table = nested,
            DeValue::Boolean(true) if span.end == assignment.len() => return Some(path),
            _ => return None,
        }
    }
    None
}

/// Find the end of the value's last line without treating its contents as statements.
fn toml_value_end(value: &str) -> usize {
    let mut bytes = value.bytes().enumerate().peekable();
    let mut depth = 0usize;
    while let Some((offset, byte)) = bytes.next() {
        match byte {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            b'\n' | b'#' if depth == 0 => return offset,
            b'#' => while bytes.next_if(|&(_, byte)| byte != b'\n').is_some() {},
            quote @ (b'\'' | b'"') => {
                let triple = [quote; 3];
                let multiline = value.as_bytes()[offset..].starts_with(&triple);
                if multiline {
                    bytes.nth(1);
                }
                while let Some((index, byte)) = bytes.next_if(|&(_, b)| multiline || b != b'\n') {
                    if byte == b'\\' && quote == b'"' {
                        bytes.next_if(|&(_, b)| multiline || b != b'\n');
                    } else if byte == quote {
                        if !multiline {
                            break;
                        }
                        if value.as_bytes()[index..].starts_with(&triple) {
                            while bytes.next_if(|&(_, byte)| byte == quote).is_some() {}
                            break;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    value.len()
}

type ScriptValue<'a> = Result<serde_json::Value, &'a str>;

fn package_scripts(text: &str) -> (usize, [Option<ScriptValue<'_>>; 5]) {
    const KEYS: [&str; 5] = ["lint", "typecheck", "test", "verify", "check"];
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut count = 0;
    let mut effective = "";
    for (_, value) in json_members(text).filter(|(key, _)| key == "scripts") {
        count += 1;
        effective = value;
    }
    let mut scripts = [const { None }; KEYS.len()];
    for (key, value) in json_members(effective) {
        if let Some(index) = KEYS.iter().position(|&protected| protected == key) {
            scripts[index] = Some(serde_json::from_str(value).map_err(|_| value));
        }
    }
    (count, scripts)
}

/// Top-level object members in source order, including duplicate keys.
fn json_members(text: &str) -> impl Iterator<Item = (String, &str)> {
    let mut rest = text.trim_start().strip_prefix('{').unwrap_or_default();
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let mut key_parser = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let key = key_parser.next()?.ok()?;
        let value_text = rest[key_parser.byte_offset()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        let mut parser = serde_json::Deserializer::from_str(value_text).into_iter::<IgnoredAny>();
        parser.next()?.ok()?;
        let value_len = parser.byte_offset();
        rest = value_text[value_len..]
            .trim_start()
            .strip_prefix(',')
            .unwrap_or_default();
        Some((key, &value_text[..value_len]))
    })
}

fn has_python_suppression(line: &str) -> bool {
    line.split('#').skip(1).any(|comment| {
        let comment = comment.trim_start();
        let (directive, expected) = if let Some(rest) = comment
            .strip_prefix("type:")
            .or_else(|| comment.strip_prefix("pyright:"))
        {
            (rest, "ignore")
        } else {
            (comment.strip_prefix("ruff:").unwrap_or(comment), "noqa")
        };
        directive
            .trim_start()
            .split(|ch: char| !is_word_char(ch))
            .next()
            .is_some_and(|word| {
                word == expected || expected == "noqa" && word.eq_ignore_ascii_case(expected)
            })
    })
}

fn scan_rust_suppressions<'a>(
    line: &'a str,
    pending_cfg_attr: &mut Option<&'a str>,
    mut report: impl FnMut(&str),
) {
    let trimmed = line.trim_start();
    if trimmed.starts_with("#[") || trimmed.starts_with("#![") {
        // A new attribute starts: drop any unterminated pending state from an earlier line.
        *pending_cfg_attr = None;
    }
    for (index, part) in line.split('#').enumerate() {
        let mut arguments = part;
        if index > 0
            && let Some((name, body)) = part
                .strip_prefix('!')
                .unwrap_or(part)
                .strip_prefix('[')
                .and_then(|attribute| attribute.split_once('('))
        {
            match name.trim() {
                "allow" | "expect" => report(line),
                "cfg_attr" => {
                    *pending_cfg_attr = Some(line);
                    arguments = body;
                }
                _ => {}
            }
        }
        if let Some(opening) = *pending_cfg_attr {
            let closing = arguments.match_indices(']').find_map(|(index, _)| {
                let before = arguments[..index].trim_end();
                (before.is_empty() || before.ends_with(')')).then_some(index)
            });
            let body = &arguments[..closing.unwrap_or(arguments.len())];
            let suppressed = body.match_indices('(').any(|(index, _)| {
                let name = body[..index]
                    .trim_end()
                    .rsplit(|ch: char| !is_word_char(ch))
                    .next();
                matches!(name, Some("allow" | "expect"))
            });
            if suppressed {
                report(opening);
            }
            if suppressed || closing.is_some() {
                *pending_cfg_attr = None;
            }
        }
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Path pair from a `diff --git a/<old> b/<new>` line, honouring C-quoted paths.
fn diff_header_paths(rest: &str) -> (Option<String>, Option<String>) {
    if rest.starts_with('"') {
        let Some((old, end)) = unquote_path(rest) else {
            return (None, None);
        };
        return (
            old.strip_prefix("a/").map(str::to_string),
            header_path(rest[end..].trim_start_matches(' '), "b/"),
        );
    }
    if let Some((old, _)) = rest.split_once(" \"") {
        return (
            header_path(old, "a/"),
            header_path(&rest[old.len() + 1..], "b/"),
        );
    }
    // For equal paths, split at the midpoint even if the path itself contains " b/".
    let middle = rest.len().saturating_sub(1) / 2;
    if let (Some(old), Some(new)) = (rest.get(..middle), rest.get(middle..))
        && let (Some(old), Some(new)) = (old.strip_prefix("a/"), new.strip_prefix(" b/"))
        && old == new
    {
        return (Some(old.into()), Some(new.into()));
    }
    match rest.rsplit_once(" b/") {
        Some((old, new)) => (
            old.strip_prefix("a/").map(str::to_string),
            Some(new.to_string()),
        ),
        None => (None, None),
    }
}

/// `--- a/<path>` / `+++ b/<path>` header path; `/dev/null` and other sides yield None.
fn header_path(rest: &str, side: &str) -> Option<String> {
    let rest = rest.trim_end_matches(['\t', '\r']);
    decode_path(rest)?.strip_prefix(side).map(str::to_string)
}

fn decode_path(path: &str) -> Option<String> {
    if path.starts_with('"') {
        unquote_path(path).map(|(path, _)| path)
    } else {
        Some(path.into())
    }
}

/// Decode a git C-quoted path such as `"b/src/\303\251.ts"` into its UTF-8 text.
fn unquote_path(quoted: &str) -> Option<(String, usize)> {
    let bytes = quoted.as_bytes();
    if bytes.first() != Some(&b'"') {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((String::from_utf8_lossy(&out).into_owned(), i + 1)),
            b'\\' => {
                i += 1;
                let byte = *bytes.get(i)?;
                if (b'0'..=b'7').contains(&byte) {
                    let mut value = 0u32;
                    let mut digits = 0;
                    while digits < 3 && i < bytes.len() && (b'0'..=b'7').contains(&bytes[i]) {
                        value = value * 8 + u32::from(bytes[i] - b'0');
                        i += 1;
                        digits += 1;
                    }
                    out.push(value as u8);
                    continue;
                }
                out.push(match byte {
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 0x0b,
                    b'f' => 0x0c,
                    b'r' => b'\r',
                    other => other,
                });
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    None
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_whole_file_config(path: &str) -> bool {
    let name = file_name(path);
    (name.starts_with("eslint.config.") && name.len() > "eslint.config.".len())
        || name.starts_with(".eslintrc")
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || matches!(
            name,
            "ruff.toml"
                | ".ruff.toml"
                | "clippy.toml"
                | ".clippy.toml"
                | "rustfmt.toml"
                | ".rustfmt.toml"
        )
        || path.strip_prefix(".github/workflows/").is_some_and(|file| {
            !file.contains('/') && (file.ends_with(".yml") || file.ends_with(".yaml"))
        })
}

fn is_protected_path(path: &str) -> bool {
    path.starts_with(".agents/memory/published/") || path.starts_with(".ua/")
}
