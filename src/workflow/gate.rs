use std::collections::BTreeSet;
use std::io::{self, Read};
use std::iter::Peekable;
use std::process::{Command, Stdio};
use std::str::Lines;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value as JsonValue;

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

pub fn path_allowed(patterns: &[String], path: &str) -> bool {
    if path.split('/').any(|segment| segment == "..") {
        return false;
    }
    if path.starts_with(".agents/") {
        return true;
    }
    let segments: Vec<_> = path.split('/').collect();
    patterns
        .iter()
        .any(|pattern| path_matches_pattern(pattern, &segments))
}

fn path_matches_pattern(pattern: &str, path: &[&str]) -> bool {
    let directory = pattern.strip_suffix('/');
    let mut matched = vec![false; path.len() + 1];
    matched[0] = true;
    // Each entry tracks whether the pattern so far matches that prefix length.
    for segment in directory.unwrap_or(pattern).split('/') {
        if segment == "**" {
            for i in 1..matched.len() {
                matched[i] |= matched[i - 1];
            }
        } else {
            for (i, part) in path.iter().enumerate().rev() {
                matched[i + 1] = matched[i] && segment_matches_pattern(segment, part);
            }
            matched[0] = false;
        }
    }
    if directory.is_some() {
        matched[..path.len()].contains(&true)
    } else {
        matched[path.len()]
    }
}

fn segment_matches_pattern(pattern: &str, part: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return pattern == part;
    }
    let chars: Vec<_> = part.chars().collect();
    let mut matched = vec![false; chars.len() + 1];
    matched[0] = true;
    for token in pattern.chars() {
        if token == '*' {
            for i in 1..matched.len() {
                matched[i] |= matched[i - 1];
            }
        } else {
            for (i, &ch) in chars.iter().enumerate().rev() {
                matched[i + 1] = matched[i] && (token == '?' || token == ch);
            }
            matched[0] = false;
        }
    }
    matched[chars.len()]
}

pub fn out_of_scope_paths(diff: &str, patterns: &[String]) -> Vec<String> {
    let mut outside = BTreeSet::new();
    for file in diff_files(diff) {
        let (old, new) = read_diff_paths(&mut file.lines().peekable());
        // `--submodule=log` output has no `diff --git` header and may list several submodules.
        let mut submodules = 0;
        for rest in file
            .lines()
            .filter_map(|line| line.strip_prefix("Submodule "))
        {
            submodules += 1;
            match submodule_path(rest) {
                Some(path) if path_allowed(patterns, &path) => {}
                Some(path) => {
                    outside.insert(path);
                }
                None => {
                    outside.insert("<unreadable diff entry>".into());
                }
            }
        }
        if old.is_none() && new.is_none() && submodules == 0 && !file.trim().is_empty() {
            outside.insert("<unreadable diff entry>".into());
        }
        outside.extend(
            old.into_iter()
                .chain(new)
                .filter(|path| !path_allowed(patterns, path)),
        );
    }
    outside.into_iter().collect()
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
    for file in diff_files(diff) {
        let mut lines = file.lines().peekable();
        let (old_path, new_path) = read_diff_paths(&mut lines);

        let old = old_path.as_deref();
        let new = new_path.as_deref();
        for path in old.into_iter().chain(new.filter(|_| old != new)) {
            if is_protected_path(path) {
                out.push(format!("{path}: protected path changed"));
            }
            let config_violation = if is_whole_file_config(path) {
                Some("lint/CI config changed")
            } else {
                scoped_config_violation(path, |side| {
                    let side_path = match side {
                        Side::Base => old,
                        Side::Head => new,
                    };
                    side_path
                        .filter(|&p| p == path)
                        .and_then(|p| file_at(side, p))
                })
            };
            if let Some(message) = config_violation {
                out.push(format!("{path}: {message}"));
            }
        }
        if let Some(path) = new_path {
            scan_added_suppressions(&path, lines, &mut out);
        }
    }
    out
}

/// Path from `Submodule <path> <sha>..<sha>[:| (suffix)]`: the text before the first ` <hex>..` token.
fn submodule_path(rest: &str) -> Option<String> {
    rest.match_indices(' ').find_map(|(at, _)| {
        let tail = &rest[at + 1..];
        let hex = tail.bytes().take_while(u8::is_ascii_hexdigit).count();
        (hex >= 7 && tail[hex..].starts_with("..")).then(|| decode_path(&rest[..at]))?
    })
}

