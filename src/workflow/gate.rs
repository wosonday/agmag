use std::io::{self, Read};
use std::ops::Range;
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

        let mut reported_config = None;
        for (side, path) in [(Side::Base, &old_path), (Side::Head, &new_path)] {
            let Some(path) = path.as_deref() else {
                continue;
            };
            if (side == Side::Base || old_path != new_path) && is_protected_path(path) {
                out.push(format!("{path}: protected path changed"));
            }
            if reported_config != Some(path)
                && (is_whole_file_config(path)
                    || scoped_config_changed(path, side, lines.clone(), &mut file_at))
            {
                out.push(format!("{path}: lint/CI config changed"));
                reported_config = Some(path);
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

fn scoped_config_changed<'a>(
    path: &str,
    side: Side,
    lines: impl Iterator<Item = &'a str>,
    file_at: &mut impl FnMut(Side, &str) -> Option<String>,
) -> bool {
    let name = file_name(path);
    let tables: &[&str] = match name {
        "Cargo.toml" => &["lints", "workspace.lints"],
        "pyproject.toml" => &["tool.ruff", "tool.mypy", "tool.pyright", "tool.pytest"],
        "package.json" => &[],
        _ => return false,
    };
    let mut changed = changed_lines(lines, side).peekable();
    if changed.peek().is_none() {
        return false;
    }
    let Some(text) = file_at(side, path) else {
        return false;
    };
    let protected = if name == "package.json" {
        package_script_lines(&text)
    } else {
        text.lines()
            .scan(false, |protected, line| {
                if let Some((table, _)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) {
                    let table = table.trim_start_matches('[').trim();
                    *protected = tables.iter().any(|prefix| table.starts_with(prefix));
                }
                Some(*protected)
            })
            .collect()
    };
    changed.any(|line| protected.get(line - 1) == Some(&true))
}

fn changed_lines<'a>(
    lines: impl Iterator<Item = &'a str>,
    side: Side,
) -> impl Iterator<Item = usize> {
    let (field, marker) = match side {
        Side::Base => (0, '-'),
        Side::Head => (1, '+'),
    };
    let mut number = 0;
    lines.filter_map(move |line| {
        if let Some(header) = line.strip_prefix("@@ ") {
            number = header
                .split_ascii_whitespace()
                .nth(field)
                .and_then(|range| range.strip_prefix(marker))
                .and_then(|range| range.split(',').next())
                .and_then(|start| start.parse().ok())
                .unwrap_or(0);
        } else if number != 0 && (line.starts_with(marker) || line.starts_with(' ')) {
            let current = number;
            number += 1;
            return line.starts_with(marker).then_some(current);
        }
        None
    })
}

fn package_script_lines(text: &str) -> Vec<bool> {
    let mut protected = vec![false; text.lines().count()];
    let line_index = |offset| {
        text.as_bytes()[..offset]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
    };
    for (_, scripts_key, scripts) in json_members(text).filter(|(key, _, _)| key == "scripts") {
        let start = scripts.start;
        for (key, key_start, value) in json_members(&text[scripts]) {
            if matches!(
                key.as_str(),
                "lint" | "typecheck" | "test" | "verify" | "check"
            ) {
                protected[line_index(start + key_start)..=line_index(start + value.end - 1)]
                    .fill(true);
                // Renaming the parent key can disable scripts whose own lines did not change.
                protected[line_index(scripts_key)] = true;
            }
        }
    }
    protected
}

/// Top-level object members with the byte offsets of their key and value.
fn json_members(text: &str) -> impl Iterator<Item = (String, usize, Range<usize>)> + '_ {
    let mut rest = text.trim_start().strip_prefix('{').unwrap_or_default();
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let key_start = text.len() - rest.len();
        let mut key_parser = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let key = key_parser.next()?.ok()?;
        let value_text = rest[key_parser.byte_offset()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        let value_start = text.len() - value_text.len();
        let mut parser = serde_json::Deserializer::from_str(value_text).into_iter::<IgnoredAny>();
        parser.next()?.ok()?;
        let value_len = parser.byte_offset();
        rest = value_text[value_len..]
            .trim_start()
            .strip_prefix(',')
            .unwrap_or_default();
        Some((key, key_start, value_start..value_start + value_len))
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
        let mut pos = 0;
        let old = take_quoted_path(rest, &mut pos);
        let new = take_quoted_path(rest, &mut pos);
        return (
            old.and_then(|path| path.strip_prefix("a/").map(str::to_string)),
            new.and_then(|path| path.strip_prefix("b/").map(str::to_string)),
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

fn take_quoted_path(s: &str, pos: &mut usize) -> Option<String> {
    while s.as_bytes().get(*pos) == Some(&b' ') {
        *pos += 1;
    }
    let (path, consumed) = unquote_path(&s[*pos..])?;
    *pos += consumed;
    Some(path)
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
