use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::branches::validate_entry;
use crate::config::Config;
use crate::git::Git;
use crate::store::Store;
use crate::workflow::gate::{
    GateExec, GateJob, GateOutcome, Side, commit_prefix_violations,
    lint_bypass_violations_with_files,
};
use crate::workflow::meta::{GateShell, split_gate};
use crate::workflow::receipt::{LaneReceipt, config_hash_at};

pub struct GateRunReq {
    pub caller_terminal: Option<String>,
    pub worktree: String,
    pub base: String,
    pub gates: String,
    pub shell: Option<String>,
    pub entry: Option<String>,
    pub task: Option<String>,
}

#[derive(Serialize)]
pub struct GateRunReport {
    pub ok: bool,
    pub entry: Option<String>,
    pub head_sha: String,
    pub base_sha: String,
    pub guard_ok: bool,
    pub violations: Vec<String>,
    pub gate_exit: i32,
    pub output: String,
    pub receipt_saved: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct GatePrecondition(String);

pub fn run_gate(
    store: &Store,
    cfg: &Config,
    git: &dyn Git,
    exec: &dyn GateExec,
    req: &GateRunReq,
    now: i64,
) -> Result<GateRunReport> {
    let caller_terminal = req.caller_terminal.as_deref();
    if let Some(terminal) = caller_terminal
        && let Some(row) = store.terminal(terminal)?
        && row.role.as_deref() == Some("worker")
    {
        return Err(GatePrecondition(
            "worker terminals may not run agm gate run; report to BOT-CEO with agm send".into(),
        )
        .into());
    }
    if let Some(entry) = &req.entry {
        validate_entry(entry).map_err(|_| {
            GatePrecondition(format!("invalid entry {entry:?}, expected repo/slug"))
        })?;
    }
    if split_gate(&req.gates).is_empty() {
        return Err(GatePrecondition("--gates must contain a command".into()).into());
    }
    let wt = &req.worktree;
    let base_sha = git.rev_parse(wt, &req.base).with_context(|| {
        GatePrecondition(format!(
            "--base {:?} does not resolve to a commit",
            req.base
        ))
    })?;
    if !git.is_clean(wt)? {
        return Err(GatePrecondition("worktree is dirty".into()).into());
    }
    let head_sha = git.head(wt)?;
    if !git.is_ancestor(wt, &base_sha, &head_sha)? {
        return Err(GatePrecondition("--base must be an ancestor of HEAD".into()).into());
    }
    let shell = req.shell.as_deref().unwrap_or(&cfg.workflow.gate_shell);
    let shell = GateShell::parse(shell)
        .ok_or_else(|| GatePrecondition(format!("unknown gate shell {shell:?}")))?;

    let mut violations = Vec::new();
    if cfg.workflow.block_lint_bypass {
        let diff = git.diff_since(wt, &base_sha)?;
        let mut file_error = None;
        violations = lint_bypass_violations_with_files(&diff, |side, path| {
            let rev = match side {
                Side::Base => &base_sha,
                Side::Head => &head_sha,
            };
            match git.file_at_rev(wt, rev, path) {
                Ok(text) => text,
                Err(err) => {
                    file_error.get_or_insert(err);
                    None
                }
            }
        });
        if let Some(err) = file_error {
            return Err(err);
        }
        if cfg.workflow.require_commit_prefix
            && let Some(task) = &req.task
        {
            violations.extend(commit_prefix_violations(
                task,
                &git.subjects_since(wt, &base_sha)?,
            ));
        }
    }
    let guard_ok = cfg.workflow.block_lint_bypass && violations.is_empty();
    // Capture the original config before a gate can change the repository.
    let config_hash = req
        .entry
        .as_ref()
        .map(|_| config_hash_at(git, wt, &head_sha))
        .transpose()?;
    let GateOutcome { ok, output } = if violations.is_empty() {
        let mut outcome = exec
            .start(GateJob {
                task_id: req.task.clone().unwrap_or_else(|| "lane".into()),
                cwd: wt.clone(),
                cmd: req.gates.clone(),
                shell,
                timeout: Duration::from_secs(cfg.workflow.gate_timeout_min.saturating_mul(60)),
            })
            .recv()
            .unwrap_or_else(|err| GateOutcome {
                ok: false,
                output: format!("gate runner disconnected: {err}"),
            });
        let same_head = matches!(git.head(wt), Ok(head) if head == head_sha);
        let clean = matches!(git.is_clean(wt), Ok(true));
        if !same_head || !clean {
            outcome.ok = false;
            outcome
                .output
                .push_str("\nHEAD moved or worktree dirty during gate");
        }
        outcome
    } else {
        GateOutcome {
            ok: false,
            output: format!("lint bypass blocked:\n{}", violations.join("\n")),
        }
    };
    let gate_exit = i32::from(!ok);

    let mut receipt_saved = false;
    if let Some((entry, config_hash)) = req.entry.as_ref().zip(config_hash) {
        let tx = store.conn().unchecked_transaction()?;
        store.save_lane_receipt(&LaneReceipt {
            entry: entry.clone(),
            task_id: req.task.clone(),
            worktree: wt.clone(),
            head_sha: head_sha.clone(),
            base_sha: base_sha.clone(),
            gate_cmd: req.gates.clone(),
            config_hash,
            guard_ok,
            gate_exit,
            finished_ms: now,
        })?;
        store.log_action(
            caller_terminal.unwrap_or("user"),
            "lane_gate",
            entry,
            &format!("entry={entry} head={head_sha} ok={ok}"),
            ok,
            now,
        )?;
        tx.commit()?;
        receipt_saved = true;
    }
    Ok(GateRunReport {
        ok,
        entry: req.entry.clone(),
        head_sha,
        base_sha,
        guard_ok,
        violations,
        gate_exit,
        output,
        receipt_saved,
    })
}
