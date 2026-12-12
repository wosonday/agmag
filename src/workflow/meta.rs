use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::store::TaskRun;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Fast,
    Mid,
    Strong,
}

impl Tier {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "fast" | "nhanh" | "low" => Some(Self::Fast),
            "mid" | "vừa" | "vua" | "medium" => Some(Self::Mid),
            "strong" | "mạnh" | "manh" | "high" => Some(Self::Strong),
            _ => None,
        }
    }

    pub fn next(self) -> Option<Self> {
        match self {
            Self::Fast => Some(Self::Mid),
            Self::Mid => Some(Self::Strong),
            Self::Strong => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Mid => "mid",
            Self::Strong => "strong",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskMeta {
    pub tier: Option<String>,
    pub gate: Option<String>,
    pub verify: Option<String>,
    /// Comma-separated skill names chosen by the manager (`skills:`).
    pub skills: Option<String>,
    /// Comma-separated resolved references (`skill_refs:`): `SKILL.md` paths, `skill://` URIs or
    /// platform IDs.
    pub skill_refs: Option<String>,
}

/// First column-zero `tier:`/`gate:`/`verify:`/`skills:`/`skill_refs:` line wins; an empty value
/// means None.
pub fn parse_task_file(text: &str) -> TaskMeta {
    let mut out = TaskMeta::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        for (key, slot) in [
            ("tier:", &mut out.tier),
            ("gate:", &mut out.gate),
            ("verify:", &mut out.verify),
            ("skills:", &mut out.skills),
            ("skill_refs:", &mut out.skill_refs),
        ] {
            if slot.is_none()
                && let Some(value) = line.strip_prefix(key)
            {
                let value = value.trim();
                if !value.is_empty() {
                    *slot = Some(value.to_string());
                }
            }
        }
    }
    out
}

pub fn valid_task_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 24
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

pub fn split_gate(cmd: &str) -> Vec<String> {
    cmd.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GateShell {
    #[default]
    Platform,
    Cmd,
    Pwsh,
    PowerShell,
    Sh,
    Bash,
}

impl GateShell {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" => Some(Self::Platform),
            "cmd" => Some(Self::Cmd),
            "pwsh" => Some(Self::Pwsh),
            "powershell" => Some(Self::PowerShell),
            "sh" => Some(Self::Sh),
            "bash" => Some(Self::Bash),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "",
            Self::Cmd => "cmd",
            Self::Pwsh => "pwsh",
            Self::PowerShell => "powershell",
            Self::Sh => "sh",
            Self::Bash => "bash",
        }
    }

    pub fn resolve(self) -> Self {
        match self {
            Self::Platform if cfg!(windows) => Self::Cmd,
            Self::Platform => Self::Sh,
            shell => shell,
        }
    }
}

pub struct ShellInvocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub raw_arg: Option<String>,
}

/// Find the selected shell on PATH, skipping Windows' WSL launchers for sh/bash.
pub fn resolve_shell_program(shell: GateShell) -> Option<PathBuf> {
    let shell = shell.resolve();
    if shell == GateShell::Cmd {
        return Some(PathBuf::from("cmd"));
    }
    #[cfg(windows)]
    if matches!(shell, GateShell::Sh | GateShell::Bash)
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        let root = std::path::absolute(root).ok()?;
        let canonical_root = root.canonicalize().unwrap_or_else(|_| root.clone());
        return find_on_path_matching(shell.as_str(), |candidate| {
            !starts_with_case_insensitive(candidate, &root)
                && !candidate
                    .canonicalize()
                    .is_ok_and(|path| starts_with_case_insensitive(&path, &canonical_root))
        });
    }
    find_on_path(shell.as_str())
}

#[cfg(windows)]
fn starts_with_case_insensitive(path: &Path, root: &Path) -> bool {
    Path::new(&path.to_string_lossy().to_ascii_lowercase())
        .starts_with(root.to_string_lossy().to_ascii_lowercase())
}

pub fn shell_invocation(shell: GateShell, program: PathBuf, segment: &str) -> ShellInvocation {
    let (args, raw_arg) = match (shell, cfg!(windows)) {
        (GateShell::Cmd, _) | (GateShell::Platform, true) => (
            vec!["/D".into(), "/S".into(), "/C".into()],
            Some(format!("\"{segment}\"")),
        ),
        (GateShell::Pwsh | GateShell::PowerShell, _) => (
            vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                format!(
                    "$ErrorActionPreference = 'Stop'; {segment}; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}"
                ),
            ],
            None,
        ),
        (GateShell::Sh | GateShell::Bash, _) | (GateShell::Platform, false) => {
            (vec!["-c".into(), segment.into()], None)
        }
    };
    ShellInvocation {
        program,
        args,
        raw_arg,
    }
}

/// Reject prose and missing programs before a gate can burn worker spawns.
pub fn gate_preflight(cmd: &str) -> Result<()> {
    gate_preflight_for(cmd, GateShell::Platform)
}

pub fn gate_preflight_for(cmd: &str, shell: GateShell) -> Result<()> {
    const BUILTINS: [&str; 8] = ["echo", "exit", "cd", "set", "true", "false", "test", "["];
    let powershell = matches!(shell, GateShell::Pwsh | GateShell::PowerShell);
    for segment in split_gate(cmd) {
        let Some(token) = segment.split_whitespace().next() else {
            continue;
        };
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        if token.is_empty() || BUILTINS.contains(&token) || Path::new(token).is_file() {
            continue;
        }
        if (powershell && is_cmdlet(token)) || find_on_path(token).is_some() {
            continue;
        }
        bail!("gate command not found: {segment} (program {token})");
    }
    Ok(())
}

