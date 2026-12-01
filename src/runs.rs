//! Headless runs (opencode run / codex exec / copilot -p): records, identity and outcomes. No process control.

use std::fmt::Write;

use anyhow::{Result, anyhow, bail, ensure};
use rusqlite::{Transaction, TransactionBehavior};

use crate::actions::{canonical_kind, format_message, kind_to_english};
use crate::dashboard::format_age_s;
use crate::store::{HeadlessRun, MessageRow, NewRun, RunFinish, Store};
use crate::workflow::meta::tail_chars;

pub const RUN_ENV: &str = "AGM_RUN_ID";
pub const RUN_ACTOR: &str = "agm-run";
pub const RUN_INBOX_KINDS: [&str; 2] = ["QUESTION", "BLOCKED"];
pub const TOOLS: [&str; 4] = ["opencode", "codex", "copilot", "other"];
pub const REASONS: [&str; 7] = [
    "gates",
    "no_changes",
    "no_tests",
    "exit",
    "timeout",
    "question",
    "cancelled",
];
pub const MAX_PROMPT: usize = 65_536;
pub const STALE_AFTER_MS: i64 = 7_200_000;

const MAX_DETAIL: usize = 4000;
const MAX_ERROR: usize = 1200;

fn parse_id(s: &str) -> Option<i64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&id| id > 0)
}

pub fn parse_run_party(s: &str) -> Option<i64> {
    parse_id(s.strip_prefix("run:")?)
}

pub fn parse_run_env(s: &str) -> Option<i64> {
    let s = s.trim();
    parse_run_party(s).or_else(|| parse_id(s))
}

pub fn run_party(id: i64) -> String {
    format!("run:{id}")
}

#[derive(Debug, Default)]
pub struct StartReq {
    pub tool: String,
    pub model: Option<String>,
    pub worktree: Option<String>,
    pub plan: Option<String>,
    pub task: Option<String>,
    pub title: Option<String>,
    pub batch: Option<String>,
    pub prompt: Option<String>,
    pub log_path: Option<String>,
    pub retake_of: Option<i64>,
    pub note: Option<String>,
}

fn load_run(store: &Store, id: i64) -> Result<HeadlessRun> {
    store.run(id)?.ok_or_else(|| anyhow!("unknown run:{id}"))
}

pub(crate) fn send_from_run(
    store: &Store,
    id: i64,
    to: &str,
    kind: &str,
    task: Option<&str>,
    text: &str,
    now: i64,
) -> Result<MessageRow> {
    let tx = Transaction::new_unchecked(store.conn(), TransactionBehavior::Immediate)?;
    let run = load_run(store, id)?;
    ensure!(
        run.status == "running",
        "run:{id} is already {}",
        run.status
    );
    let to = if to == "parent" { &run.parent } else { to };
    let task = task.or(run.task.as_deref());
    let inbox = to == "user" && RUN_INBOX_KINDS.contains(&kind);
    let mut message = MessageRow {
        ts_ms: now,
        from: run_party(id),
        to: to.into(),
        kind: kind.into(),
        task: task.map(String::from),
        text: text.into(),
        status: if inbox { "inbox" } else { "recorded" }.into(),
        ..Default::default()
    };
    message.id = store.add_run_message(&message, id)?;
    if inbox {
        let body = format_message(&message.from, kind, task, text, true);
        store.open_inbox(Some(&message.from), "message", Some(kind), &body, now)?;
    }
    tx.commit()?;
    Ok(message)
}

pub(crate) fn record_to_run(
    store: &Store,
    from: &str,
    id: i64,
    kind: &str,
    task: Option<&str>,
    text: &str,
    now: i64,
) -> Result<MessageRow> {
    let mut message = MessageRow {
        ts_ms: now,
        from: from.into(),
        to: run_party(id),
        kind: kind.into(),
        task: task.map(String::from),
        text: text.into(),
        status: "recorded".into(),
        ..Default::default()
    };
    message.id = store.add_run_message(&message, id)?;
    Ok(message)
}

