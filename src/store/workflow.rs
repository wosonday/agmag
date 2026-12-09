use anyhow::Result;
use rusqlite::{OptionalExtension, Row, ToSql, params};

use super::{MessageRow, Store};
use crate::workflow::receipt::LaneReceipt;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct TaskRun {
    pub task_id: String,
    pub repo_cwd: String,
    pub task_file: Option<String>,
    pub worktree_path: String,
    pub branch: String,
    pub base_sha: String,
    pub tier: String,
    pub attempt: i64,
    pub tier_failures: i64,
    pub review_rounds: i64,
    pub state: String,
    pub paused_from: Option<String>,
    pub terminal: Option<String>,
    pub stage_terminal: Option<String>,
    pub spawn_role: Option<String>,
    pub spawn_name: Option<String>,
    pub spawn_seq: i64,
    pub manager: Option<String>,
    pub gate_cmd: String,
    pub review_tpl: Option<String>,
    pub docs_tpl: Option<String>,
    pub head_sha: Option<String>,
    pub last_error: Option<String>,
    pub brief_extra: Option<String>,
    pub msg_seen_id: i64,
    pub stage_ms: i64,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub gate_shell: Option<String>,
    pub docs_done: bool,
    pub review_ref: Option<String>,
    pub branch_entry: Option<String>,
    /// The scope captured at submit. Stage updates leave it intact.
    pub files_allowed: Option<String>,
    pub retire_pending: Option<String>,
    pub gate_sha: Option<String>,
    pub review_cap_extra: i64,
    pub provider_wait_ms: Option<i64>,
}

const TASK_RUN_COLS: &str = "task_id, repo_cwd, task_file, worktree_path, branch, base_sha,
    tier, attempt, tier_failures, review_rounds, state, paused_from, terminal, stage_terminal,
    spawn_role, spawn_name, spawn_seq, manager, gate_cmd, review_tpl, docs_tpl, head_sha,
    last_error, brief_extra, msg_seen_id, stage_ms, created_ms, updated_ms,
    gate_shell, docs_done, review_ref, branch_entry, files_allowed,
    retire_pending, gate_sha, review_cap_extra, provider_wait_ms";

fn task_run_from(r: &Row) -> rusqlite::Result<TaskRun> {
    Ok(TaskRun {
        task_id: r.get(0)?,
        repo_cwd: r.get(1)?,
        task_file: r.get(2)?,
        worktree_path: r.get(3)?,
        branch: r.get(4)?,
        base_sha: r.get(5)?,
        tier: r.get(6)?,
        attempt: r.get(7)?,
        tier_failures: r.get(8)?,
        review_rounds: r.get(9)?,
        state: r.get(10)?,
        paused_from: r.get(11)?,
        terminal: r.get(12)?,
        stage_terminal: r.get(13)?,
        spawn_role: r.get(14)?,
        spawn_name: r.get(15)?,
        spawn_seq: r.get(16)?,
        manager: r.get(17)?,
        gate_cmd: r.get(18)?,
        review_tpl: r.get(19)?,
        docs_tpl: r.get(20)?,
        head_sha: r.get(21)?,
        last_error: r.get(22)?,
        brief_extra: r.get(23)?,
        msg_seen_id: r.get(24)?,
        stage_ms: r.get(25)?,
        created_ms: r.get(26)?,
        updated_ms: r.get(27)?,
        gate_shell: r.get(28)?,
        docs_done: r.get(29)?,
        review_ref: r.get(30)?,
        branch_entry: r.get(31)?,
        files_allowed: r.get(32)?,
        retire_pending: r.get(33)?,
        gate_sha: r.get(34)?,
        review_cap_extra: r.get(35)?,
        provider_wait_ms: r.get(36)?,
    })
}

