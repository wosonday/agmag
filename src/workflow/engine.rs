use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use crate::actions::{self, Caller, SpawnReq};
use crate::branches::{self, BranchUpdate};
use crate::config::Config;
use crate::git::Git;
use crate::hc::{Hc, HcFailure, terminal_row_from};
use crate::policy;
use crate::store::{Store, TaskRun};

use super::brief::{files_allowed_patterns, parse_brief, validate_brief};
use super::gate::{
    GateExec, GateJob, GateOutcome, Side, commit_prefix_violations,
    lint_bypass_violations_with_files, out_of_scope_paths,
};
use super::gate_feedback;
use super::receipt::AuditReceipt;
use super::{
    FINAL_STATES, GateShell, TaskMeta, Tier, gate_preflight_for, parse_task_file,
    resolve_shell_program, split_gate, valid_task_id,
};
use super::{WORKFLOW_ACTOR, docs_brief, reviewer_brief, stage_name, tail_chars, worker_brief};

const REVIEW_ROUND_LIMIT_REASON: &str = "review round limit reached";

pub struct Engine {
    exec: Box<dyn GateExec>,
    pending: HashMap<String, (Receiver<GateOutcome>, String, bool)>,
}

impl Engine {
    pub fn new(exec: Box<dyn GateExec>) -> Self {
        Self {
            exec,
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
        let runs = store.task_runs_for_tick()?;
        self.pending.retain(|id, _| {
            runs.iter()
                .any(|r| &r.task_id == id && r.state == "gate_checking")
        });
        for mut run in runs {
            let result = drain_retire(store, cfg, hc, &mut run, now).and_then(|()| {
                if run.state == "gate_checking" {
                    if let Some(outcome) = self.check_gate(cfg, git, &mut run)? {
                        apply_gate_outcome(store, cfg, hc, git, &mut run, outcome, now)?;
                    }
                    Ok(())
                } else {
                    advance(store, cfg, hc, git, &mut run, now)
                }
            });
            if let Err(err) = result {
                if let Some(busy) = err.downcast_ref::<actions::MachineBusy>() {
                    record_resource_wait(store, &run, busy, now)?;
                    continue;
                }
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

    fn check_gate(
        &mut self,
        cfg: &Config,
        git: &dyn Git,
        run: &mut TaskRun,
    ) -> Result<Option<(GateOutcome, bool)>> {
        if let Some((rx, head, guard_ok)) = self.pending.remove(&run.task_id) {
            match rx.try_recv() {
                Ok(outcome) => {
                    return checked_gate_outcome(git, run, &head, outcome)
                        .map(|outcome| Some((outcome, guard_ok)));
                }
                Err(TryRecvError::Empty) => {
                    self.pending
                        .insert(run.task_id.clone(), (rx, head, guard_ok));
                    return Ok(None);
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let head = git.head(&run.worktree_path)?;
        if !git.is_clean(&run.worktree_path)? {
            return Ok(Some((
                GateOutcome {
                    ok: false,
                    output: "worktree has uncommitted changes: commit your work".into(),
                },
                false,
            )));
        }
        let guard_ok = cfg.workflow.block_lint_bypass;
        let cwd = &run.worktree_path;
        let diff = if guard_ok || run.files_allowed.is_some() {
            git.diff_since(cwd, &run.base_sha)?
        } else {
            String::new()
        };
        if let Some(raw) = &run.files_allowed {
            let patterns = raw
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let outside = out_of_scope_paths(&diff, &patterns);
            if !outside.is_empty() {
                return Ok(Some((
                    GateOutcome {
                        ok: false,
                        output: format!("files outside files_allowed:\n{}", outside.join("\n")),
                    },
                    false,
                )));
            }
        }
        if guard_ok {
            let mut file_error = None;
            let mut violations = lint_bypass_violations_with_files(&diff, |side, path| {
                let rev = match side {
                    Side::Base => run.base_sha.as_str(),
                    Side::Head => "HEAD",
                };
                match git.file_at_rev(cwd, rev, path) {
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
            if cfg.workflow.require_commit_prefix {
                violations.extend(commit_prefix_violations(
                    &run.task_id,
                    &git.subjects_since(cwd, &run.base_sha)?,
                ));
            }
            if !violations.is_empty() {
                return Ok(Some((
                    GateOutcome {
                        ok: false,
                        output: format!("lint bypass blocked:\n{}", violations.join("\n")),
                    },
                    false,
                )));
            }
        }
        let rx = self.exec.start(GateJob {
            task_id: run.task_id.clone(),
            cwd: run.worktree_path.clone(),
            cmd: run.gate_cmd.clone(),
            shell: GateShell::parse(run.gate_shell.as_deref().unwrap_or(""))
                .context("unknown gate shell")?,
            timeout: Duration::from_secs(cfg.workflow.gate_timeout_min.saturating_mul(60)),
        });
        match rx.try_recv() {
            Ok(outcome) => checked_gate_outcome(git, run, &head, outcome)
                .map(|outcome| Some((outcome, guard_ok))),
            Err(TryRecvError::Empty) => {
                self.pending
                    .insert(run.task_id.clone(), (rx, head, guard_ok));
                Ok(None)
            }
            Err(TryRecvError::Disconnected) => Ok(None),
        }
    }
}

fn checked_gate_outcome(
    git: &dyn Git,
    run: &mut TaskRun,
    head: &str,
    outcome: GateOutcome,
) -> Result<GateOutcome> {
    if outcome.ok && git.head(&run.worktree_path)? != head {
        return Ok(GateOutcome {
            ok: false,
            output: "HEAD moved during gate: re-run the gate".into(),
        });
    }
    if outcome.ok {
        run.gate_sha = Some(head.into());
        run.head_sha = Some(head.into());
    }
    Ok(outcome)
}

fn record_resource_wait(
    store: &Store,
    run: &TaskRun,
    busy: &actions::MachineBusy,
    now: i64,
) -> Result<()> {
    // Use action history to keep an episode intact across daemon restarts.
    // A stage change, resume, or resubmission starts a fresh episode.
    store.conn().execute(
        "INSERT INTO actions (ts_ms, actor, kind, target, detail, ok)
         SELECT ?1, ?2, 'resource_wait', ?3, ?4, 0
         WHERE EXISTS (
             SELECT 1 FROM task_runs WHERE task_id = ?3 AND state = ?5 AND spawn_seq = ?6
         ) AND COALESCE((
             SELECT kind FROM actions WHERE target = ?3
               AND kind IN ('resource_wait', 'workflow_spawn', 'workflow_gate', 'workflow_review',
                            'workflow_pause', 'workflow_attention', 'workflow_resume',
                            'workflow_resume_extra_round',
                            'workflow_submit', 'workflow_resubmit', 'workflow_cancel')
             ORDER BY id DESC LIMIT 1
         ), '') <> 'resource_wait'",
        rusqlite::params![
            now,
            WORKFLOW_ACTOR,
            run.task_id,
            busy.to_string(),
            run.state,
            run.spawn_seq
        ],
    )?;
    Ok(())
}

fn workflow_spawn_health(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &TaskRun,
    now: i64,
) -> Result<actions::SpawnHealth> {
    actions::check_spawn_health(
        store,
        hc,
        cfg,
        &Caller::Agent(Some(WORKFLOW_ACTOR.into())),
        false,
        &run.task_id,
        now,
    )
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
            if run.terminal.is_some()
                && let Some(verdict) = run.brief_extra.clone()
                && is_queued_review_verdict(store, run, &verdict)?
                && deliver_worker_feedback(store, hc, run, &verdict, now, true)?
            {
                return Ok(());
            }
            let health = workflow_spawn_health(store, cfg, hc, run, now)?;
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
            if let Some(address) = &run.terminal
                && let Some(reason) = retire_for_replacement(store, cfg, hc, address, now)?
            {
                let reason = format!("old worker {address} unverified: {reason}");
                return needs_attention(store, hc, run, "queued", &reason, now);
            }
            begin_worker_spawn(store, cfg, hc, run, health, now)
        }
        "spawning" => attempt_spawn(store, cfg, hc, run, None, now),
        "working" | "reviewing" | "docs_updating" => advance_stage(store, cfg, hc, git, run, now),
        "paused" => maybe_auto_resume(store, cfg, run, now),
        _ => Ok(()),
    }
}

fn maybe_auto_resume(store: &Store, cfg: &Config, run: &mut TaskRun, now: i64) -> Result<()> {
    // Same normalisation as `WorkflowCfg::validate` (trimmed, ASCII case-insensitive).
    if !cfg
        .workflow
        .auto_resume
        .trim()
        .eq_ignore_ascii_case("answered")
    {
        return Ok(());
    }
    let Some(stage) = run.paused_from.clone() else {
        return Ok(());
    };
    if !matches!(stage.as_str(), "working" | "reviewing" | "docs_updating") {
        return Ok(());
    }
    let address = if stage == "working" {
        run.terminal.clone()
    } else {
        run.stage_terminal.clone()
    };
    let Some(address) = address else {
        return Ok(());
    };
    let Some(terminal) = store.terminal(&address)? else {
        return Ok(());
    };
    if terminal.state != "live" || terminal.status.as_deref() == Some("blocked") {
        return Ok(());
    }
    let mut senders = vec![address];
    if let Some(name) = terminal.name {
        senders.push(name);
    }
    if !store.answered_since(&senders, run.msg_seen_id, run.stage_ms)? {
        return Ok(());
    }
    run.state = stage;
    run.paused_from = None;
    run.stage_ms = now;
    run.updated_ms = now;
    if store.cas_task_run(run, "paused")? {
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_resume",
            &run.task_id,
            &format!("{} (auto: answered)", run.state),
            true,
            now,
        )?;
    }
    Ok(())
}

fn advance_stage(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    let stage = run.state.clone();
    let (role, address) = match stage.as_str() {
        "working" => ("worker", &run.terminal),
        "reviewing" => ("reviewer", &run.stage_terminal),
        _ => ("docs", &run.stage_terminal),
    };
    let mut senders = Vec::new();
    let mut terminal = None;
    if let Some(address) = address {
        senders.push(address.clone());
        terminal = store.terminal(address)?;
        if let Some(name) = terminal.as_ref().and_then(|t| t.name.as_ref()) {
            senders.push(name.clone());
        }
    }
    let seen = run.msg_seen_id;
    for message in store.messages_from_since(&senders, seen)? {
        run.msg_seen_id = message.id;
        match (
            stage.as_str(),
            actions::canonical_kind(&message.kind).unwrap_or(""),
        ) {
            (_, "QUESTION" | "BLOCKED") => {
                return pause(store, run, &format!("{role} asked: {}", message.text), now);
            }
            ("working", "REPORT" | "PASS" | "ERROR") => {
                return worker_to_gate(store, run, now);
            }
            ("reviewing", "PASS") => return review_pass(store, cfg, hc, git, run, now),
            ("reviewing", "FAIL") => {
                return review_fail(store, cfg, hc, run, &message.text, now);
            }
            ("docs_updating", "REPORT" | "PASS") => {
                return finalize_ready(store, cfg, hc, git, run, now);
            }
            _ => {}
        }
    }
    if terminal.as_ref().is_none_or(|t| t.state != "live") {
        return match stage.as_str() {
            "working" => worker_to_gate(store, run, now),
            "reviewing" if run.spawn_seq >= 99 => {
                needs_attention(store, hc, run, &stage, "too many spawns", now)
            }
            "reviewing" => {
                prepare_spawn(store, run, "reviewer")?;
                needs_attention(
                    store,
                    hc,
                    run,
                    "spawning",
                    "reviewer exited without verdict",
                    now,
                )
            }
            _ => finalize_ready(store, cfg, hc, git, run, now),
        };
    }
    if terminal.as_ref().and_then(|t| t.status.as_deref()) == Some("blocked") {
        return pause(store, run, &format!("{role} is blocked"), now);
    }
    let elapsed_ms = u64::try_from(now.saturating_sub(run.stage_ms)).unwrap_or_default();
    let timeout_min = cfg.workflow.stage_timeout_min;
    if elapsed_ms > timeout_min.saturating_mul(60_000) {
        return needs_attention(
            store,
            hc,
            run,
            &stage,
            &format!("no report within {timeout_min} min"),
            now,
        );
    }
    if run.msg_seen_id != seen {
        run.updated_ms = now;
        store.cas_task_run(run, &stage)?;
    }
    Ok(())
}

fn worker_to_gate(store: &Store, run: &mut TaskRun, now: i64) -> Result<()> {
    run.state = "gate_checking".into();
    save_stage(store, run, "working", now)?;
    Ok(())
}

fn pause(store: &Store, run: &mut TaskRun, reason: &str, now: i64) -> Result<()> {
    let stage = std::mem::replace(&mut run.state, "paused".into());
    run.paused_from = Some(stage.clone());
    run.last_error = Some(tail_chars(reason, 2000));
    if save_stage(store, run, &stage, now)? {
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_pause",
            &run.task_id,
            reason,
            true,
            now,
        )?;
    }
    Ok(())
}

fn save_stage(store: &Store, run: &mut TaskRun, expected: &str, now: i64) -> Result<bool> {
    run.stage_ms = now;
    run.updated_ms = now;
    store.cas_task_run(run, expected)
}

/// Changes outside `.agents/` or an unverifiable HEAD require a fresh gate run.
fn head_moved(git: &dyn Git, run: &TaskRun) -> bool {
    let Some(gated) = run.gate_sha.as_deref().or(run.head_sha.as_deref()) else {
        return true;
    };
    let Ok(head) = git.head(&run.worktree_path) else {
        return true;
    };
    !gate_covers_head(git, &run.worktree_path, gated, &head)
}

fn gate_covers_head(git: &dyn Git, cwd: &str, gated: &str, head: &str) -> bool {
    head == gated
        || (git
            .changed_outside_agents(cwd, gated)
            .is_ok_and(|files| files.is_empty())
            && git.head(cwd).is_ok_and(|current| current == head))
}

fn review_pass(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    if let Some(head) = &run.head_sha {
        let task_id = &run.task_id;
        let round = run.review_rounds + 1;
        run.review_ref = Some(format!(".agents/reviews/{task_id}-{round}.md@{head}"));
    }
    if run.docs_tpl.is_none() {
        return finalize_ready(store, cfg, hc, git, run, now);
    }
    if head_moved(git, run) {
        return regate_review(store, cfg, hc, run, now);
    }
    if run.spawn_seq >= 99 {
        mark_attention(run, "reviewing", "too many spawns");
    } else {
        prepare_spawn(store, run, "docs")?;
        run.state = "spawning".into();
    }
    run.retire_pending = run.stage_terminal.clone();
    if save_stage(store, run, "reviewing", now)? {
        drain_retire(store, cfg, hc, run, now)?;
        if run.state == "spawning" {
            attempt_spawn(store, cfg, hc, run, None, now)?;
        } else {
            publish_attention(store, hc, run, "too many spawns", now)?;
        }
    }
    Ok(())
}

fn regate_review(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    run.state = "gate_checking".into();
    run.retire_pending = run.stage_terminal.clone();
    if save_stage(store, run, "reviewing", now)? {
        drain_retire(store, cfg, hc, run, now)?;
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_review",
            &run.task_id,
            "HEAD moved after gate",
            true,
            now,
        )?;
    }
    Ok(())
}

fn review_fail(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    verdict: &str,
    now: i64,
) -> Result<()> {
    run.review_rounds += 1;
    let cap = i64::from(cfg.workflow.max_review_rounds) + run.review_cap_extra;
    let capped = run.review_rounds >= cap;
    run.brief_extra = Some(verdict.into());
    if capped {
        mark_attention(run, "queued", REVIEW_ROUND_LIMIT_REASON);
    } else {
        run.state = "queued".into();
    }
    run.retire_pending = run.stage_terminal.clone();
    if !save_stage(store, run, "reviewing", now)? {
        return Ok(());
    }
    drain_retire(store, cfg, hc, run, now)?;
    if capped {
        return publish_attention(store, hc, run, REVIEW_ROUND_LIMIT_REASON, now);
    }
    deliver_worker_feedback(store, hc, run, verdict, now, false)?;
    Ok(())
}

fn regate_docs(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    run.docs_done = true;
    run.state = "gate_checking".into();
    run.retire_pending = run.stage_terminal.clone();
    if save_stage(store, run, "docs_updating", now)? {
        drain_retire(store, cfg, hc, run, now)?;
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_docs",
            &run.task_id,
            "HEAD moved after docs: re-running gate",
            true,
            now,
        )?;
    }
    Ok(())
}

fn finalize_ready(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    let stage = run.state.clone();
    let dirty = !git.is_clean(&run.worktree_path)?;
    let head = git.head(&run.worktree_path).ok().filter(|head| {
        run.gate_sha
            .as_deref()
            .is_some_and(|gated| gate_covers_head(git, &run.worktree_path, gated, head))
    });
    let Some(head) = head else {
        return if stage == "reviewing" {
            regate_review(store, cfg, hc, run, now)
        } else {
            regate_docs(store, cfg, hc, run, now)
        };
    };
    let reason = format!("uncommitted changes after {stage}");
    if dirty {
        mark_attention(run, "gate_checking", &reason);
    } else {
        run.head_sha = Some(head);
        run.state = "ready".into();
    }
    run.retire_pending = run.stage_terminal.clone();
    if save_stage(store, run, &stage, now)? {
        drain_retire(store, cfg, hc, run, now)?;
        if dirty {
            publish_attention(store, hc, run, &reason, now)?;
        } else {
            publish_ready(store, cfg, hc, git, run, now)?;
        }
    }
    Ok(())
}

fn drain_retire(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    now: i64,
) -> Result<()> {
    let Some(address) = run.retire_pending.as_deref() else {
        return Ok(());
    };
    let interactive = store.terminal(address)?.is_some_and(|t| {
        t.address == address && t.state == "live" && t.app.as_deref() != Some("opencode")
    });
    // `retire_workers = false` keeps stage terminals on purpose: nothing to retire, nothing to ask.
    let manual = if interactive {
        cfg.workflow.retire_workers.then(|| {
            format!(
                "workflow {}: retire terminal {address} manually",
                run.task_id
            )
        })
    } else {
        // A failed automatic retirement is already in the action log; the inbox keeps the intent
        // once the field is cleared, so a live reviewer is never silently forgotten.
        retire(store, cfg, hc, address, now)?.map(|_| {
            format!(
                "workflow {}: automatic retirement of terminal {address} failed; retire it manually",
                run.task_id
            )
        })
    };
    if let Some(text) = manual {
        // The inbox deduplicates open items with the same source, terminal and text.
        store.open_inbox(None, "workflow", Some("retire_manual"), &text, now)?;
    }
    ensure!(
        store.clear_retire_pending(&run.task_id, &run.state, address)?,
        "workflow state or retirement changed while retiring {address}"
    );
    run.retire_pending = None;
    Ok(())
}

fn apply_gate_outcome(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &mut TaskRun,
    (outcome, guard_ok): (GateOutcome, bool),
    now: i64,
) -> Result<()> {
    run.attempt += 1;
    let mut attention = None;
    let mut escalation = None;
    let mut feedback = None;
    let first_line = outcome.output.lines().next().unwrap_or("");
    let post_docs_failure = (run.docs_done && !outcome.ok)
        .then(|| format!("gate failed after docs stage: {first_line}"));
    let clean_pass = outcome.ok && git.is_clean(&run.worktree_path)?;
    let detail = if outcome.ok {
        run.last_error = None;
        let role = match (run.docs_done, run.review_tpl.is_some()) {
            (true, _) => None,
            (false, true) => Some("reviewer"),
            (false, false) => run.docs_tpl.as_ref().map(|_| "docs"),
        };
        if !run.docs_done {
            run.tier_failures = 0;
        }
        if !clean_pass {
            attention = Some(("gate_checking", "uncommitted changes after gate"));
        } else if let Some(role) = role {
            if run.spawn_seq < 99 {
                prepare_spawn(store, run, role)?;
                run.state = "spawning".into();
            } else {
                attention = Some(("gate_checking", "too many spawns"));
            }
        } else {
            run.state = "ready".into();
        }
        format!("pass attempt {}", run.attempt)
    } else {
        let error = tail_chars(&outcome.output, 2000);
        if let Some(reason) = &post_docs_failure {
            mark_attention(run, "gate_checking", reason);
        } else {
            run.tier_failures += 1;
            if run.tier_failures >= 2 {
                let tier = Tier::parse(&run.tier).context("unknown workflow tier")?;
                if let Some(next) = tier.next() {
                    escalation = Some(format!("{} → {}", tier.as_str(), next.as_str()));
                    run.tier = next.as_str().into();
                    run.tier_failures = 0;
                    run.state = "queued".into();
                } else {
                    attention = Some(("queued", "gate failed twice at strong"));
                }
            } else {
                feedback = Some(gate_feedback(run.attempt, &run.tier, &run.gate_cmd, &error));
                run.state = "queued".into();
            }
            run.brief_extra = Some(error.clone());
        }
        run.last_error = Some(error);
        format!("fail attempt {}: {first_line}", run.attempt)
    };
    if let Some((paused_from, reason)) = attention {
        mark_attention(run, paused_from, reason);
    }
    let receipt = if clean_pass {
        let head = run
            .head_sha
            .as_deref()
            .context("passing gate has no head")?;
        Some(AuditReceipt {
            task_id: run.task_id.clone(),
            head_sha: head.into(),
            base_sha: run.base_sha.clone(),
            config_hash: super::receipt::config_hash_at(git, &run.worktree_path, head)?,
            guard_ok,
            gate_exit: 0,
            finished_ms: now,
        })
    } else {
        None
    };
    let tx = rusqlite::Transaction::new_unchecked(
        store.conn(),
        rusqlite::TransactionBehavior::Immediate,
    )?;
    if !save_stage(store, run, "gate_checking", now)? {
        return Ok(());
    }
    if let Some(receipt) = &receipt {
        store.save_audit_receipt(receipt)?;
    }
    store.log_action(
        WORKFLOW_ACTOR,
        "workflow_gate",
        &run.task_id,
        &detail,
        outcome.ok,
        now,
    )?;
    if let Some(detail) = &escalation {
        store.log_action(
            WORKFLOW_ACTOR,
            "workflow_escalate",
            &run.task_id,
            detail,
            true,
            now,
        )?;
    }
    tx.commit()?;
    if let Some(receipt) = receipt {
        report_receipt_export(
            run,
            receipt.export(Path::new(&run.repo_cwd), &receipt.head_sha),
        );
    }
    if let Some(reason) = attention
        .map(|(_, reason)| reason)
        .or(post_docs_failure.as_deref())
    {
        publish_attention(store, hc, run, reason, now)?;
    } else if let Some(detail) = escalation {
        notify_manager(store, hc, run, "ERROR", &detail, now)?;
    } else if let Some(feedback) = feedback {
        deliver_worker_feedback(store, hc, run, &feedback, now, false)?;
    } else if run.state == "spawning" {
        attempt_spawn(store, cfg, hc, run, None, now)?;
    } else if run.state == "ready" {
        publish_ready(store, cfg, hc, git, run, now)?;
    }
    Ok(())
}

fn publish_ready(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    git: &dyn Git,
    run: &TaskRun,
    now: i64,
) -> Result<()> {
    if let Some(address) = &run.terminal {
        retire(store, cfg, hc, address, now)?;
    }
    let head = run
        .head_sha
        .as_deref()
        .context("ready workflow has no head")?;
    if let Some(gated) = run.gate_sha.as_deref()
        && gated != head
    {
        let export = store.audit_receipt(&run.task_id).and_then(|receipt| {
            let receipt = receipt.context("missing gate receipt")?;
            ensure!(receipt.head_sha == gated, "gate receipt SHA changed");
            receipt.export(Path::new(&run.repo_cwd), head)
        });
        report_receipt_export(run, export);
    }
    let short_head: String = head.chars().take(12).collect();
    let text = format!(
        "workflow {} ready: branch {} head {short_head} worktree {}",
        run.task_id, run.branch, run.worktree_path
    );
    store.open_inbox(None, "workflow", Some("ready"), &text, now)?;
    store.log_action(
        WORKFLOW_ACTOR,
        "workflow_ready",
        &run.task_id,
        &text,
        true,
        now,
    )?;
    if cfg.workflow.update_branches {
        branch_ready(store, cfg, git, run, head, now)?;
    }
    notify_manager(store, hc, run, "PASS", &text, now)
}

fn report_receipt_export(run: &TaskRun, export: Result<()>) {
    if let Err(err) = export {
        eprintln!(
            "workflow {}: warning: audit receipt export failed: {err:#}",
            run.task_id
        );
    }
}

/// Derive the BRANCHES.md entry from the checkout directory and task ID.
pub fn default_branch_entry(repo_cwd: &str, task_id: &str) -> String {
    let repo = Path::new(repo_cwd)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("repo");
    let slug: String = repo
        .bytes()
        .map(|byte| match byte.to_ascii_lowercase() {
            b @ (b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-') => char::from(b),
            _ => '-',
        })
        .collect();
    format!("{slug}/{task_id}")
}

fn branch_ready(
    store: &Store,
    cfg: &Config,
    git: &dyn Git,
    run: &TaskRun,
    head: &str,
    now: i64,
) -> Result<()> {
    let file = Path::new(&run.repo_cwd).join("BRANCHES.md");
    let entry = run
        .branch_entry
        .clone()
        .unwrap_or_else(|| default_branch_entry(&run.repo_cwd, &run.task_id));
    let result = (|| -> Result<()> {
        let review = run
            .review_ref
            .as_deref()
            .context("no review record (the run had no review stage)")?;
        ensure!(
            file.is_file(),
            "{} not found (agm never creates BRANCHES.md)",
            file.display()
        );
        branches::update(
            cfg,
            store,
            git,
            Some(WORKFLOW_ACTOR),
            &BranchUpdate {
                file: file.clone(),
                entry: entry.clone(),
                fields: vec![
                    ("status".into(), "ready".into()),
                    ("head".into(), head.into()),
                    ("review".into(), review.into()),
                ],
                worktree: Some(run.worktree_path.clone()),
            },
            Duration::from_secs(5),
            now,
        )?;
        Ok(())
    })();
    let detail = match result {
        Ok(()) => format!("{entry} ready"),
        Err(ref error) => format!("{error:#}"),
    };
    store.log_action(
        WORKFLOW_ACTOR,
        "workflow_branch",
        &run.task_id,
        &detail,
        result.is_ok(),
        now,
    )?;
    if result.is_err() {
        let review = run
            .review_ref
            .as_deref()
            .unwrap_or(".agents/reviews/<id>-<n>.md@<sha>");
        let text = format!(
            "workflow {} ready but BRANCHES.md was not updated: {detail} — run: \
             agm branch set {entry} status=ready head={head} review={review} --worktree \"{}\" --file \"{}\"",
            run.task_id,
            run.worktree_path,
            file.display(),
        );
        store.open_inbox(None, "workflow", Some("branch"), &text, now)?;
    }
    Ok(())
}

fn live_worker<'a>(store: &Store, run: &'a TaskRun) -> Result<Option<&'a str>> {
    let Some(address) = run.terminal.as_deref() else {
        return Ok(None);
    };
    Ok(store
        .terminal(address)?
        .is_some_and(|t| t.address == address && t.state == "live")
        .then_some(address))
}

fn is_queued_review_verdict(store: &Store, run: &TaskRun, verdict: &str) -> Result<bool> {
    if run.last_error.is_none() {
        return Ok(true);
    }
    // Gate failures also fill brief_extra. A resumed reviewer may have
    // retained an earlier error, so check the message that queued the run.
    Ok(store.conn().query_row(
        "SELECT EXISTS (
             SELECT 1 FROM messages WHERE id = ?1 AND kind IN ('FAIL', 'CHƯA ĐẠT') AND text = ?2
               AND (from_t = ?3 OR from_t = (SELECT name FROM terminals WHERE address = ?3))
         )",
        rusqlite::params![run.msg_seen_id, verdict, run.stage_terminal],
        |row| row.get(0),
    )?)
}

// Returns false when queued processing must still check whether replacement is safe.
fn deliver_worker_feedback(
    store: &Store,
    hc: &dyn Hc,
    run: &mut TaskRun,
    feedback: &str,
    now: i64,
    recovering: bool,
) -> Result<bool> {
    // Serialize feedback delivery with cancellation of the queued run.
    let tx = rusqlite::Transaction::new_unchecked(
        store.conn(),
        rusqlite::TransactionBehavior::Immediate,
    )?;
    if store.task_run(&run.task_id)?.as_ref() != Some(&*run) {
        return Ok(true);
    }
    let Some(address) = live_worker(store, run)? else {
        return Ok(false);
    };
    if recovering {
        match fresh_worker_is_gone(hc, address) {
            Ok(false) => {}
            Ok(true) => {
                store.finish_terminal(address, None, now)?;
                tx.commit()?;
                return Ok(false);
            }
            Err(reason) => {
                let reason = format!("old worker {address} unverified: {reason}");
                mark_attention(run, "queued", &reason);
                let saved = save_stage(store, run, "queued", now)?;
                tx.commit()?;
                if saved {
                    publish_attention(store, hc, run, &reason, now)?;
                }
                return Ok(true);
            }
        }
    }
    // Keep the queued fallback durable and retain replies that arrive during the send.
    let seen = store.max_message_id()?;
    let message = actions::send(
        store,
        hc,
        WORKFLOW_ACTOR,
        address,
        "FAIL",
        Some(&run.task_id),
        feedback,
        now,
    )?;
    let sent = message.status == "sent";
    if sent {
        run.state = "working".into();
        run.brief_extra = None;
        run.msg_seen_id = seen;
        save_stage(store, run, "queued", now)?;
    }
    tx.commit()?;
    Ok(sent)
}

fn begin_worker_spawn(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    health: actions::SpawnHealth,
    now: i64,
) -> Result<()> {
    if run.spawn_seq >= 99 {
        let from = run.state.clone();
        return needs_attention(store, hc, run, &from, "too many spawns", now);
    }
    let expected = run.state.clone();
    prepare_spawn(store, run, "worker")?;
    run.state = "spawning".into();
    if save_stage(store, run, &expected, now)? {
        attempt_spawn(store, cfg, hc, run, Some(health), now)?;
    }
    Ok(())
}

fn prepare_spawn(store: &Store, run: &mut TaskRun, role: &str) -> Result<()> {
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
    health: Option<actions::SpawnHealth>,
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
    let template = spawn_template(cfg, run, role)?;
    if let Some(reason) = policy::spawn_blocked_by_provider(store, cfg, template, now)? {
        return wait_for_provider(store, cfg, hc, run, &reason, now);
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
        account: None,
        template: template.into(),
        task: run.task_id.clone(),
        role: role.into(),
        name: Some(name.into()),
        cwd: Some(run.worktree_path.clone()),
        text: vec![brief],
    };
    let health = match health {
        Some(health) => health,
        None => workflow_spawn_health(store, cfg, hc, run, now)?,
    };
    match actions::spawn_checked(store, hc, cfg, &req, health, now) {
        Ok(result) => adopt(store, cfg, run, &result.address, now),
        // The shared precheck can see a quota update that arrived after the first check.
        Err(ref err) if let Some(blocked) = err.downcast_ref::<actions::ProviderBlocked>() => {
            wait_for_provider(store, cfg, hc, run, &blocked.0, now)
        }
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

fn wait_for_provider(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    run: &mut TaskRun,
    reason: &str,
    now: i64,
) -> Result<()> {
    let expired = policy::provider_wait_expired(cfg, run.provider_wait_ms, now);
    let reason_changed = run.last_error.as_deref() != Some(reason);
    if !expired && !reason_changed && run.provider_wait_ms.is_some() {
        return Ok(());
    }
    let tx = rusqlite::Transaction::new_unchecked(
        store.conn(),
        rusqlite::TransactionBehavior::Immediate,
    )?;
    if store.task_run(&run.task_id)?.as_ref() != Some(&*run) {
        return Ok(());
    }
    let attention = if expired {
        let max_min = cfg.policy.provider_wait_max_min;
        let reason = format!("provider blocked for more than {max_min} min: {reason}");
        mark_attention(run, "spawning", &reason);
        if save_stage(store, run, "spawning", now)? {
            Some(record_attention(store, run, &reason, now)?)
        } else {
            None
        }
    } else {
        run.provider_wait_ms.get_or_insert(now);
        if reason_changed {
            run.last_error = Some(reason.into());
            run.updated_ms = now;
        }
        if store.cas_task_run(run, "spawning")? && reason_changed {
            store.log_action(
                WORKFLOW_ACTOR,
                "workflow_wait",
                &run.task_id,
                reason,
                false,
                now,
            )?;
        }
        None
    };
    tx.commit()?;
    if let Some(text) = attention {
        notify_manager(store, hc, run, "ERROR", &text, now)?;
    }
    Ok(())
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
    if let Some(reason) = &run.last_error
        && store.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM actions
             WHERE kind = 'workflow_wait' AND target = ?1 AND detail = ?2 AND ts_ms = ?3)",
            rusqlite::params![run.task_id, reason, run.updated_ms],
            |row| row.get::<_, bool>(0),
        )?
    {
        run.last_error = None;
    }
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

/// `Some(reason)` when a live OpenCode terminal should have been retired and was not.
fn retire(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    address: &str,
    now: i64,
) -> Result<Option<String>> {
    if cfg.workflow.retire_workers
        && store.terminal(address)?.is_some_and(|t| {
            t.address == address && t.state == "live" && t.app.as_deref() == Some("opencode")
        })
    {
        return retire_for_replacement(store, cfg, hc, address, now);
    }
    Ok(None)
}

fn fresh_worker_is_gone(hc: &dyn Hc, address: &str) -> std::result::Result<bool, String> {
    let status = hc
        .get(address)
        .map_err(|err| format!("hc get failed: {err:#}"))?;
    if status["address"] != address {
        return Err("hc get did not report the requested address".into());
    }
    match status["state"].as_str() {
        Some("finished" | "removed") => Ok(true),
        Some("live") => match status["status"]["app"].as_str() {
            Some("opencode") => Ok(false),
            Some(app) => Err(format!("hc get reported app {app}")),
            None => Err("hc get did not report an app".into()),
        },
        Some(state) => Err(format!("hc get reported terminal state {state}")),
        None => Err("hc get did not report a terminal state".into()),
    }
}

// None means the old worker is confirmed gone or retirement succeeded.
fn retire_for_replacement(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    address: &str,
    now: i64,
) -> Result<Option<String>> {
    // A stored `finished`/`removed` row is not proof: herdr can reuse the address for a new
    // terminal. Only a fresh `hc get` may confirm the old worker is gone.
    match fresh_worker_is_gone(hc, address) {
        Ok(true) => {
            store.finish_terminal(address, None, now)?;
            return Ok(None);
        }
        Ok(false) => {}
        Err(reason) => {
            store.log_action(
                WORKFLOW_ACTOR,
                "retire_skipped",
                address,
                &reason,
                false,
                now,
            )?;
            return Ok(Some(reason));
        }
    }
    if !cfg.workflow.retire_workers {
        return Ok(Some(
            "worker is still live and retirement is disabled".into(),
        ));
    }
    let stored = store.terminal(address)?.filter(|t| t.address == address);
    if !stored.is_some_and(|t| t.state == "live" && t.app.as_deref() == Some("opencode")) {
        return Ok(Some(
            "store does not identify a live OpenCode worker".into(),
        ));
    }
    match actions::kill(
        store,
        hc,
        &Caller::Agent(Some(WORKFLOW_ACTOR.into())),
        address,
        now,
    ) {
        Ok(()) => {
            store.finish_terminal(address, None, now)?;
            Ok(None)
        }
        Err(err) => {
            let reason = format!("retirement failed: {err:#}");
            store.log_action(
                WORKFLOW_ACTOR,
                "workflow_retire",
                address,
                &reason,
                false,
                now,
            )?;
            Ok(Some(reason))
        }
    }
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
    mark_attention(run, paused_from, reason);
    if !save_stage(store, run, &expected, now)? {
        return Ok(());
    }
    publish_attention(store, hc, run, reason, now)
}

fn mark_attention(run: &mut TaskRun, paused_from: &str, reason: &str) {
    run.state = "needs_attention".into();
    run.paused_from = Some(paused_from.into());
    run.last_error = Some(tail_chars(reason, 2000));
}

fn publish_attention(
    store: &Store,
    hc: &dyn Hc,
    run: &TaskRun,
    reason: &str,
    now: i64,
) -> Result<()> {
    let text = record_attention(store, run, reason, now)?;
    notify_manager(store, hc, run, "ERROR", &text, now)
}

fn record_attention(store: &Store, run: &TaskRun, reason: &str, now: i64) -> Result<String> {
    let resume_flag = if reason == REVIEW_ROUND_LIMIT_REASON {
        " --extra-round"
    } else {
        ""
    };
    let text = format!(
        "workflow {} needs attention: {reason} — fix it, then run `agm workflow resume {}{resume_flag}`",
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
    Ok(text)
}

fn notify_manager(
    store: &Store,
    hc: &dyn Hc,
    run: &TaskRun,
    kind: &str,
    text: &str,
    now: i64,
) -> Result<()> {
    if let Some(manager) = run.manager.as_deref().filter(|m| *m != "user") {
        actions::send(
            store,
            hc,
            WORKFLOW_ACTOR,
            manager,
            kind,
            Some(&run.task_id),
            text,
            now,
        )?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct SubmitReq {
    pub task_id: String,
    pub repo_cwd: String,
    pub task_file: Option<String>,
    pub gate: Option<String>,
    pub gate_shell: Option<String>,
    pub tier: Option<String>,
    pub manager: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub branch_entry: Option<String>,
    pub base: Option<String>,
    pub review_template: Option<String>,
    pub docs_template: Option<String>,
}

pub fn submit(
    store: &Store,
    cfg: &Config,
    git: &dyn Git,
    req: &SubmitReq,
    caller: &Caller,
    actor: &str,
    now: i64,
) -> Result<TaskRun> {
    submit_with_hc(store, cfg, None, git, req, caller, actor, now)
}

#[expect(
    clippy::too_many_arguments,
    reason = "submit also accepts an optional hc probe"
)]
pub fn submit_with_hc(
    store: &Store,
    cfg: &Config,
    hc: Option<&dyn Hc>,
    git: &dyn Git,
    req: &SubmitReq,
    caller: &Caller,
    actor: &str,
    now: i64,
) -> Result<TaskRun> {
    ensure!(
        req.gate_shell.is_none() || !matches!(caller, Caller::Agent(_)),
        "gate shell can only be chosen by the user; agent runs use [workflow].gate_shell"
    );
    let shell_name = req
        .gate_shell
        .as_deref()
        .unwrap_or(&cfg.workflow.gate_shell);
    let shell = GateShell::parse(shell_name).with_context(|| {
        format!("unknown gate shell: {shell_name} (use cmd, pwsh, powershell, sh or bash)")
    })?;
    ensure!(
        shell == GateShell::Platform || resolve_shell_program(shell).is_some(),
        "gate shell {} not found on PATH",
        shell.as_str()
    );
    ensure!(
        valid_task_id(&req.task_id),
        "invalid task_id: {}",
        req.task_id
    );
    if let Some(entry) = &req.branch_entry {
        branches::validate_entry(entry)?;
    }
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
    let text = task_file
        .as_ref()
        .map(|path| {
            std::fs::read_to_string(path)
                .with_context(|| format!("read task file {}", path.display()))
        })
        .transpose()?;
    let meta = text.as_deref().map(parse_task_file).unwrap_or_default();
    check_task_skills(&cfg.skills, &meta, repo)?;
    let tier = req
        .tier
        .as_deref()
        .or(meta.tier.as_deref())
        .unwrap_or("fast");
    let tier = Tier::parse(tier).with_context(|| format!("unknown tier: {tier}"))?;
    let files_allowed = if let Some(text) = &text {
        let brief = parse_brief(text);
        let errors = validate_brief(
            &brief,
            tier,
            &req.task_id,
            cfg.workflow.strict_brief,
            cfg.workflow.max_brief_skills,
        );
        ensure!(
            errors.is_empty(),
            "brief check failed:\n{}",
            errors.join("\n")
        );
        files_allowed_patterns(&brief)?.map(|patterns| patterns.join(", "))
    } else {
        ensure!(
            !cfg.workflow.strict_brief,
            "brief check failed: no task file"
        );
        None
    };
    let gate = req
        .gate
        .as_deref()
        .or(meta.gate.as_deref())
        .or(meta.verify.as_deref())
        .unwrap_or(&cfg.workflow.default_gate);
    ensure!(!split_gate(gate).is_empty(), "no gate command");
    let gate = if matches!(caller, Caller::Agent(_)) {
        let mut allowed = std::iter::once(cfg.workflow.default_gate.as_str())
            .chain(cfg.workflow.gate_allow.iter().map(String::as_str));
        // Whitespace can change shell semantics, so execute only the configured spelling.
        allowed
            .clone()
            .find(|entry| *entry == gate)
            .or_else(|| allowed.find(|entry| entry.split_whitespace().eq(gate.split_whitespace())))
            .with_context(|| format!("gate command not allow-listed for agent callers: {gate}"))?
    } else {
        gate
    };
    gate_preflight_for(gate, shell)?;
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
    let mut row = TaskRun {
        task_id: req.task_id.clone(),
        repo_cwd: req.repo_cwd.clone(),
        task_file: task_file.map(|p| p.to_string_lossy().into_owned()),
        worktree_path: worktree.to_string_lossy().into_owned(),
        branch: req
            .branch
            .clone()
            .unwrap_or_else(|| format!("feat/{}", req.task_id)),
        branch_entry: req.branch_entry.clone(),
        files_allowed,
        base_sha,
        tier: tier.as_str().into(),
        state: "queued".into(),
        manager: req.manager.clone(),
        gate_cmd: gate.into(),
        gate_shell: (shell != GateShell::Platform).then(|| shell.as_str().into()),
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
        for address in [&existing.terminal, &existing.stage_terminal]
            .into_iter()
            .flatten()
        {
            ensure!(
                terminal_is_gone(store, hc, address)?,
                "{} still has live terminal {address}; stop it or wait before resubmitting",
                req.task_id
            );
        }
        row.spawn_seq = existing.spawn_seq;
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

/// Refuses a task file whose `skills:` names are not in the agm catalog or whose `skill_refs:`
/// point at a missing `SKILL.md` / unknown `skill://` skill. `none…` skips a field; references
/// that are neither (platform IDs such as `superpowers:tdd`) are left to the manager.
fn check_task_skills(cfg: &crate::config::SkillsCfg, meta: &TaskMeta, repo: &Path) -> Result<()> {
    let items = |value: &Option<String>| -> Vec<String> {
        match value.as_deref().map(str::trim) {
            Some(v) if !v.to_ascii_lowercase().starts_with("none") => v
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        }
    };
    let names = items(&meta.skills);
    let refs = items(&meta.skill_refs);
    if names.is_empty() && refs.is_empty() {
        return Ok(());
    }
    let catalog = crate::skills::catalog(cfg);
    let known = |name: &str| catalog.skills.iter().any(|skill| skill.name == name);
    let unknown: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !known(name))
        .collect();
    ensure!(
        unknown.is_empty(),
        "unknown skills: {} (see `agm skills ls`; add a root with [skills].paths)",
        unknown.join(", ")
    );
    let missing: Vec<&str> = refs
        .iter()
        .map(String::as_str)
        .filter(|item| {
            if item.starts_with("skill://") {
                !matches!(
                    crate::skills::parse_uri(item),
                    Ok(crate::skills::SkillUri::File { ref name, .. }) if known(name)
                )
            } else if item.to_ascii_lowercase().ends_with("skill.md") {
                let path = Path::new(item);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    repo.join(path)
                };
                !path.is_file()
            } else {
                false
            }
        })
        .collect();
    ensure!(
        missing.is_empty(),
        "skill_refs not found: {} (resolve with `agm skills resolve <names>`)",
        missing.join(", ")
    );
    Ok(())
}

fn terminal_is_gone(store: &Store, hc: Option<&dyn Hc>, address: &str) -> Result<bool> {
    // With herdr reachable only a fresh `hc get` counts (addresses can be reused); the stored
    // state is the fallback only when no `hc` is available.
    let Some(hc) = hc else {
        return Ok(store.terminal(address)?.is_some_and(|terminal| {
            terminal.address == address && matches!(terminal.state.as_str(), "finished" | "removed")
        }));
    };
    Ok(match hc.get(address) {
        Ok(status) => {
            status["address"] == address
                && matches!(status["state"].as_str(), Some("finished" | "removed"))
        }
        Err(err) => err
            .downcast_ref::<HcFailure>()
            .is_some_and(|failure| failure.kind == "not_found"),
    })
}

pub fn list(store: &Store, active_only: bool) -> Result<Vec<TaskRun>> {
    store.task_runs(active_only)
}

/// Opens its own `BEGIN IMMEDIATE` transaction: do not call it inside another transaction on `store`.
pub fn resume(
    store: &Store,
    task_id: &str,
    actor: &str,
    extra_round: bool,
    now: i64,
) -> Result<TaskRun> {
    // Serialize the state check and persist each extra-round grant with its audit entry.
    let tx = rusqlite::Transaction::new_unchecked(
        store.conn(),
        rusqlite::TransactionBehavior::Immediate,
    )?;
    let mut row = get_run(store, task_id)?;
    ensure!(
        matches!(row.state.as_str(), "paused" | "needs_attention"),
        "{task_id} cannot resume from state {}",
        row.state
    );
    let action = if row.state == "needs_attention"
        && row.last_error.as_deref() == Some(REVIEW_ROUND_LIMIT_REASON)
    {
        ensure!(
            extra_round,
            "{task_id} stopped at the review round limit; pass --extra-round to grant one more round"
        );
        row.review_cap_extra += 1;
        "workflow_resume_extra_round"
    } else {
        "workflow_resume"
    };
    let expected = row.state.clone();
    row.state = row.paused_from.take().unwrap_or_else(|| "queued".into());
    if row.state == "queued" {
        row.tier_failures = 0;
    }
    row.stage_ms = now;
    row.updated_ms = now;
    if store.cas_task_run(&row, &expected)? {
        store.log_action(actor, action, task_id, &row.state, true, now)?;
    } else {
        row = get_run(store, task_id)?;
    }
    tx.commit()?;
    Ok(row)
}

pub fn cancel(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    task_id: &str,
    actor: &str,
    now: i64,
) -> Result<TaskRun> {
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
        if let Some(address) = &row.terminal {
            retire(store, cfg, hc, address, now)?;
        }
        if let Some(address) = &row.stage_terminal
            && row.terminal.as_ref() != Some(address)
        {
            retire(store, cfg, hc, address, now)?;
        }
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