fn is_cmdlet(token: &str) -> bool {
    let Some((verb, noun)) = token.split_once('-') else {
        return false;
    };
    !verb.is_empty()
        && verb.bytes().all(|b| b.is_ascii_alphabetic())
        && noun.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && noun.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn find_on_path(token: &str) -> Option<PathBuf> {
    find_on_path_matching(token, |_| true)
}

fn find_on_path_matching(token: &str, accepts: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let extensions = if Path::new(token).extension().is_none() {
        pathexts()
    } else {
        Vec::new()
    };
    for dir in std::env::split_paths(&path) {
        // Resolve relative PATH entries before the gate changes its working directory.
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &dir
        };
        let Ok(dir) = std::path::absolute(dir) else {
            continue;
        };
        let candidate = dir.join(token);
        if candidate.is_file() && accepts(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        for ext in &extensions {
            let candidate = dir.join(format!("{token}{ext}"));
            if candidate.is_file() && accepts(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn pathexts() -> Vec<String> {
    match std::env::var("PATHEXT") {
        Ok(value) => value
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|s| {
                if s.starts_with('.') {
                    s.to_string()
                } else {
                    format!(".{s}")
                }
            })
            .collect(),
        Err(_) => vec![".COM".into(), ".EXE".into(), ".BAT".into(), ".CMD".into()],
    }
}

pub fn tail_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    s.chars()
        .rev()
        .take(n)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

pub fn stage_name(task: &str, role_letter: char, seq: i64) -> String {
    format!("wf-{task}-{role_letter}{seq}")
}

const BYPASS_RULES: &str = "Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them.";

pub fn worker_brief(run: &TaskRun, report_to: &str) -> String {
    let mut out = format!(
        "You are the worker for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md before starting.\nGate: {}\n{}\nReport: agm send {} --type REPORT --task {} \"<summary>\"\nQuestion: agm send {} --type QUESTION --task {} \"<question>\"",
        run.task_id,
        run.worktree_path,
        run.branch,
        run.task_id,
        run.gate_cmd,
        BYPASS_RULES,
        report_to,
        run.task_id,
        report_to,
        run.task_id,
    );
    if let Some(extra) = &run.brief_extra {
        out.push_str(&format!("\nPrevious attempt failed:\n{extra}"));
    }
    out
}

pub fn reviewer_brief(run: &TaskRun, report_to: &str) -> String {
    let mut brief = format!(
        "You are the reviewer for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md\nBase: {}\nHead: {}\nGate: {}\n{}\nPASS: agm send {} --type PASS --task {} \"<summary>\"\nFAIL: agm send {} --type FAIL --task {} \"<summary>\"\nQuestion: agm send {} --type QUESTION --task {} \"<question>\"",
        run.task_id,
        run.worktree_path,
        run.branch,
        run.task_id,
        run.base_sha,
        run.head_sha.as_deref().unwrap_or(""),
        run.gate_cmd,
        BYPASS_RULES,
        report_to,
        run.task_id,
        report_to,
        run.task_id,
        report_to,
        run.task_id,
    );
    brief.push_str("\nRecord evidence at the reviewed head: for code, cite the affected callers and tests checked; for docs-only changes, cite the links, examples or lint results checked. Note any gaps. A graph is optional.");
    brief.push_str(&format!(
        "\nThe review record must start with verdict: PASS or verdict: FAIL. Tag each blocker on a separate line with class: <tag>. Allowed tags: {}. PASS must have no Blocker items or headings.",
        crate::branches::REVIEW_CLASSES.join(", ")
    ));
    if let Some(head) = &run.head_sha {
        let sha12: String = head.chars().take(12).collect();
        let task_id = &run.task_id;
        let round = run.review_rounds + 1;
        brief.push_str(&format!(
            "\nReview record: before sending your verdict, write .agents/reviews/{task_id}-{round}.md that names commit {sha12}, and commit only that file."
        ));
    }
    brief
}

pub fn docs_brief(run: &TaskRun, report_to: &str) -> String {
    format!(
        "You are updating docs for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md\nGate: {}\nReport: agm send {} --type REPORT --task {} \"<summary>\"\nQuestion: agm send {} --type QUESTION --task {} \"<question>\"",
        run.task_id,
        run.worktree_path,
        run.branch,
        run.task_id,
        run.gate_cmd,
        report_to,
        run.task_id,
        report_to,
        run.task_id,
    )
}

pub fn gate_feedback(attempt: i64, tier: &str, gate: &str, error: &str) -> String {
    format!("Gate attempt {attempt} failed at tier {tier} (`{gate}`):\n{error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_invocation_matches_resolved_shell() {
        let invoke = |shell| shell_invocation(shell, "shell".into(), "echo \"a b\"");
        let platform = invoke(GateShell::Platform);
        let resolved = invoke(GateShell::Platform.resolve());
        assert_eq!(platform.args, resolved.args);
        assert_eq!(platform.raw_arg, resolved.raw_arg);
    }
}