fn diff_files(diff: &str) -> impl Iterator<Item = &str> {
    diff.strip_prefix("diff --git ")
        .unwrap_or(diff)
        .split("\ndiff --git ")
}

fn read_diff_paths(lines: &mut Peekable<Lines<'_>>) -> (Option<String>, Option<String>) {
    let (mut old_path, mut new_path) = diff_header_paths(lines.peek().copied().unwrap_or_default());
    while let Some(line) = lines.next_if(|line| !line.starts_with("@@")) {
        if let Some(rest) = line.strip_prefix("--- ") {
            old_path = header_path(rest, "a/");
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            new_path = header_path(rest, "b/");
            break;
        } else if let Some(rest) = line
            .strip_prefix("rename from ")
            .or_else(|| line.strip_prefix("copy from "))
        {
            old_path = decode_path(rest);
        } else if let Some(rest) = line
            .strip_prefix("rename to ")
            .or_else(|| line.strip_prefix("copy to "))
        {
            new_path = decode_path(rest);
        }
    }
    (old_path, new_path)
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

fn scoped_config_violation(
    path: &str,
    mut file_at: impl FnMut(Side) -> Option<String>,
) -> Option<&'static str> {
    let name = file_name(path);
    let subtrees: &[&[&str]] = match name {
        "Cargo.toml" => &[&["lints"], &["workspace", "lints"]],
        "pyproject.toml" => &[
            &["tool", "ruff"],
            &["tool", "mypy"],
            &["tool", "pyright"],
            &["tool", "pytest"],
        ],
        "package.json" | "setup.cfg" | "tox.ini" => &[],
        _ => return None,
    };
    let base = file_at(Side::Base);
    let head = file_at(Side::Head);
    let changed = if name == "package.json" {
        package_scripts_changed(base.as_deref(), head.as_deref())
    } else if matches!(name, "setup.cfg" | "tox.ini") {
        protected_ini_sections(name, base.as_deref())
            .zip(protected_ini_sections(name, head.as_deref()))
            .map(|(base, head)| base != head)
    } else if base != head {
        protected_toml_changed(base.as_deref(), head.as_deref(), subtrees)
    } else {
        Some(false)
    };
    match changed {
        Some(true) => Some("lint/CI config changed"),
        None if base != head || matches!(name, "setup.cfg" | "tox.ini") => {
            Some("lint/CI config changed (unparseable)")
        }
        _ => None,
    }
}

fn protected_ini_sections(name: &str, text: Option<&str>) -> Option<Vec<Vec<String>>> {
    let text = text.unwrap_or_default();
    // shortcut: lossy Git text also rejects literal U+FFFD; use raw blobs if that must be supported.
    if text.contains('\u{fffd}') {
        return None;
    }
    // Python's `str.splitlines()` (pytest's iniconfig) also breaks on these; fail closed on them.
    if text.contains([
        '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{0085}', '\u{2028}', '\u{2029}',
    ]) {
        return None;
    }
    let text = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut blocks = vec![("", Vec::new())];
    for line in text.split('\n') {
        let header = line
            .trim_end_matches([' ', '\t'])
            .strip_prefix('[')
            .and_then(|header| header.strip_suffix(']'))
            .filter(|header| !header.is_empty() && !header.contains(['[', ']']));
        if let Some(header) = header {
            blocks.push((header, Vec::new()));
        } else {
            blocks.last_mut()?.1.push(line);
        }
    }
    Some(
        blocks
            .into_iter()
            .filter(|(section, body)| {
                section.is_empty()
                    || section.eq_ignore_ascii_case("DEFAULT")
                    || (if name == "setup.cfg" {
                        matches!(*section, "mypy" | "tool:pytest" | "flake8")
                            || section.starts_with("mypy-")
                    } else {
                        matches!(*section, "pytest" | "flake8") || section.starts_with("testenv")
                    })
                    || body.iter().any(|line| line.trim_start().starts_with('['))
            })
            .map(|(section, body)| {
                std::iter::once(section)
                    .chain(body.into_iter().filter_map(|line| {
                        let line = line.trim_end();
                        (!line.is_empty() && !line.trim_start().starts_with(['#', ';']))
                            .then_some(line)
                    }))
                    .map(str::to_owned)
                    .collect()
            })
            .collect(),
    )
}

