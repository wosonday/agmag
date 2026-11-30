use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use anyhow::{Context, Result, bail, ensure};

use crate::actions::{self, Caller, SpawnReq};
use crate::config::Config;
use crate::git::Git;
use crate::hc::{Hc, terminal_row_from};
use crate::policy;
use crate::store::{Store, TaskRun};

use super::gate::{GateExec, GateOutcome};
use super::{FINAL_STATES, Tier, gate_preflight, parse_task_file, split_gate, valid_task_id};
use super::{WORKFLOW_ACTOR, docs_brief, reviewer_brief, stage_name, tail_chars, worker_brief};

pub struct Engine {
    _exec: Box<dyn GateExec>,
    pending: HashMap<String, Receiver<GateOutcome>>,
}

impl Engine {
    pub fn new(exec: Box<dyn GateExec>) -> Self {
        Self {
            _exec: exec,
            pending: HashMap::new(),
        }
    }

    pub fn tick(
        &mut self,
        store: &Store,
        cfg: &Config,
        hc: &dyn Hc,
        git: &dyn Git,
        now: i64,
    ) -> Result<()> {
        if !policy::enabled(store)? {
            return Ok(());
        }
        let runs = store.task_runs(true)?;
        self.pending.retain(|id, _| {
            runs.iter()
                .any(|r| &r.task_id == id && r.state == "gate_checking")
        });
        for mut run in runs {
            if let Err(err) = advance(store, cfg, hc, git, &mut run, now) {
                eprintln!("workflow {}: {err:#}", run.task_id);
                store.log_action(
                    WORKFLOW_ACTOR,
                    "workflow_error",
                    &run.task_id,
                    &format!("{err:#}"),
                    false,
                    now,
                )?;
            }
        }
        Ok(())
    }
}

fn advance(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    match run.state.as_str() {
        "queued" => {
            match git.current_branch(&run.worktree_path) {
                Ok(branch) if branch == run.branch => {}
                Ok(branch) => {
                    return needs_attention(
                        store,
                        hc,
                        run,
                        "queued",
                        &format!(
                            "worktree {} is on branch {branch}, expected {}",
                            run.worktree_path, run.branch
                        ),
                        now,
                    );
                }
                Err(_) if !Path::new(&run.worktree_path).try_exists()? => {
                    if let Err(err) = git.worktree_add(
                        &run.repo_cwd,
                        &run.worktree_path,
                        &run.branch,
                        &run.base_sha,
                    ) {
                        return needs_attention(store, hc, run, "queued", &format!("{err:#}"), now);
                    }
                }
                Err(err) => {
                    return needs_attention(store, hc, run, "queued", &format!("{err:#}"), now);
                }
            }
            if let Some(file) = &run.task_file {
                let dest = Path::new(&run.worktree_path)
                    .join(".agents/tasks")
                    .join(format!("{}.md", run.task_id));
                if !dest.try_exists()? {
                    std::fs::create_dir_all(dest.parent().context("task file has no parent")?)?;
                    std::fs::copy(file, dest)?;
                }
            }
            if let Some(address) = &run.terminal {
                retire(store, cfg, hc, address, now)?;
            }
            begin_spawn(store, cfg, hc, run, "worker", now)
        }
        "spawning" => attempt_spawn(store, cfg, hc, run, now),
        _ => Ok(()),
    }
}

fn begin_spawn(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    role: &str,
    now: i64,
) -> Result<()> {
    if run.spawn_seq >= 99 {
        let from = run.state.clone();
        return needs_attention(store, hc, run, &from, "too many spawns", now);
    }
    let expected = run.state.clone();
    let letter = match role {
        "worker" => 'w',
        "reviewer" => 'r',
        "docs" => 'd',
        _ => bail!("unknown spawn role: {role}"),
    };
    run.spawn_seq += 1;
    run.spawn_role = Some(role.into());
    run.spawn_name = Some(stage_name(&run.task_id, letter, run.spawn_seq));
    run.msg_seen_id = store.max_message_id()?;
    run.state = "spawning".into();
    run.stage_ms = now;
    run.updated_ms = now;
    if store.cas_task_run(run, &expected)? {
        attempt_spawn(store, cfg, hc, run, now)?;
    }
    Ok(())
}

fn spawn_stage(role: &str) -> Result<&'static str> {
    match role {
        "worker" => Ok("working"),
        "reviewer" => Ok("reviewing"),
        "docs" => Ok("docs_updating"),
        _ => bail!("unknown spawn role: {role}"),
    }
}

fn spawn_template<'a>(cfg: &'a Config, run: &'a TaskRun, role: &str) -> Result<&'a str> {
    match role {
        "worker" => match Tier::parse(&run.tier).context("unknown workflow tier")? {
            Tier::Fast => Ok(&cfg.workflow.fast_template),
            Tier::Mid => Ok(&cfg.workflow.mid_template),
            Tier::Strong => Ok(&cfg.workflow.strong_template),
        },
        "reviewer" => run
            .review_tpl
            .as_deref()
            .context("missing reviewer template"),
        "docs" => run.docs_tpl.as_deref().context("missing docs template"),
        _ => bail!("unknown spawn role: {role}"),
    }
}

