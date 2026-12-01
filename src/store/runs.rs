use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{
    Connection, OptionalExtension, Row, ToSql, Transaction, TransactionBehavior, params,
};
use serde::Serialize;

use super::{MessageRow, Store};
use crate::actions::LEGACY_KINDS;
use crate::workflow::FINAL_STATES;

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct HeadlessRun {
    pub id: i64,
    pub tool: String,
    pub model: Option<String>,
    pub worktree: String,
    pub plan: Option<String>,
    pub task: Option<String>,
    pub title: Option<String>,
    pub batch: Option<String>,
    pub parent: String,
    pub retake_of: Option<i64>,
    pub prompt: String,
    pub log_path: Option<String>,
    pub status: String,
    pub reason: Option<String>,
    pub exit_code: Option<i64>,
    pub commit_sha: Option<String>,
    pub tests_before: Option<i64>,
    pub tests_after: Option<i64>,
    pub detail: Option<String>,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewRun {
    pub tool: String,
    pub model: Option<String>,
    pub worktree: String,
    pub plan: Option<String>,
    pub task: Option<String>,
    pub title: Option<String>,
    pub batch: Option<String>,
    pub parent: String,
    pub retake_of: Option<i64>,
    pub prompt: String,
    pub log_path: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RunFinish {
    pub status: String,
    pub reason: Option<String>,
    pub exit_code: Option<i64>,
    pub commit_sha: Option<String>,
    pub tests_before: Option<i64>,
    pub tests_after: Option<i64>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PruneReport {
    pub messages: u64,
    pub inbox: u64,
    pub runs: u64,
    pub kept_messages: u64,
    pub open_inbox: u64,
}

#[derive(Debug, Clone)]
pub struct RunFilter {
    pub all: bool,
    pub batch: Option<String>,
    pub task: Option<String>,
    pub limit: usize,
    pub now_ms: i64,
}

impl Default for RunFilter {
    fn default() -> Self {
        Self {
            all: false,
            batch: None,
            task: None,
            limit: 50,
            now_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
        }
    }
}

const RUN_COLS: &str = "id, tool, model, worktree, plan, task, title, batch, parent, retake_of,
    prompt, log_path, status, reason, exit_code, commit_sha, tests_before, tests_after, detail,
    started_ms, finished_ms, updated_ms";

fn run_from(r: &Row) -> rusqlite::Result<HeadlessRun> {
    Ok(HeadlessRun {
        id: r.get(0)?,
        tool: r.get(1)?,
        model: r.get(2)?,
        worktree: r.get(3)?,
        plan: r.get(4)?,
        task: r.get(5)?,
        title: r.get(6)?,
        batch: r.get(7)?,
        parent: r.get(8)?,
        retake_of: r.get(9)?,
        prompt: r.get(10)?,
        log_path: r.get(11)?,
        status: r.get(12)?,
        reason: r.get(13)?,
        exit_code: r.get(14)?,
        commit_sha: r.get(15)?,
        tests_before: r.get(16)?,
        tests_after: r.get(17)?,
        detail: r.get(18)?,
        started_ms: r.get(19)?,
        finished_ms: r.get(20)?,
        updated_ms: r.get(21)?,
    })
}

pub(super) fn migrate_kinds_to_english(conn: &Connection) -> Result<()> {
    let mut messages = conn.prepare("UPDATE messages SET kind = ?2 WHERE kind = ?1")?;
    let mut inbox_text = conn.prepare(
        "UPDATE inbox SET text = '[' || ?2 || ']' || substr(text, length(?3) + 1)
         WHERE source = 'message' AND kind = ?1 AND substr(text, 1, length(?3)) = ?3",
    )?;
    let mut inbox_kind =
        conn.prepare("UPDATE inbox SET kind = ?2 WHERE source = 'message' AND kind = ?1")?;
    for (english, legacy) in LEGACY_KINDS {
        messages.execute(params![legacy, english])?;
        inbox_text.execute(params![legacy, english, format!("[{legacy}]")])?;
        inbox_kind.execute(params![legacy, english])?;
    }
    Ok(())
}

impl Store {
    /// Count or delete old activity while preserving rows needed by active runs and workflows.
    pub fn prune(&self, cutoff_ms: i64, dry_run: bool) -> Result<PruneReport> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let prune_rows = |table: &str, filter: &str, args: &[&dyn ToSql]| -> Result<u64> {
            if dry_run {
                let sql = format!("SELECT COUNT(*) FROM {table} WHERE {filter}");
                Ok(tx.query_row(&sql, args, |row| row.get::<_, i64>(0))? as u64)
            } else {
                let sql = format!("DELETE FROM {table} WHERE {filter}");
                Ok(tx.execute(&sql, args)? as u64)
            }
        };
        let old_messages = tx.query_row(
            "SELECT COUNT(*) FROM messages WHERE ts_ms < ?1",
            [cutoff_ms],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let open_inbox = tx.query_row(
            "SELECT COUNT(*) FROM inbox WHERE resolved_ms IS NULL",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        if !dry_run {
            // Deleting the largest rowid would let SQLite reuse it. These IDs are
            // also workflow watermarks and externally visible run/inbox handles.
            for table in ["messages", "inbox", "headless_runs"] {
                tx.execute(
                    &format!(
                        "INSERT INTO settings (key, value)
                         SELECT 'prune:{table}_id', COALESCE(MAX(id), 0) FROM {table} WHERE true
                         ON CONFLICT(key) DO UPDATE
                         SET value = excluded.value
                         WHERE CAST(excluded.value AS INTEGER) > CAST(settings.value AS INTEGER)"
                    ),
                    [],
                )?;
            }
        }
        let messages = prune_rows(
            "messages",
            "ts_ms < ?1
             AND NOT EXISTS (SELECT 1 FROM headless_runs WHERE id = messages.run_id AND status = 'running')
             AND NOT EXISTS (SELECT 1 FROM task_runs WHERE task_id = messages.task AND state NOT IN (?2, ?3))",
            params![cutoff_ms, FINAL_STATES[0], FINAL_STATES[1]],
        )?;
        let inbox = prune_rows("inbox", "resolved_ms < ?1", params![cutoff_ms])?;
        let runs = prune_rows(
            "headless_runs",
            "finished_ms < ?1 AND status <> 'running'",
            params![cutoff_ms],
        )?;
        tx.commit()?;
        if !dry_run
            && let Err(error) = self.conn.execute(
                "INSERT INTO messages_fts(messages_fts) VALUES ('optimize')",
                [],
            )
        {
            eprintln!("agm: could not optimize the message search index after pruning: {error}");
        }
        Ok(PruneReport {
            messages,
            inbox,
            runs,
            kept_messages: old_messages - messages,
            open_inbox,
        })
    }

    pub fn insert_run(&self, r: &NewRun, now: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO headless_runs
                (id, tool, model, worktree, plan, task, title, batch, parent, retake_of, prompt,
                 log_path, status, started_ms, updated_ms)
             VALUES (MAX(COALESCE((SELECT MAX(id) FROM headless_runs), 0),
                         COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'prune:headless_runs_id'), 0)) + 1,
                     ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'running', ?12, ?12)",
            params![
                r.tool,
                r.model,
                r.worktree,
                r.plan,
                r.task,
                r.title,
                r.batch,
                r.parent,
                r.retake_of,
                r.prompt,
                r.log_path,
                now,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn run(&self, id: i64) -> Result<Option<HeadlessRun>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {RUN_COLS} FROM headless_runs WHERE id = ?1"),
                [id],
                run_from,
            )
            .optional()?)
    }

    pub fn runs(&self, f: &RunFilter) -> Result<Vec<HeadlessRun>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLS} FROM headless_runs
             WHERE (?1 OR status = 'running' OR finished_ms >= ?2)
               AND (?3 IS NULL OR batch = ?3)
               AND (?4 IS NULL OR task = ?4)
             ORDER BY started_ms DESC, id DESC LIMIT ?5"
        ))?;
        let cutoff = f.now_ms.saturating_sub(DAY_MS);
        let limit = i64::try_from(f.limit).unwrap_or(i64::MAX);
        Ok(stmt
            .query_map(params![f.all, cutoff, f.batch, f.task, limit], run_from)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn finish_run(&self, id: i64, f: &RunFinish, now: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE headless_runs
             SET status = ?2, reason = ?3, exit_code = ?4, commit_sha = ?5, tests_before = ?6,
                 tests_after = ?7, detail = ?8, finished_ms = ?9, updated_ms = ?9
             WHERE id = ?1 AND status = 'running'",
            params![
                id,
                f.status,
                f.reason,
                f.exit_code,
                f.commit_sha,
                f.tests_before,
                f.tests_after,
                f.detail,
                now,
            ],
        )? > 0)
    }

    pub fn add_run_message(&self, m: &MessageRow, run_id: i64) -> Result<i64> {
        self.insert_message(m, Some(run_id))
    }

    pub fn messages_for_run(&self, run_id: i64) -> Result<Vec<MessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, ts_ms, from_t, to_t, kind, task, text, status, detail
             FROM messages WHERE run_id = ?1 ORDER BY ts_ms, id",
        )?;
        Ok(stmt
            .query_map([run_id], |r| {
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
}
