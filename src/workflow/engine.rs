use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::config::Config;
use crate::git::Git;
use crate::store::{Store, TaskRun};

use super::{FINAL_STATES, Tier, gate_preflight, parse_task_file, split_gate, valid_task_id};

pub struct SubmitReq {
    pub task_id: String,
    pub repo_cwd: String,
    pub task_file: Option<String>,
    pub gate: Option<String>,
    pub tier: Option<String>,
    pub manager: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub review_template: Option<String>,
    pub docs_template: Option<String>,
}

pub fn submit(
    store: &Store,
    cfg: &Config,
    git: &dyn Git,
    req: &SubmitReq,
    actor: &str,
    now: i64,
) -> Result<TaskRun> {
    ensure!(
        valid_task_id(&req.task_id),
        "invalid task_id: {}",
        req.task_id
    );
    let repo = Path::new(&req.repo_cwd);
    ensure!(
        repo.is_absolute() && repo.is_dir(),
        "repo_cwd must be an absolute directory: {}",
        req.repo_cwd
    );
    let file = req
        .task_file
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            repo.join(".agents/tasks")
                .join(format!("{}.md", req.task_id))
        });
    let task_file = if req.task_file.is_some() || file.try_exists()? {
        Some(std::path::absolute(&file)?)
    } else {
        None
    };
    let meta = match &task_file {
        Some(path) => parse_task_file(
            &std::fs::read_to_string(path)
                .with_context(|| format!("read task file {}", path.display()))?,
        ),
        None => Default::default(),
    };
    let tier = req
        .tier
        .as_deref()
        .or(meta.tier.as_deref())
        .unwrap_or("fast");
    let tier = Tier::parse(tier).with_context(|| format!("unknown tier: {tier}"))?;
    let gate = req
        .gate
        .as_deref()
        .or(meta.gate.as_deref())
        .or(meta.verify.as_deref())
        .unwrap_or(&cfg.workflow.default_gate);
    ensure!(!split_gate(gate).is_empty(), "no gate command");
    gate_preflight(gate)?;
    let base_sha = git.rev_parse(&req.repo_cwd, req.base.as_deref().unwrap_or("HEAD"))?;
    let worktree = if let Some(path) = &req.worktree {
        PathBuf::from(path)
    } else {
        let root = if cfg.workflow.worktree_root.is_empty() {
            let name = repo.file_name().context("repo_cwd has no directory name")?;
            let mut name = name.to_os_string();
            name.push(".wt");
            repo.parent().context("repo_cwd has no parent")?.join(name)
        } else {
            PathBuf::from(&cfg.workflow.worktree_root)
        };
        root.join(&req.task_id)
    };
    ensure!(worktree.is_absolute(), "worktree must be absolute");
    let row = TaskRun {
        task_id: req.task_id.clone(),
        repo_cwd: req.repo_cwd.clone(),
        task_file: task_file.map(|p| p.to_string_lossy().into_owned()),
        worktree_path: worktree.to_string_lossy().into_owned(),
        branch: req
            .branch
            .clone()
            .unwrap_or_else(|| format!("feat/{}", req.task_id)),
        base_sha,
        tier: tier.as_str().into(),
        state: "queued".into(),
        manager: req.manager.clone(),
        gate_cmd: gate.into(),
        review_tpl: Some(
            req.review_template
                .as_ref()
                .unwrap_or(&cfg.workflow.reviewer_template)
                .clone(),
        )
        .filter(|s| !s.is_empty()),
        docs_tpl: Some(
            req.docs_template
                .as_ref()
                .unwrap_or(&cfg.workflow.docs_template)
                .clone(),
        )
        .filter(|s| !s.is_empty()),
        stage_ms: now,
        created_ms: now,
        updated_ms: now,
        ..Default::default()
    };
    // Keep replacement and its audit records atomic, including concurrent submissions.
    let tx = store.conn().unchecked_transaction()?;
    if let Some(existing) = store.task_run(&req.task_id)? {
        if !FINAL_STATES.contains(&existing.state.as_str()) {
            bail!(
                "{} is already in the workflow (state {})",
                req.task_id,
                existing.state
            );
        }
        store.delete_task_run(&req.task_id)?;
        store.log_action(
            actor,
            "workflow_resubmit",
            &req.task_id,
            &existing.state,
            true,
            now,
        )?;
    }
    store.insert_task_run(&row)?;
    store.log_action(actor, "workflow_submit", &req.task_id, "queued", true, now)?;
    tx.commit()?;
    Ok(row)
}

pub fn list(store: &Store, active_only: bool) -> Result<Vec<TaskRun>> {
    store.task_runs(active_only)
}

pub fn resume(store: &Store, task_id: &str, actor: &str, now: i64) -> Result<TaskRun> {
    let mut row = get_run(store, task_id)?;
    ensure!(
        matches!(row.state.as_str(), "paused" | "needs_attention"),
        "{task_id} cannot resume from state {}",
        row.state
    );
    let expected = row.state.clone();
    row.state = row.paused_from.take().unwrap_or_else(|| "queued".into());
    if row.state == "queued" {
        row.tier_failures = 0;
    }
    row.stage_ms = now;
    row.updated_ms = now;
    if store.cas_task_run(&row, &expected)? {
        store.log_action(actor, "workflow_resume", task_id, &row.state, true, now)?;
        Ok(row)
    } else {
        get_run(store, task_id)
    }
}

pub fn cancel(store: &Store, task_id: &str, actor: &str, now: i64) -> Result<TaskRun> {
    let mut row = get_run(store, task_id)?;
    ensure!(
        !FINAL_STATES.contains(&row.state.as_str()),
        "{task_id} cannot cancel from state {}",
        row.state
    );
    let expected = row.state.clone();
    row.state = "cancelled".into();
    row.stage_ms = now;
    row.updated_ms = now;
    if store.cas_task_run(&row, &expected)? {
        store.log_action(actor, "workflow_cancel", task_id, &expected, true, now)?;
        Ok(row)
    } else {
        get_run(store, task_id)
    }
}

fn get_run(store: &Store, task_id: &str) -> Result<TaskRun> {
    store
        .task_run(task_id)?
        .with_context(|| format!("unknown workflow task {task_id}"))
}
