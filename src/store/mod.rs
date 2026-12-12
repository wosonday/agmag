use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{
    ContextSnapshot, QuotaSnapshot, Role, SessionMeta, Source, TurnSummary, UsageRecord,
};

mod project;
mod runs;
mod v2;
mod workflow;
pub use runs::{HeadlessRun, NewRun, PruneReport, RunFilter, RunFinish};
pub use v2::{ApprovalGrant, BudgetRow, InboxRow, MessageRow, TerminalRow};
pub use workflow::TaskRun;

pub struct Store {
    conn: Connection,
}

/// `PRAGMA user_version` mà mã này tạo ra.
pub const SCHEMA_VERSION: i64 = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub path: String,
    pub offset: u64,
    pub size: u64,
    pub mtime_ms: i64,
    pub head_hash: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStats {
    pub unknown_lines: u64,
    pub bad_lines: u64,
}

/// Chạy `f`, thử lại khi SQLITE_BUSY/LOCKED (có lệnh không tôn trọng busy_timeout): lùi 20 ms tăng dần; cửa sổ thử lại ~5 s, và mỗi lần thử có thể chờ thêm tới một busy_timeout (5 s).
fn retry_busy<T>(mut f: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let start = std::time::Instant::now();
    let mut delay = 20u64;
    loop {
        match f() {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, DatabaseBusy | DatabaseLocked)
                    && start.elapsed() < std::time::Duration::from_secs(5) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                delay = (delay * 2).min(200);
            }
            other => return other,
        }
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Self::initialize(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(conn: Connection) -> Result<Self> {
        // Daemon và CLI cùng ghi: chờ khóa thay vì lỗi ngay (đặt trước mọi lệnh có thể cần khóa).
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // WAL và foreign_keys phải chạy ngoài transaction.
        // Trên DB mới, PRAGMA journal_mode=WAL có thể trả BUSY mà không chờ busy_timeout: thử lại.
        retry_busy(|| conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;"))?;
        // CSDL đã ở bản mới nhất (trường hợp thường gặp): không lấy khóa ghi, để lệnh chỉ đọc không phải chờ daemon.
        let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if current >= SCHEMA_VERSION {
            return Ok(Self { conn });
        }
        // Còn phải migrate: khóa ghi rồi đọc lại phiên bản (tiến trình khác có thể vừa migrate xong).
        retry_busy(|| conn.execute_batch("BEGIN IMMEDIATE;"))?;
        let migrate = || -> Result<()> {
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if version < 2 {
                conn.execute_batch(include_str!("schema.sql"))?;
                conn.execute_batch(include_str!("schema_v2.sql"))?;
                if version == 1 && cfg!(windows) {
                    // v1 lưu đường dẫn thô; v2 dùng khóa chuẩn hóa (ingest::path_key). Đổi khóa để log không bị
                    // đọc lại thành phiên mới (đếm token hai lần).
                    conn.execute_batch(
                        "UPDATE OR IGNORE sessions SET path = lower(replace(path, '/', '\\'))
                             WHERE source IN ('codex', 'claude');
                         UPDATE OR IGNORE cursors SET path = lower(replace(path, '/', '\\'))
                             WHERE path NOT LIKE 'opencode-db:%';",
                    )?;
                }
            }
            if version < 3 {
                for (table, col, def) in [
                    ("rotations", "app", "TEXT"),
                    ("rotations", "cwd", "TEXT"),
                    ("rotations", "handoff_path", "TEXT"),
                    ("rotations", "handoff_ms", "INTEGER"),
                    ("rotations", "linked_ms", "INTEGER"),
                    (
                        "terminals",
                        "handoff_state",
                        "TEXT NOT NULL DEFAULT 'active'",
                    ),
                    ("terminals", "managed", "INTEGER NOT NULL DEFAULT 0"),
                    ("terminals", "launch_spec", "TEXT"),
                ] {
                    Self::add_column_if_missing(&conn, table, col, def)?;
                }
                conn.execute_batch(include_str!("schema_v3.sql"))?;
                conn.execute_batch("PRAGMA user_version = 3;")?;
            }
            if version < 4 {
                // v4: reasoning effort / variant of the session's model, shown in `agm tui`.
                Self::add_column_if_missing(&conn, "sessions", "effort", "TEXT")?;
                conn.execute_batch("PRAGMA user_version = 4;")?;
            }
            if version < 5 {
                conn.execute_batch(include_str!("schema_v5.sql"))?;
                conn.execute_batch("PRAGMA user_version = 5;")?;
            }
            if version < 6 {
                conn.execute_batch(include_str!("schema_v6.sql"))?;
                conn.execute_batch("PRAGMA user_version = 6;")?;
            }
            if version < 7 {
                for (col, def) in [
                    ("gate_shell", "TEXT"),                      // NULL = platform default shell
                    ("docs_done", "INTEGER NOT NULL DEFAULT 0"), // docs stage finished; a gate pass goes straight to ready
                    ("review_ref", "TEXT"), // ".agents/reviews/<id>-<n>.md@<gated sha>" of the PASS verdict
                    ("branch_entry", "TEXT"), // BRANCHES.md entry; NULL = <repo dir>/<task_id>
                ] {
                    Self::add_column_if_missing(&conn, "task_runs", col, def)?;
                }
                conn.execute_batch("PRAGMA user_version = 7;")?;
            }
            if version < 8 {
                conn.execute_batch(include_str!("schema_v8.sql"))?;
                conn.execute_batch("PRAGMA user_version = 8;")?;
            }
            if version < 9 {
                conn.execute_batch(include_str!("schema_v9.sql"))?;
                Self::add_column_if_missing(&conn, "messages", "run_id", "INTEGER")?;
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_messages_run ON messages(run_id);",
                )?;
                runs::migrate_kinds_to_english(&conn)?;
                conn.execute_batch("PRAGMA user_version = 9;")?;
            }
            if version < 10 {
                conn.execute_batch(include_str!("schema_v10.sql"))?;
                conn.execute_batch("PRAGMA user_version = 10;")?;
            }
            if version < 11 {
                if !Self::column_exists(&conn, "task_runs", "files_allowed")? {
                    conn.execute_batch(include_str!("schema_v11.sql"))?;
                }
                conn.execute_batch("PRAGMA user_version = 11;")?;
            }
            if version < 12 {
                for sql in include_str!("schema_v12.sql").lines() {
                    let (column, _) = sql
                        .strip_prefix("ALTER TABLE task_runs ADD COLUMN ")
                        .and_then(|def| def.split_once(' '))
                        .context("invalid schema v12 column migration")?;
                    if !Self::column_exists(&conn, "task_runs", column)? {
                        conn.execute_batch(sql)?;
                    }
                }
                conn.execute_batch("PRAGMA user_version = 12;")?;
            }
            if version < 13 {
                conn.execute_batch(include_str!("schema_v13.sql"))?;
                conn.execute_batch("PRAGMA user_version = 13;")?;
            }
            if version < 14 {
                Self::add_column_if_missing(&conn, "rotations", "provider_wait_ms", "INTEGER")?;
                Self::add_column_if_missing(&conn, "task_runs", "provider_wait_ms", "INTEGER")?;
                conn.execute_batch("PRAGMA user_version = 14;")?;
            }
            if version < 15 {
                Self::add_column_if_missing(
                    &conn,
                    "sessions",
                    "account",
                    "TEXT NOT NULL DEFAULT 'win'",
                )?;
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_sessions_account ON sessions(account);
                                    PRAGMA user_version = 15;",
                )?;
            }
            Ok(())
        };
        if let Err(err) = migrate() {
            let _ = conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
        conn.execute_batch("COMMIT;")?;
        Ok(Self { conn })
    }

    fn add_column_if_missing(conn: &Connection, table: &str, col: &str, def: &str) -> Result<()> {
        if !Self::column_exists(conn, table, col)? {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {def};"))?;
        }
        Ok(())
    }

    fn column_exists(conn: &Connection, table: &str, col: &str) -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            params![table, col],
            |r| r.get(0),
        )?)
    }

    pub fn session_id_for_path(&self, source: Source, path: &str) -> Result<i64> {
        self.session_id_for_path_in_account(source, path, crate::config::DEFAULT_ACCOUNT)
    }

    pub fn session_id_for_path_in_account(
        &self,
        source: Source,
        path: &str,
        account: &str,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO sessions(source, path, account) VALUES (?1, ?2, ?3) ON CONFLICT(path) DO NOTHING",
            params![source.as_str(), path, account],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM sessions WHERE path=?1 AND account=?2",
            [path, account],
            |row| row.get(0),
        )?)
    }

    pub fn set_meta(&self, sid: i64, meta: &SessionMeta) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET session_id=?2, cwd=?3, cli_version=?4, started_ms=?5 WHERE id=?1",
            params![
                sid,
                meta.session_id,
                meta.cwd,
                meta.cli_version,
                meta.started_ms
            ],
        )?;
        Ok(())
    }

    pub fn set_session_identity(
        &self,
        sid: i64,
        session_id: &str,
        cwd: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions
             SET session_id = ?2,
                 cwd = COALESCE(?3, cwd),
                 started_ms = COALESCE(
                     started_ms,
                     (SELECT MIN(ts_ms) FROM turns WHERE session = ?1),
                     (SELECT MIN(ts_ms) FROM usage WHERE session = ?1)
                 )
             WHERE id = ?1",
            params![sid, session_id, cwd],
        )?;
        Ok(())
    }

    /// Gộp và xóa các phiên dạng tệp của `agy` trùng `session_id` khi `agm ask` ghi bản `agy://<id>` chuẩn xác hơn.
    pub fn dedupe_agy_ask_session(&self, keep_sid: i64, conv_id: &str) -> Result<()> {
        self.with_savepoint(|tx| {
            let mut stmt = tx.prepare(
                "SELECT id FROM sessions WHERE source = 'agy' AND session_id = ?1 AND id != ?2 AND account = (SELECT account FROM sessions WHERE id = ?2)",
            )?;
            let old_ids: Vec<i64> = stmt
                .query_map(params![conv_id, keep_sid], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            drop(stmt);
            for old_sid in old_ids {
                tx.execute(
                    "UPDATE terminals SET session = ?1 WHERE session = ?2",
                    params![keep_sid, old_sid],
                )?;
                tx.execute("DELETE FROM usage WHERE session = ?1", [old_sid])?;
                tx.execute("DELETE FROM turns WHERE session = ?1", [old_sid])?;
                tx.execute("DELETE FROM sessions WHERE id = ?1", [old_sid])?;
            }
            Ok(())
        })
    }

    pub fn set_model(&self, sid: i64, model: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET model=?2 WHERE id=?1",
            params![sid, model],
        )?;
        Ok(())
    }

    pub fn set_effort(&self, sid: i64, effort: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET effort=?2 WHERE id=?1",
            params![sid, effort],
        )?;
        Ok(())
    }

    pub fn upsert_usage(&self, sid: i64, rec: &UsageRecord) -> Result<()> {
        self.with_savepoint(|tx| {
            tx.execute(
                "INSERT INTO usage(session, dedupe_key, ts_ms, model, input_uncached,
                               cache_read, cache_write, output, reasoning)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(session, dedupe_key) DO UPDATE SET
                ts_ms=excluded.ts_ms, model=excluded.model,
                input_uncached=excluded.input_uncached, cache_read=excluded.cache_read,
                cache_write=excluded.cache_write, output=excluded.output,
                reasoning=excluded.reasoning",
                params![
                    sid,
                    rec.dedupe_key,
                    rec.ts_ms,
                    rec.model,
                    i64::try_from(rec.usage.input_uncached)?,
                    i64::try_from(rec.usage.cache_read)?,
                    i64::try_from(rec.usage.cache_write)?,
                    i64::try_from(rec.usage.output)?,
                    i64::try_from(rec.usage.reasoning)?
                ],
            )?;
            Self::refresh_last_ms(tx, sid)?;
            Ok(())
        })
    }

    pub fn insert_quota(&self, snap: &QuotaSnapshot) -> Result<()> {
        self.with_savepoint(|tx| {
            for window in &snap.windows {
                tx.execute(
                    "INSERT INTO quota(provider, ts_ms, window_minutes, used_percent, resets_at_s)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(provider, ts_ms, window_minutes) DO NOTHING",
                    params![
                        snap.provider,
                        snap.ts_ms,
                        window.window_minutes,
                        window.used_percent,
                        window.resets_at_s
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Delete a provider's quota history and associated flags, returning the row count.
    pub fn forget_quota_provider(&self, provider: &str) -> Result<usize> {
        self.with_savepoint(|tx| {
            let rows = tx.execute("DELETE FROM quota WHERE provider = ?1", [provider])?;
            if rows > 0 {
                tx.execute(
                    "DELETE FROM settings WHERE instr(key, ?1) = 1 OR instr(key, ?2) = 1",
                    params![
                        format!("quota_limited:{provider}:"),
                        format!("quota_retired_warned:provider:{provider}:"),
                    ],
                )?;
            }
            Ok(rows)
        })
    }

    pub fn set_context(&self, sid: i64, ctx: &ContextSnapshot) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET ctx_ts_ms=?2, ctx_used=?3, ctx_window=COALESCE(?4, ctx_window)
             WHERE id=?1 AND (ctx_ts_ms IS NULL OR ctx_ts_ms <= ?2)",
            params![
                sid,
                ctx.ts_ms,
                i64::try_from(ctx.used_tokens)?,
                ctx.window_tokens.map(i64::try_from).transpose()?
            ],
        )?;
        Ok(())
    }

    pub fn insert_turn(&self, sid: i64, t: &TurnSummary) -> Result<()> {
        let role = match t.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let summary: String = t.summary.chars().take(200).collect();
        self.with_savepoint(|tx| {
            tx.execute(
                "INSERT INTO turns(session, byte_offset, ts_ms, role, summary)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(session, byte_offset) DO NOTHING",
                params![sid, i64::try_from(t.byte_offset)?, t.ts_ms, role, summary],
            )?;
            Self::refresh_last_ms(tx, sid)?;
            Ok(())
        })
    }

    pub(crate) fn with_savepoint<T>(
        &self,
        write: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        self.conn.execute_batch("SAVEPOINT agm_w")?;
        match write(&self.conn) {
            Ok(result) => {
                self.conn.execute_batch("RELEASE agm_w")?;
                Ok(result)
            }
            Err(error) => {
                self.conn
                    .execute_batch("ROLLBACK TO agm_w; RELEASE agm_w")?;
                Err(error)
            }
        }
    }

    /// Xóa dữ liệu suy ra từ log của một phiên (dùng khi tệp log bị thay và phải đọc lại từ đầu).
    pub fn reset_session(&self, sid: i64) -> Result<()> {
        self.with_savepoint(|tx| {
            tx.execute("DELETE FROM usage WHERE session=?1", [sid])?;
            tx.execute("DELETE FROM turns WHERE session=?1", [sid])?;
            tx.execute(
                "UPDATE sessions SET unknown_lines=0, bad_lines=0, last_ms=NULL,
                        ctx_ts_ms=NULL, ctx_used=NULL, ctx_window=NULL WHERE id=?1",
                [sid],
            )?;
            Ok(())
        })
    }

    fn refresh_last_ms(conn: &Connection, sid: i64) -> Result<()> {
        conn.execute(
            "UPDATE sessions SET last_ms=(
                SELECT MAX(ts_ms) FROM (
                    SELECT ts_ms FROM usage WHERE session=?1
                    UNION ALL SELECT ts_ms FROM turns WHERE session=?1
                )
             ) WHERE id=?1",
            [sid],
        )?;
        Ok(())
    }

    pub fn session_last_ts(&self, sid: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(ts_ms) FROM (
                SELECT ts_ms FROM usage WHERE session = ?1
                UNION ALL SELECT ts_ms FROM turns WHERE session = ?1
             )",
            [sid],
            |r| r.get(0),
        )?)
    }

    pub fn add_line_stats(&self, sid: i64, unknown: u64, bad: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET unknown_lines=unknown_lines+?2, bad_lines=bad_lines+?3 WHERE id=?1",
            params![sid, i64::try_from(unknown)?, i64::try_from(bad)?],
        )?;
        Ok(())
    }

    pub fn cursor(&self, path: &str) -> Result<Option<Cursor>> {
        Ok(self
            .conn
            .query_row(
                "SELECT path, offset, size, mtime_ms, head_hash FROM cursors WHERE path=?1",
                [path],
                |row| {
                    Ok(Cursor {
                        path: row.get(0)?,
                        offset: row.get::<_, i64>(1)? as u64,
                        size: row.get::<_, i64>(2)? as u64,
                        mtime_ms: row.get(3)?,
                        head_hash: row.get::<_, i64>(4)? as u64,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_cursor(&self, c: &Cursor) -> Result<()> {
        // SQLite integers are signed; preserve all 64 hash bits with a reversible cast.
        self.conn.execute(
            "INSERT INTO cursors(path, offset, size, mtime_ms, head_hash)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET offset=excluded.offset, size=excluded.size,
                mtime_ms=excluded.mtime_ms, head_hash=excluded.head_hash",
            params![
                c.path,
                i64::try_from(c.offset)?,
                i64::try_from(c.size)?,
                c.mtime_ms,
                c.head_hash as i64
            ],
        )?;
        Ok(())
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }
}