pub fn start(store: &Store, mut req: StartReq, parent: &str, now: i64) -> Result<HeadlessRun> {
    if let Some(id) = req.retake_of {
        let previous = load_run(store, id)?;
        if req.tool.is_empty() {
            req.tool = previous.tool;
        }
        req.model = req.model.or(previous.model);
        req.worktree = req.worktree.or(Some(previous.worktree));
        req.plan = req.plan.or(previous.plan);
        req.task = req.task.or(previous.task);
        req.title = req.title.or(previous.title);
        let prompt = req.prompt.get_or_insert(previous.prompt);
        if let Some(note) = req.note {
            let _ = write!(prompt, "\n\nUser note (retake of run:{id}): {note}");
        }
    }

    ensure!(
        TOOLS.contains(&req.tool.as_str()),
        "unknown run tool '{}'; use one of: {}",
        req.tool,
        TOOLS.join(", ")
    );
    let worktree = req.worktree.unwrap_or_default();
    let prompt = req.prompt.unwrap_or_default();
    ensure!(!worktree.trim().is_empty(), "run worktree is required");
    ensure!(!prompt.trim().is_empty(), "run prompt is required");
    ensure!(prompt.len() <= MAX_PROMPT, "run prompt exceeds 64 KiB");

    let tx = store.conn().unchecked_transaction()?;
    let id = store.insert_run(
        &NewRun {
            tool: req.tool,
            model: req.model,
            worktree,
            plan: req.plan,
            task: req.task,
            title: req.title,
            batch: req.batch,
            parent: parent.into(),
            retake_of: req.retake_of,
            prompt,
            log_path: req.log_path,
        },
        now,
    )?;
    let run = load_run(store, id)?;
    let title = run_title(&run);
    let model = model_label(&run);
    let subject = if title.is_empty() {
        model
    } else {
        format!("{title} · {model}")
    };
    store.add_run_message(
        &MessageRow {
            ts_ms: now,
            from: parent.into(),
            to: run_party(id),
            kind: "ASSIGN".into(),
            task: run.task.clone(),
            text: format!("{subject} · prompt: agm run show {id}"),
            status: "recorded".into(),
            ..Default::default()
        },
        id,
    )?;
    tx.commit()?;
    Ok(run)
}

#[derive(Debug, Default)]
pub struct FinishReq {
    pub status: String,
    pub reason: Option<String>,
    pub exit_code: Option<i64>,
    pub commit: Option<String>,
    pub tests: Option<(i64, i64)>,
    pub detail: Option<String>,
    pub stop: bool,
}

pub fn finish(store: &Store, id: i64, req: &FinishReq, now: i64) -> Result<HeadlessRun> {
    ensure!(
        matches!(req.status.as_str(), "done" | "failed" | "abandoned"),
        "unknown run status '{}'; use done, failed or abandoned",
        req.status
    );
    if let Some(reason) = &req.reason {
        ensure!(
            REASONS.contains(&reason.as_str()),
            "unknown run reason '{reason}'; use one of: {}",
            REASONS.join(", ")
        );
    }

    let tx = store.conn().unchecked_transaction()?;
    let changed = store.finish_run(
        id,
        &RunFinish {
            status: req.status.clone(),
            reason: req.reason.clone(),
            exit_code: req.exit_code,
            commit_sha: req.commit.clone(),
            tests_before: req.tests.map(|(before, _)| before),
            tests_after: req.tests.map(|(_, after)| after),
            detail: req.detail.as_deref().map(|s| tail_chars(s, MAX_DETAIL)),
        },
        now,
    )?;
    let run = load_run(store, id)?;
    if !changed {
        bail!("run:{id} is already {}", run.status);
    }
    let (kind, text) = outcome(&run, req);
    let mut message = MessageRow {
        ts_ms: now,
        from: RUN_ACTOR.into(),
        to: run.parent.clone(),
        kind: kind.into(),
        task: run.task.clone(),
        text,
        status: "recorded".into(),
        ..Default::default()
    };
    store.add_run_message(&message, id)?;
    if req.stop {
        let party = run_party(id);
        let title = run_title(&run);
        let title = if title.is_empty() { &party } else { &title };
        let reason = with_reason(&party, run.reason.as_deref(), ", ", "");
        let hint = retake_hint(id);
        message.to = "user".into();
        message.kind = "BLOCKED".into();
        message.status = "inbox".into();
        message.text = format!("STOP: {title} - all models failed (last {reason}). Retake: {hint}");
        let body = format_message(
            RUN_ACTOR,
            "BLOCKED",
            run.task.as_deref(),
            &message.text,
            true,
        );
        store.add_run_message(&message, id)?;
        store.open_inbox(Some(&party), "message", Some("BLOCKED"), &body, now)?;
    }
    tx.commit()?;
    Ok(run)
}

fn run_title(run: &HeadlessRun) -> String {
    run.title
        .clone()
        .or_else(|| run.task.as_ref().map(|task| format!("Task {task}")))
        .unwrap_or_default()
}

fn model_label(run: &HeadlessRun) -> String {
    match &run.model {
        Some(model) => format!("{}/{model}", run.tool),
        None => run.tool.clone(),
    }
}

fn short_commit(commit: &str) -> &str {
    commit
        .char_indices()
        .nth(7)
        .map_or(commit, |(index, _)| &commit[..index])
}

pub(crate) fn retake_hint(id: i64) -> String {
    format!("scripts/agm-run.sh retake {id}")
}

fn with_reason(label: &str, reason: Option<&str>, prefix: &str, suffix: &str) -> String {
    match reason {
        Some(reason) => format!("{label}{prefix}{reason}{suffix}"),
        None => label.into(),
    }
}