fn numbered_placeholders(n: usize) -> String {
    (1..=n)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Store {
    pub fn save_audit_receipt(&self, r: &crate::workflow::receipt::AuditReceipt) -> Result<()> {
        self.conn.execute(
            "INSERT INTO audit_receipts
             (task_id, head_sha, base_sha, config_hash, guard_ok, gate_exit, finished_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(task_id) DO UPDATE SET head_sha=excluded.head_sha,
                 base_sha=excluded.base_sha, config_hash=excluded.config_hash,
                 guard_ok=excluded.guard_ok, gate_exit=excluded.gate_exit,
                 finished_ms=excluded.finished_ms",
            params![
                r.task_id,
                r.head_sha,
                r.base_sha,
                r.config_hash,
                r.guard_ok,
                r.gate_exit,
                r.finished_ms
            ],
        )?;
        Ok(())
    }

    pub fn audit_receipt(
        &self,
        task_id: &str,
    ) -> Result<Option<crate::workflow::receipt::AuditReceipt>> {
        Ok(self
            .conn
            .query_row(
                "SELECT task_id, head_sha, base_sha, config_hash, guard_ok, gate_exit, finished_ms
             FROM audit_receipts WHERE task_id = ?1",
                [task_id],
                |r| {
                    Ok(crate::workflow::receipt::AuditReceipt {
                        task_id: r.get(0)?,
                        head_sha: r.get(1)?,
                        base_sha: r.get(2)?,
                        config_hash: r.get(3)?,
                        guard_ok: r.get(4)?,
                        gate_exit: r.get(5)?,
                        finished_ms: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_lane_receipt(&self, r: &LaneReceipt) -> Result<()> {
        self.conn.execute(
            "INSERT INTO lane_receipts
             (entry, task_id, worktree, head_sha, base_sha, gate_cmd, config_hash,
              guard_ok, gate_exit, finished_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(entry) DO UPDATE SET task_id = excluded.task_id,
                 worktree = excluded.worktree, head_sha = excluded.head_sha,
                 base_sha = excluded.base_sha, gate_cmd = excluded.gate_cmd,
                 config_hash = excluded.config_hash, guard_ok = excluded.guard_ok,
                 gate_exit = excluded.gate_exit, finished_ms = excluded.finished_ms",
            params![
                r.entry,
                r.task_id,
                r.worktree,
                r.head_sha,
                r.base_sha,
                r.gate_cmd,
                r.config_hash,
                r.guard_ok,
                r.gate_exit,
                r.finished_ms,
            ],
        )?;
        Ok(())
    }

    pub fn lane_receipt(&self, entry: &str) -> Result<Option<LaneReceipt>> {
        Ok(self
            .conn
            .query_row(
                "SELECT entry, task_id, worktree, head_sha, base_sha, gate_cmd, config_hash,
                        guard_ok, gate_exit, finished_ms
                 FROM lane_receipts WHERE entry = ?1",
                [entry],
                |r| {
                    Ok(LaneReceipt {
                        entry: r.get(0)?,
                        task_id: r.get(1)?,
                        worktree: r.get(2)?,
                        head_sha: r.get(3)?,
                        base_sha: r.get(4)?,
                        gate_cmd: r.get(5)?,
                        config_hash: r.get(6)?,
                        guard_ok: r.get(7)?,
                        gate_exit: r.get(8)?,
                        finished_ms: r.get(9)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn insert_task_run(&self, r: &TaskRun) -> Result<()> {
        self.conn.execute(
            &format!(
                "INSERT INTO task_runs ({TASK_RUN_COLS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                         ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28,
                         ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37)"
            ),
            params![
                r.task_id,
                r.repo_cwd,
                r.task_file,
                r.worktree_path,
                r.branch,
                r.base_sha,
                r.tier,
                r.attempt,
                r.tier_failures,
                r.review_rounds,
                r.state,
                r.paused_from,
                r.terminal,
                r.stage_terminal,
                r.spawn_role,
                r.spawn_name,
                r.spawn_seq,
                r.manager,
                r.gate_cmd,
                r.review_tpl,
                r.docs_tpl,
                r.head_sha,
                r.last_error,
                r.brief_extra,
                r.msg_seen_id,
                r.stage_ms,
                r.created_ms,
                r.updated_ms,
                r.gate_shell,
                r.docs_done,
                r.review_ref,
                r.branch_entry,
                r.files_allowed,
                r.retire_pending,
                r.gate_sha,
                r.review_cap_extra,
                r.provider_wait_ms,
            ],
        )?;
        Ok(())
    }

    pub fn task_run(&self, task_id: &str) -> Result<Option<TaskRun>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {TASK_RUN_COLS} FROM task_runs WHERE task_id = ?1"),
                [task_id],
                task_run_from,
            )
            .optional()?)
    }

    pub fn task_runs(&self, active_only: bool) -> Result<Vec<TaskRun>> {
        let filter = if active_only {
            "WHERE state NOT IN ('ready', 'cancelled')"
        } else {
            ""
        };
        self.task_runs_where(filter)
    }

    pub(crate) fn task_runs_for_tick(&self) -> Result<Vec<TaskRun>> {
        self.task_runs_where(
            "WHERE state NOT IN ('ready', 'cancelled') OR retire_pending IS NOT NULL",
        )
    }

    fn task_runs_where(&self, filter: &str) -> Result<Vec<TaskRun>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TASK_RUN_COLS} FROM task_runs {filter} ORDER BY created_ms, task_id"
        ))?;
        Ok(stmt
            .query_map([], task_run_from)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn clear_retire_pending(
        &self,
        task_id: &str,
        expected_state: &str,
        address: &str,
    ) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE task_runs SET retire_pending = NULL
             WHERE task_id = ?1 AND state = ?2 AND retire_pending = ?3",
            params![task_id, expected_state, address],
        )? > 0)
    }

    pub fn delete_task_run(&self, task_id: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM task_runs WHERE task_id = ?1", [task_id])?
            > 0)
    }

    /// Writes all mutable columns only if the stored state still matches.
    /// A losing writer returns false without changing the row.
    pub fn cas_task_run(&self, r: &TaskRun, expected_state: &str) -> Result<bool> {
        let provider_wait_ms = if r.state == expected_state {
            r.provider_wait_ms
        } else {
            None
        };
        Ok(self.conn.execute(
            "UPDATE task_runs SET
                 repo_cwd = ?2, task_file = ?3, worktree_path = ?4, branch = ?5, base_sha = ?6,
                 tier = ?7, attempt = ?8, tier_failures = ?9, review_rounds = ?10, state = ?11,
                 paused_from = ?12, terminal = ?13, stage_terminal = ?14, spawn_role = ?15,
                 spawn_name = ?16, spawn_seq = ?17, manager = ?18, gate_cmd = ?19,
                 review_tpl = ?20, docs_tpl = ?21, head_sha = ?22, last_error = ?23,
                 brief_extra = ?24, msg_seen_id = ?25, stage_ms = ?26, updated_ms = ?27,
                 gate_shell = ?28, docs_done = ?29, review_ref = ?30, branch_entry = ?31,
                 retire_pending = ?32, gate_sha = ?33, review_cap_extra = ?34, provider_wait_ms = ?35
             WHERE task_id = ?1 AND state = ?36",
            params![
                r.task_id,
                r.repo_cwd,
                r.task_file,
                r.worktree_path,
                r.branch,
                r.base_sha,
                r.tier,
                r.attempt,
                r.tier_failures,
                r.review_rounds,
                r.state,
                r.paused_from,
                r.terminal,
                r.stage_terminal,
                r.spawn_role,
                r.spawn_name,
                r.spawn_seq,
                r.manager,
                r.gate_cmd,
                r.review_tpl,
                r.docs_tpl,
                r.head_sha,
                r.last_error,
                r.brief_extra,
                r.msg_seen_id,
                r.stage_ms,
                r.updated_ms,
                r.gate_shell,
                r.docs_done,
                r.review_ref,
                r.branch_entry,
                r.retire_pending,
                r.gate_sha,
                r.review_cap_extra,
                provider_wait_ms,
                expected_state,
            ],
        )? > 0)
    }

    pub fn max_message_id(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
                r.get(0)
            })?)
    }

    /// Messages from the listed senders after the watermark, oldest id first.
    pub fn messages_from_since(&self, from: &[String], after_id: i64) -> Result<Vec<MessageRow>> {
        if from.is_empty() {
            return Ok(Vec::new());
        }
        let ph = numbered_placeholders(from.len());
        let after_idx = from.len() + 1;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, ts_ms, from_t, to_t, kind, task, text, status, detail FROM messages
             WHERE from_t IN ({ph}) AND id > ?{after_idx} ORDER BY id"
        ))?;
        let mut binds: Vec<&dyn ToSql> = from.iter().map(|f| f as &dyn ToSql).collect();
        binds.push(&after_id);
        Ok(stmt
            .query_map(binds.as_slice(), |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    ts_ms: r.get(1)?,
                    from: r.get(2)?,
                    to: r.get(3)?,
                    kind: r.get(4)?,
                    task: r.get(5)?,
                    text: r.get(6)?,
                    status: r.get(7)?,
                    detail: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// A delivered (`sent`) message to one of `terminals` with id > after_id whose sender is not one of `terminals`, or a successful
    /// `reply` action (actions.kind = 'reply', ok = 1) targeting one of them with ts_ms >= since_ms.
    pub fn answered_since(
        &self,
        terminals: &[String],
        after_id: i64,
        since_ms: i64,
    ) -> Result<bool> {
        if terminals.is_empty() {
            return Ok(false);
        }
        let ph = numbered_placeholders(terminals.len());
        let after_idx = terminals.len() + 1;
        let since_idx = terminals.len() + 1;
        let mut binds: Vec<&dyn ToSql> = terminals.iter().map(|t| t as &dyn ToSql).collect();
        binds.push(&after_id);
        let message = self
            .conn
            .query_row(
                &format!(
                    "SELECT 1 FROM messages
                     WHERE to_t IN ({ph}) AND from_t NOT IN ({ph}) AND id > ?{after_idx}
                       AND status = 'sent' LIMIT 1"
                ),
                binds.as_slice(),
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if message.is_some() {
            return Ok(true);
        }
        binds.pop();
        binds.push(&since_ms);
        let reply = self
            .conn
            .query_row(
                &format!(
                    "SELECT 1 FROM actions
                     WHERE kind = 'reply' AND ok = 1 AND target IN ({ph}) AND ts_ms >= ?{since_idx} LIMIT 1"
                ),
                binds.as_slice(),
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        Ok(reply.is_some())
    }
}
