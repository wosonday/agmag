use std::path::Path;

use anyhow::{Result, bail};

use crate::store::TaskRun;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
}

/// First column-zero `tier:`/`gate:`/`verify:` line wins; an empty value means None.
pub fn parse_task_file(text: &str) -> TaskMeta {
    let mut out = TaskMeta::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        for (key, slot) in [
            ("tier:", &mut out.tier),
            ("gate:", &mut out.gate),
            ("verify:", &mut out.verify),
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

/// Reject prose and missing programs before a gate can burn worker spawns.
pub fn gate_preflight(cmd: &str) -> Result<()> {
    const BUILTINS: [&str; 8] = ["echo", "exit", "cd", "set", "true", "false", "test", "["];
    for segment in split_gate(cmd) {
        let Some(token) = segment.split_whitespace().next() else {
            continue;
        };
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        if token.is_empty() || BUILTINS.contains(&token) || Path::new(token).is_file() {
            continue;
        }
        if on_path(token) {
            continue;
        }
        bail!("gate command not found: {segment} (program {token})");
    }
    Ok(())
}

fn on_path(token: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let has_ext = Path::new(token).extension().is_some();
    for dir in std::env::split_paths(&path) {
        if dir.join(token).is_file() {
            return true;
        }
        #[cfg(windows)]
        if !has_ext {
            for ext in pathexts() {
                if dir.join(format!("{token}{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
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

const BYPASS_RULES: &str =
    "Forbidden: eslint-disable, @ts-ignore, @ts-nocheck; do not edit ESLint config.";

pub fn worker_brief(run: &TaskRun, report_to: &str) -> String {
    let mut out = format!(
        "You are the worker for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md before starting.\nGate: {}\n{}\nReport: agm send {} --type \"BÁO CÁO\" --task {} \"<summary>\"\nQuestion: agm send {} --type HỎI --task {} \"<question>\"",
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
    format!(
        "You are the reviewer for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md\nBase: {}\nHead: {}\nGate: {}\n{}\nPASS: agm send {} --type \"ĐẠT\" --task {} \"<summary>\"\nFAIL: agm send {} --type \"CHƯA ĐẠT\" --task {} \"<summary>\"\nQuestion: agm send {} --type HỎI --task {} \"<question>\"",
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
    )
}

pub fn docs_brief(run: &TaskRun, report_to: &str) -> String {
    format!(
        "You are updating docs for task {}.\nWorktree: {}\nBranch: {}\nRead .agents/tasks/{}.md\nGate: {}\n{}\nReport: agm send {} --type \"BÁO CÁO\" --task {} \"<summary>\"\nQuestion: agm send {} --type HỎI --task {} \"<question>\"",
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
    )
}

pub fn gate_feedback(attempt: i64, tier: &str, gate: &str, error: &str) -> String {
    format!("Gate attempt {attempt} failed at tier {tier} (`{gate}`):\n{error}")
}