pub fn outcome(run: &HeadlessRun, req: &FinishReq) -> (&'static str, String) {
    let mut label = run_party(run.id);
    let title = run_title(run);
    if !title.is_empty() {
        let _ = write!(label, " {title}");
    }
    if req.status == "done" {
        match &req.commit {
            Some(commit) => {
                let _ = write!(label, " committed {}", short_commit(commit));
            }
            None => label.push_str(" done"),
        }
        if let Some((before, after)) = req.tests {
            let _ = write!(label, " · tests {before}→{after}");
        }
        let _ = write!(label, " · {}", model_label(run));
        return ("REPORT", label);
    }

    let status = with_reason(&req.status, req.reason.as_deref(), " (", ")");
    let label_limit = MAX_ERROR.saturating_sub(status.chars().count() + 1);
    let mut text: String = label.chars().take(label_limit).collect();
    let _ = write!(text, " {status}");
    if let Some(detail) = &req.detail {
        let budget = MAX_ERROR.saturating_sub(text.chars().count() + 2);
        let detail = tail(detail, 15, budget);
        if !detail.is_empty() {
            let _ = write!(text, ": {detail}");
        }
    }
    ("ERROR", text)
}

pub fn tail(text: &str, max_lines: usize, max_chars: usize) -> String {
    if max_lines == 0 || max_chars == 0 {
        return String::new();
    }
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    let start = text
        .rmatch_indices('\n')
        .nth(max_lines - 1)
        .map_or(0, |(index, _)| index + 1);
    tail_chars(&text[start..], max_chars)
}

pub fn asked(store: &Store, id: i64) -> Result<bool> {
    let party = run_party(id);
    Ok(store.messages_for_run(id)?.iter().any(|message| {
        message.from == party
            && matches!(canonical_kind(&message.kind), Some("QUESTION" | "BLOCKED"))
    }))
}

pub fn cancel_batch(store: &Store, batch: &str, now: i64) -> Result<()> {
    store.set_setting(&format!("run_cancel:{batch}"), &now.to_string())
}

pub fn batch_cancelled(store: &Store, batch: &str) -> Result<bool> {
    Ok(store.setting(&format!("run_cancel:{batch}"))?.is_some())
}

pub fn ls_text(runs: &[HeadlessRun], now: i64) -> String {
    if runs.is_empty() {
        return "(no runs)".into();
    }
    let mut out = String::new();
    for run in runs {
        let age = now.saturating_sub(run.started_ms);
        let status = if run.status == "running" && age > STALE_AFTER_MS {
            "running (stale?)".into()
        } else if let Some(commit) = &run.commit_sha {
            format!("{} {}", run.status, short_commit(commit))
        } else {
            with_reason(&run.status, run.reason.as_deref(), " (", ")")
        };
        let _ = writeln!(
            out,
            "run:{} · {status} · {} · {} · {}",
            run.id,
            model_label(run),
            format_age_s(age / 1000),
            run_title(run),
        );
    }
    out
}

pub fn show_text(store: &Store, id: i64, now: i64) -> Result<String> {
    let run = load_run(store, id)?;
    let mut out = ls_text(std::slice::from_ref(&run), now);
    let _ = writeln!(out, "Parent: {}\nWorktree: {}", run.parent, run.worktree);
    for (label, value) in [
        ("Plan", run.plan.as_deref()),
        ("Task", run.task.as_deref()),
        ("Batch", run.batch.as_deref()),
        ("Log", run.log_path.as_deref()),
        ("Commit", run.commit_sha.as_deref()),
        ("Reason", run.reason.as_deref()),
    ] {
        if let Some(value) = value {
            let _ = writeln!(out, "{label}: {value}");
        }
    }
    if let Some(code) = run.exit_code {
        let _ = writeln!(out, "Exit code: {code}");
    }
    if let (Some(before), Some(after)) = (run.tests_before, run.tests_after) {
        let _ = writeln!(out, "Tests: {before}→{after}");
    }
    if let Some(mut previous) = run.retake_of {
        let _ = write!(out, "Retake of: run:{previous}");
        let mut current = id;
        while previous < current {
            let Some(ancestor) = store.run(previous)?.and_then(|run| run.retake_of) else {
                break;
            };
            let _ = write!(out, " → run:{ancestor}");
            current = previous;
            previous = ancestor;
        }
        out.push('\n');
    }
    let _ = writeln!(out, "\nPrompt:\n{}\n\nMessages:", run.prompt);
    for message in store.messages_for_run(id)? {
        let _ = writeln!(
            out,
            "{} → {} {}  {}",
            message.from,
            message.to,
            kind_to_english(&message.kind),
            message.text
        );
    }
    if let Some(detail) = &run.detail {
        let _ = writeln!(out, "\nDetail:\n{detail}");
    }
    let _ = writeln!(out, "\nRetake: {}", retake_hint(id));
    Ok(out)
}