fn protected_toml_changed(
    base: Option<&str>,
    head: Option<&str>,
    paths: &[&[&str]],
) -> Option<bool> {
    let base = toml::from_str::<toml::Table>(base.unwrap_or_default()).ok()?;
    let head = toml::from_str::<toml::Table>(head.unwrap_or_default()).ok()?;
    Some(
        paths
            .iter()
            .any(|path| toml_subtree(&base, path) != toml_subtree(&head, path)),
    )
}

fn toml_subtree<'a>(table: &'a toml::Table, path: &[&str]) -> Option<&'a toml::Value> {
    let (first, rest) = path.split_first()?;
    rest.iter()
        .try_fold(table.get(*first)?, |value, key| value.get(*key))
}

const SCRIPT_KEYS: [&str; 5] = ["lint", "typecheck", "test", "verify", "check"];

fn package_scripts_changed(base: Option<&str>, head: Option<&str>) -> Option<bool> {
    let head = parse_package_json(head).ok()?;
    let base = parse_package_json(base).ok()?;
    let (head_has_duplicates, head_scripts) = head.protected_scripts();
    let (_, base_scripts) = base.protected_scripts();
    let changed = if head_scripts.len() <= 1 && base_scripts.len() <= 1 {
        head_scripts.first().unwrap_or(&[None; SCRIPT_KEYS.len()])
            != base_scripts.first().unwrap_or(&[None; SCRIPT_KEYS.len()])
    } else {
        head_scripts != base_scripts
    };
    Some(head_has_duplicates || changed)
}

fn parse_package_json(text: Option<&str>) -> serde_json::Result<PackageJson> {
    let text = text.unwrap_or("{}");
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
}

type JsonMembers = Vec<(String, JsonValue)>;

#[derive(Default)]
struct PackageJson {
    members: JsonMembers,
    // The JSON maps in members collapse duplicates, so keep script entries in source order.
    script_objects: Vec<JsonMembers>,
}

impl PackageJson {
    fn protected_scripts(&self) -> (bool, Vec<[Option<&JsonValue>; SCRIPT_KEYS.len()]>) {
        let mut duplicate = false;
        let mut projections = Vec::new();
        let mut objects = self.script_objects.iter();
        for (_, value) in self.members.iter().filter(|(key, _)| key == "scripts") {
            let mut values = [None; SCRIPT_KEYS.len()];
            if value.is_object()
                && let Some(entries) = objects.next()
            {
                for (key, value) in entries {
                    if let Some(index) = SCRIPT_KEYS.iter().position(|&protected| protected == key)
                    {
                        duplicate |= values[index].replace(value).is_some();
                    }
                }
            }
            projections.push(values);
        }
        (duplicate, projections)
    }
}

impl<'de> Deserialize<'de> for PackageJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct PackageVisitor;

        impl<'de> Visitor<'de> for PackageVisitor {
            type Value = PackageJson;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a package.json object")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut package = PackageJson::default();
                while let Some(key) = map.next_key::<String>()? {
                    let value = if key == "scripts" {
                        match map.next_value::<ScriptsMember>()? {
                            ScriptsMember::Object(ScriptObject(entries)) => {
                                let object = JsonValue::Object(entries.iter().cloned().collect());
                                package.script_objects.push(entries);
                                object
                            }
                            ScriptsMember::Other(value) => value,
                        }
                    } else {
                        map.next_value()?
                    };
                    package.members.push((key, value));
                }
                Ok(package)
            }
        }

        deserializer.deserialize_map(PackageVisitor)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ScriptsMember {
    Object(ScriptObject),
    Other(JsonValue),
}

struct ScriptObject(JsonMembers);

impl<'de> Deserialize<'de> for ScriptObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ScriptVisitor;

        impl<'de> Visitor<'de> for ScriptVisitor {
            type Value = ScriptObject;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object containing package scripts")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(ScriptObject(entries))
            }
        }

        deserializer.deserialize_map(ScriptVisitor)
    }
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
                | "mypy.ini"
                | ".mypy.ini"
                | "pyrightconfig.json"
                | "pytest.ini"
                | ".flake8"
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
