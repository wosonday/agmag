//! Search across actions, messages and workflow errors for `agm log --grep`.

use anyhow::Result;
use rusqlite::{Row, params_from_iter, types::Value};

use crate::actions::{canonical_kind, kind_aliases};
use crate::store::Store;
use crate::workflow::WORKFLOW_ACTOR;

/// Parse an age in whole days or hours, with a minimum of 24 hours.
pub fn parse_age(s: &str) -> Result<i64> {
    let (number, unit_ms) = if let Some(days) = s.strip_suffix('d') {
        (days, 86_400_000)
    } else if let Some(hours) = s.strip_suffix('h') {
        (hours, 3_600_000)
    } else {
        anyhow::bail!("invalid age {s:?}: use <N>d or <N>h (minimum 24h)");
    };
    if number.bytes().all(|b| b.is_ascii_digit())
        && let Some(ms) = number
            .parse::<i64>()
            .ok()
            .and_then(|n| n.checked_mul(unit_ms))
        && ms >= 86_400_000
    {
        return Ok(ms);
    }
    anyhow::bail!("invalid age {s:?}: use <N>d or <N>h (minimum 24h)");
}

#[derive(Debug, Clone, Default)]
pub struct LogQuery {
    pub grep: Option<String>,
    pub task: Option<String>,
    pub kind: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LogHit {
    pub ts_ms: i64,
    pub source: String,
    pub kind: String,
    pub actor: String,
    pub target: String,
    pub task: Option<String>,
    pub text: String,
    pub ok: Option<bool>,
}

/// Substring pattern for SQLite `LIKE ... ESCAPE '\'`.
pub fn like_pattern(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// FTS5 phrase for a literal substring: wrap in double quotes, double every inner quote.
pub fn fts_phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn where_clause(parts: &[String]) -> String {
    if parts.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", parts.join(" AND "))
    }
}

fn like_part(idx: usize, text: &str, target: &str, kind: &str) -> String {
    let p = format!("?{idx}");
    format!(
        "({text} LIKE {p} ESCAPE '\\' OR {target} LIKE {p} ESCAPE '\\' OR {kind} LIKE {p} ESCAPE '\\')"
    )
}

fn hit_from(r: &Row) -> rusqlite::Result<LogHit> {
    Ok(LogHit {
        ts_ms: r.get(0)?,
        source: r.get(1)?,
        kind: r.get(2)?,
        actor: r.get(3)?,
        target: r.get(4)?,
        task: r.get(5)?,
        text: r.get(6)?,
        ok: r.get::<_, Option<i64>>(7)?.map(|v| v != 0),
    })
}

/// One `UNION ALL` statement over the three log sources; all filters are ANDed.
pub fn search(store: &Store, q: &LogQuery) -> Result<Vec<LogHit>> {
    let mut binds: Vec<Value> = Vec::new();
    let mut next = 1usize;

    let grep_idx = q.grep.as_ref().map(|g| {
        let i = next;
        next += 1;
        binds.push(Value::Text(like_pattern(g)));
        i
    });
    // Trigram FTS only knows 3+ characters; shorter patterns keep the LIKE filters.
    let fts_idx = q.grep.as_ref().filter(|g| g.chars().count() >= 3).map(|g| {
        let i = next;
        next += 1;
        binds.push(Value::Text(fts_phrase(g)));
        i
    });
    let task_idx = q.task.as_ref().map(|t| {
        let i = next;
        next += 1;
        binds.push(Value::Text(t.clone()));
        i
    });
    let mut actions = Vec::new();
    let mut messages = Vec::new();
    let mut workflow = vec!["last_error IS NOT NULL".to_string()];
    if let Some(i) = grep_idx {
        match fts_idx {
            Some(f) => {
                actions.push(format!(
                    "id IN (SELECT rowid FROM actions_fts WHERE actions_fts MATCH ?{f})"
                ));
                messages.push(format!(
                    "id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?{f})"
                ));
            }
            None => {
                actions.push(like_part(i, "detail", "target", "kind"));
                messages.push(like_part(i, "text", "to_t", "kind"));
            }
        }
        workflow.push(like_part(i, "last_error", "task_id", "state"));
    }
    if let Some(i) = task_idx {
        actions.push(format!(
            "(target = ?{i} OR detail LIKE '%task=' || ?{i} || ' %')"
        ));
        messages.push(format!("task = ?{i}"));
        workflow.push(format!("task_id = ?{i}"));
    }
    if let Some(kind) = &q.kind {
        let (kind_filter, state_filter) = if let Some(canonical) = canonical_kind(kind) {
            let legacy_idx = next + 1;
            binds.extend(
                kind_aliases(canonical)
                    .into_iter()
                    .map(|alias| Value::Text(alias.to_owned())),
            );
            (
                format!("kind IN (?{next}, ?{legacy_idx})"),
                format!("state IN (?{next}, ?{legacy_idx})"),
            )
        } else {
            binds.push(Value::Text(kind.clone()));
            (
                format!("UPPER(kind) = UPPER(?{next})"),
                format!("UPPER(state) = UPPER(?{next})"),
            )
        };
        actions.push(kind_filter.clone());
        messages.push(kind_filter);
        workflow.push(state_filter);
    }
    let limit_idx = binds.len() + 1;
    binds.push(Value::Integer(q.limit as i64));

    let sql = format!(
        "SELECT ts_ms, source, kind, actor, target, task, text, ok FROM (
             SELECT ts_ms, 'action' AS source, kind, actor, target, NULL AS task,
                    detail AS text, ok FROM actions{}
             UNION ALL
             SELECT ts_ms, 'message' AS source, kind, from_t AS actor, to_t AS target,
                    task, text, NULL AS ok FROM messages{}
             UNION ALL
             SELECT updated_ms AS ts_ms, 'workflow' AS source, state AS kind,
                    '{actor}' AS actor, task_id AS target, task_id AS task,
                    last_error AS text, NULL AS ok FROM task_runs{}
         ) ORDER BY ts_ms DESC LIMIT ?{limit_idx}",
        where_clause(&actions),
        where_clause(&messages),
        where_clause(&workflow),
        actor = WORKFLOW_ACTOR,
    );

    let mut stmt = store.conn().prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(binds.iter()), hit_from)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