fn attempt_spawn(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    let name = run.spawn_name.as_deref().context("missing spawn_name")?;
    let role = run.spawn_role.as_deref().context("missing spawn_role")?;
    let terminals = store.terminals(true)?;
    if let Some(t) = terminals.iter().find(|t| t.name.as_deref() == Some(name)) {
        return adopt(store, cfg, run, &t.address, now);
    }
    if role == "worker"
        && terminals
            .iter()
            .filter(|t| {
                t.role
                    .as_deref()
                    .is_some_and(|r| r.trim().eq_ignore_ascii_case("worker"))
            })
            .count()
            >= cfg.policy.max_workers as usize
    {
        return Ok(());
    }
    let Ok(terminals) = hc.ls(false) else {
        return Ok(());
    };
    if let Some(t) = terminals.iter().find(|t| t["name"].as_str() == Some(name)) {
        let mut row = terminal_row_from(t);
        ensure!(
            !row.address.is_empty(),
            "hc ls terminal missing address: {name}"
        );
        row.task.get_or_insert_with(|| run.task_id.clone());
        row.role.get_or_insert_with(|| role.into());
        store.upsert_terminal(&row)?;
        return adopt(store, cfg, run, &row.address, now);
    }
    let report_to = run.manager.as_deref().unwrap_or("user");
    let brief = match role {
        "worker" => worker_brief(run, report_to),
        "reviewer" => reviewer_brief(run, report_to),
        "docs" => docs_brief(run, report_to),
        _ => bail!("unknown spawn role: {role}"),
    };
    let req = SpawnReq {
        template: spawn_template(cfg, run, role)?.into(),
        task: run.task_id.clone(),
        role: role.into(),
        name: Some(name.into()),
        cwd: Some(run.worktree_path.clone()),
        text: vec![brief],
    };
    match actions::spawn(store, hc, cfg, &req, now) {
        Ok(address) => adopt(store, cfg, run, &address, now),
        Err(err) => match classify_spawn_error(&err) {
            SpawnError::Undelivered { address, detail } => {
                let stage = spawn_stage(role)?;
                if role == "worker" {
                    run.terminal = Some(address);
                } else {
                    run.stage_terminal = Some(address);
                }
                needs_attention(store, hc, run, stage, &detail, now)
            }
            SpawnError::Other(detail) => needs_attention(store, hc, run, "spawning", &detail, now),
        },
    }
}

#[derive(Debug, PartialEq)]
pub enum SpawnError {
    Undelivered { address: String, detail: String },
    Other(String),
}

pub fn classify_spawn_error(err: &anyhow::Error) -> SpawnError {
    match err.downcast_ref::<actions::BriefUndelivered>() {
        Some(e) => SpawnError::Undelivered {
            address: e.address.clone(),
            detail: e.detail.clone(),
        },
        None => SpawnError::Other(format!("{err:#}")),
    }
}

fn adopt(store: &Store, cfg: &Config, run: &mut TaskRun, address: &str, now: i64) -> Result<()> {
    let role = run
        .spawn_role
        .as_deref()
        .context("missing spawn_role")?
        .to_string();
    let template = spawn_template(cfg, run, &role)?.to_string();
    run.state = spawn_stage(&role)?.into();
    if role == "worker" {
        run.terminal = Some(address.into());
        run.brief_extra = None;
    } else {
        run.stage_terminal = Some(address.into());
    }
    run.spawn_role = None;
    run.spawn_name = None;
    run.stage_ms = now;
    run.updated_ms = now;
    if store.cas_task_run(run, "spawning")? {
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_spawn",
            &run.task_id,
            &format!("{role} {address} ({template}, tier {})", run.tier),
            true,
            now,
        )?;
    }
    Ok(())
}

fn retire(store: &Store, cfg: &Config, hc: &dyn Hc, address: &str, now: i64) -> Result<()> {
    if !cfg.workflow.retire_workers {
        return Ok(());
    }
    let Some(t) = store.terminal(address)? else {
        return Ok(());
    };
    if t.state != "live" || t.app.as_deref() != Some("opencode") {
        return Ok(());
    }
    match actions::kill(
        store,
        hc,
        &Caller::Agent(Some(WORKFLOW_ACTOR.into())),
        address,
        now,
    ) {
        Ok(()) => store.finish_terminal(address, None, now)?,
        Err(err) => store.log_action(
            WORKFLOW_ACTOR,
            "workflow_retire",
            address,
            &format!("{err:#}"),
            false,
            now,
        )?,
    }
    Ok(())
}

fn needs_attention(
    store: &Store,
    hc: &dyn Hc,
    run: &mut TaskRun,
    paused_from: &str,
    reason: &str,
    now: i64,
) -> Result<()> {
    let expected = run.state.clone();
    run.state = "needs_attention".into();
    run.paused_from = Some(paused_from.into());
    run.last_error = Some(tail_chars(reason, 2000));
    run.stage_ms = now;
    run.updated_ms = now;
    if !store.cas_task_run(run, &expected)? {
        return Ok(());
    }
    let text = format!(
        "workflow {} needs attention: {reason} — fix it, then run `agm workflow resume {}`",
        run.task_id, run.task_id
    );
    store.open_inbox(None, "workflow", Some("needs_attention"), &text, now)?;
    store.log_action(
        WORKFLOW_ACTOR,
        "workflow_attention",
        &run.task_id,
        reason,
        true,
        now,
    )?;
    if let Some(manager) = run.manager.as_deref().filter(|m| *m != "user") {
        actions::send(
            store,
            hc,
            WORKFLOW_ACTOR,
            manager,
            "LỖI",
            Some(&run.task_id),
            &text,
            now,
        )?;
    }
    Ok(())
}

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
