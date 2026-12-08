use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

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

/// Added lint suppressions in JS/TS, Python, and Rust sources, plus ESLint config changes.
/// Matching is textual, so a suppression token inside a string literal also counts.
pub fn lint_bypass_violations(diff: &str) -> Vec<String> {
    const BAD: [&str; 3] = ["eslint-disable", "@ts-ignore", "@ts-nocheck"];
    const JS_TS: [&str; 8] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];

    let mut out = Vec::new();
    let mut new_path: Option<String> = None;
    let mut in_hunk = false;
    let mut config_flagged = false;
    let mut pending_cfg_attr = None;

    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            pending_cfg_attr = None;
            let (old_path, new) = diff_header_paths(rest);
            let old_cfg = old_path.as_deref().is_some_and(is_eslint_config);
            let new_cfg = new != old_path && new.as_deref().is_some_and(is_eslint_config);
            if old_cfg && let Some(path) = &old_path {
                out.push(format!("{path}: ESLint config changed"));
            }
            if new_cfg && let Some(path) = &new {
                out.push(format!("{path}: ESLint config changed"));
            }
            new_path = new;
            config_flagged = old_cfg || new_cfg;
            continue;
        }
        if in_hunk {
            // Inside a hunk, `+++`/`---` are content, not paths.
            let Some(added) = line.strip_prefix('+') else {
                if !line.starts_with(['-', '\\']) {
                    pending_cfg_attr = None;
                }
                continue;
            };
            let Some(path) = &new_path else { continue };
            let mut report = |line: &str| {
                let text: String = line.trim().chars().take(200).collect();
                out.push(format!("{path}: {text}"));
            };
            if path.ends_with(".rs") {
                scan_rust_suppressions(added, &mut pending_cfg_attr, report);
            } else if (JS_TS.iter().any(|ext| path.ends_with(ext))
                && BAD.iter().any(|token| added.contains(token)))
                || ((path.ends_with(".py") || path.ends_with(".pyi"))
                    && has_python_suppression(added))
            {
                report(added);
            }
            continue;
        }
        if line.starts_with("@@") {
            in_hunk = true;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            if !config_flagged
                && let Some(path) = header_path(rest, "a/")
                && is_eslint_config(&path)
            {
                out.push(format!("{path}: ESLint config changed"));
                config_flagged = true;
            }
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            new_path = header_path(rest, "b/");
            if !config_flagged
                && let Some(path) = &new_path
                && is_eslint_config(path)
            {
                out.push(format!("{path}: ESLint config changed"));
                config_flagged = true;
            }
            // Real git output has a `@@` next, but tolerate header-only snippets.
            in_hunk = true;
        }
    }
    out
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
    let rest = rest.trim_end();
    if rest.starts_with('"') {
        let mut pos = 0;
        let old = take_quoted_path(rest, &mut pos);
        let new = take_quoted_path(rest, &mut pos);
        return (
            old.and_then(|path| path.strip_prefix("a/").map(str::to_string)),
            new.and_then(|path| path.strip_prefix("b/").map(str::to_string)),
        );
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
    let path = if rest.starts_with('"') {
        unquote_path(rest)?.0
    } else {
        rest.to_string()
    };
    path.strip_prefix(side).map(str::to_string)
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

fn is_eslint_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with("eslint.config.") && name.len() > "eslint.config.".len())
        || name.starts_with(".eslintrc")
}
