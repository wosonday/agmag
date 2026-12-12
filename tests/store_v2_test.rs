use agmag::model::{ContextSnapshot, Source};

#[test]
fn opening_migrated_db_does_not_wait_for_write_lock() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    drop(Store::open(&path)?);
    // Daemon đang giữ khóa ghi: lệnh CLI chỉ đọc mở CSDL đã ở v3 phải không phải chờ/lỗi "database is locked".
    let daemon = rusqlite::Connection::open(&path)?;
    daemon.execute_batch("BEGIN IMMEDIATE;")?;
    let t0 = std::time::Instant::now();
    let store = Store::open(&path)?;
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(1),
        "mở CSDL mất {:?}",
        t0.elapsed()
    );
    let v: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(v, agmag::store::SCHEMA_VERSION);
    let has_effort: bool = store.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'effort')",
        [],
        |r| r.get(0),
    )?;
    assert!(has_effort);
    daemon.execute_batch("ROLLBACK;")?;
    Ok(())
}
use agmag::history::{LogQuery, search};
use agmag::store::{BudgetRow, MessageRow, Store, TerminalRow};

#[test]
fn delegated_grant_roundtrip_revoke_and_expiry() -> anyhow::Result<()> {
    use agmag::store::ApprovalGrant;

    let store = Store::open_in_memory()?;
    let grant = ApprovalGrant {
        id: 0,
        lane: Some("lane-a".into()),
        task: Some("task-a".into()),
        action: "continue_review".into(),
        approved_by: "user".into(),
        approved_ms: 100,
        expires_ms: Some(1000),
        revoked_ms: None,
        reason: "approved for task".into(),
    };
    store.add_approval_grant(&grant)?;
    assert!(
        store
            .approval_grant("lane-a", "task-a", "continue_review", 500)?
            .is_some()
    );
    assert!(
        store
            .approval_grant("lane-a", "task-a", "continue_review", 1001)?
            .is_none()
    );
    let active = store.approval_grants(true, 500)?;
    assert_eq!(active.len(), 1);
    store.revoke_approval_grant("lane-a", "task-a", "continue_review", 600)?;
    assert!(
        store
            .approval_grant("lane-a", "task-a", "continue_review", 500)?
            .is_none()
    );
    assert!(store.approval_grants(true, 500)?.is_empty());
    Ok(())
}

#[test]
fn revoke_approval_grant_reports_matched_row_count() -> anyhow::Result<()> {
    use agmag::store::ApprovalGrant;

    let store = Store::open_in_memory()?;
    for lane in ["lane-a", "lane-b"] {
        store.add_approval_grant(&ApprovalGrant {
            lane: Some(lane.into()),
            task: Some("task-a".into()),
            action: "spawn_worker".into(),
            approved_by: "user".into(),
            approved_ms: 100,
            reason: "test".into(),
            ..Default::default()
        })?;
    }
    assert_eq!(
        store.revoke_approval_grant("lane-a", "task-a", "spawn_worker", 200)?,
        1
    );
    assert_eq!(
        store.revoke_approval_grant("lane-a", "task-a", "spawn_worker", 300)?,
        0
    );
    assert_eq!(
        store.revoke_approval_grant("lane-z", "task-a", "spawn_worker", 300)?,
        0
    );
    assert!(
        store
            .approval_grant("lane-a", "task-a", "spawn_worker", 500)?
            .is_none()
    );
    assert!(
        store
            .approval_grant("lane-b", "task-a", "spawn_worker", 500)?
            .is_some()
    );
    Ok(())
}

fn term(addr: &str) -> TerminalRow {
    TerminalRow {
        address: addr.into(),
        name: Some(format!("w-{addr}")),
        app: Some("opencode".into()),
        cwd: Some(r"D:\Dự án\wt".into()),
        state: "live".into(),
        created_ms: 1000,
        ..Default::default()
    }
}

#[test]
fn migrates_v1_to_v2() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    {
        let c = rusqlite::Connection::open(&path)?;
        c.execute_batch(include_str!("../src/store/schema.sql"))?;
        c.execute_batch("PRAGMA user_version = 1;")?;
    }
    let store = Store::open(&path)?;
    let v: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(v, agmag::store::SCHEMA_VERSION);
    let has_effort: bool = store.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'effort')",
        [],
        |r| r.get(0),
    )?;
    assert!(has_effort);
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM inbox", [], |r| r.get(0))?;
    assert_eq!(n, 0);
    Ok(())
}

#[test]
fn migrates_v2_to_v3_idempotently() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    {
        let c = rusqlite::Connection::open(&path)?;
        c.execute_batch(include_str!("../src/store/schema.sql"))?;
        c.execute_batch(include_str!("../src/store/schema_v2.sql"))?;
        c.execute_batch("PRAGMA user_version = 2;")?;
    }
    let store = Store::open(&path)?;
    let v: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(v, agmag::store::SCHEMA_VERSION);
    let has_effort: bool = store.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'effort')",
        [],
        |r| r.get(0),
    )?;
    assert!(has_effort);
    drop(store);
    // Mở lại lần hai không lỗi cột trùng.
    let store2 = Store::open(&path)?;
    let t_cols: i64 = store2.conn().query_row(
        "SELECT COUNT(*) FROM pragma_table_info('terminals') WHERE name IN ('handoff_state', 'managed', 'launch_spec')",
        [],
        |r| r.get(0),
    )?;
    let r_cols: i64 = store2.conn().query_row(
        "SELECT COUNT(*) FROM pragma_table_info('rotations') WHERE name IN ('app', 'cwd', 'handoff_path', 'handoff_ms', 'linked_ms')",
        [],
        |r| r.get(0),
    )?;
    assert_eq!((t_cols, r_cols), (3, 5));
    Ok(())
}

#[test]
fn migrates_v4_to_latest_and_keeps_v4_data() -> anyhow::Result<()> {
    use agmag::store::ApprovalGrant;

    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    {
        let c = rusqlite::Connection::open(&path)?;
        c.execute_batch(include_str!("../src/store/schema.sql"))?;
        c.execute_batch(include_str!("../src/store/schema_v2.sql"))?;
        c.execute_batch(include_str!("../src/store/schema_v3.sql"))?;
        // v4 = v3 + cột `effort` trên sessions (xem Store::initialize).
        c.execute_batch(
            "ALTER TABLE sessions ADD COLUMN effort TEXT;
             PRAGMA user_version = 4;
             INSERT INTO sessions(source, path, effort) VALUES ('codex', 'v4-kept.jsonl', 'high');",
        )?;
        let has_grants: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'approval_grants')",
            [],
            |r| r.get(0),
        )?;
        assert!(!has_grants, "schema v4 không được có approval_grants");
    }
    let store = Store::open(&path)?;
    let v: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(v, agmag::store::SCHEMA_VERSION);
    let has_table: bool = store.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'approval_grants')",
        [],
        |r| r.get(0),
    )?;
    let has_index: bool = store.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'approval_grants_lookup')",
        [],
        |r| r.get(0),
    )?;
    assert!(has_table && has_index, "v5 phải có bảng và index approval");
    let (kept_path, effort): (String, String) =
        store
            .conn()
            .query_row("SELECT path, effort FROM sessions", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    assert_eq!(kept_path, "v4-kept.jsonl");
    assert_eq!(effort, "high");
    let id = store.add_approval_grant(&ApprovalGrant {
        lane: Some("lane-a".into()),
        task: Some("task-a".into()),
        action: "spawn_worker".into(),
        approved_by: "user".into(),
        approved_ms: 10,
        reason: "after migration".into(),
        ..Default::default()
    })?;
    assert_eq!(
        store
            .approval_grant("lane-a", "task-a", "spawn_worker", 100)?
            .map(|g| g.id),
        Some(id)
    );
    Ok(())
}

#[test]
fn migrates_v5_to_v6_and_keeps_v5_data() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    {
        let c = rusqlite::Connection::open(&path)?;
        c.execute_batch(include_str!("../src/store/schema.sql"))?;
        c.execute_batch(include_str!("../src/store/schema_v2.sql"))?;
        c.execute_batch(include_str!("../src/store/schema_v3.sql"))?;
        c.execute_batch("ALTER TABLE sessions ADD COLUMN effort TEXT;")?;
        c.execute_batch(include_str!("../src/store/schema_v5.sql"))?;
        c.execute_batch(
            "PRAGMA user_version = 5;
             INSERT INTO sessions(source, path, effort) VALUES ('codex', 'v5-kept.jsonl', 'high');
             INSERT INTO actions(ts_ms, actor, kind, target, detail, ok)
                 VALUES (10, 'user', 'spawn', 't1', 'v5-kept-action', 1);
             INSERT INTO approval_grants(lane, task, action, approved_by, approved_ms, reason)
                 VALUES ('lane-a', 'task-a', 'spawn_worker', 'user', 10, 'v5-kept-grant');",
        )?;
        let has_runs: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'task_runs')",
            [],
            |r| r.get(0),
        )?;
        assert!(!has_runs);
    }
    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    for (kind, name) in [
        ("table", "task_runs"),
        ("index", "idx_task_runs_state"),
        ("index", "idx_actions_ts"),
        ("index", "idx_messages_task"),
    ] {
        let exists: bool = store.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
            [kind, name],
            |r| r.get(0),
        )?;
        assert!(exists, "missing {kind} {name}");
    }
    let session: (String, String, String) =
        store
            .conn()
            .query_row("SELECT source, path, effort FROM sessions", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
    assert_eq!(
        session,
        ("codex".into(), "v5-kept.jsonl".into(), "high".into())
    );
    let action: (i64, String, String, String, String, i64) = store.conn().query_row(
        "SELECT ts_ms, actor, kind, target, detail, ok FROM actions",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    assert_eq!(
        action,
        (
            10,
            "user".into(),
            "spawn".into(),
            "t1".into(),
            "v5-kept-action".into(),
            1
        )
    );
    let grants = store.approval_grants(false, 100)?;
    assert_eq!(grants.len(), 1);
    let grant = &grants[0];
    assert_eq!(grant.lane.as_deref(), Some("lane-a"));
    assert_eq!(grant.task.as_deref(), Some("task-a"));
    assert_eq!(grant.action, "spawn_worker");
    assert_eq!(grant.approved_by, "user");
    assert_eq!(grant.approved_ms, 10);
    assert_eq!(grant.reason, "v5-kept-grant");
    Ok(())
}

#[test]
fn v6_open_is_idempotent() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    drop(Store::open(&path)?);
    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    Ok(())
}

#[test]
fn migrates_v6_to_v7_and_keeps_task_runs() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let store = Store::open(&path)?;
    let row = agmag::store::TaskRun {
        task_id: "abc".into(),
        repo_cwd: "D:/repo".into(),
        worktree_path: "D:/repo.wt/abc".into(),
        branch: "feat/abc".into(),
        base_sha: "base".into(),
        tier: "mid".into(),
        state: "working".into(),
        ..Default::default()
    };
    store.insert_task_run(&row)?;
    store.conn().execute_batch(
        "ALTER TABLE task_runs DROP COLUMN gate_shell;
         ALTER TABLE task_runs DROP COLUMN docs_done;
         ALTER TABLE task_runs DROP COLUMN review_ref;
         ALTER TABLE task_runs DROP COLUMN branch_entry;
         PRAGMA user_version = 6;",
    )?;
    drop(store);

    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    for col in ["gate_shell", "docs_done", "review_ref", "branch_entry"] {
        let exists: bool = store.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('task_runs') WHERE name = ?1)",
            [col],
            |r| r.get(0),
        )?;
        assert!(exists, "missing column {col}");
    }
    let got = store.task_run("abc")?.expect("row kept");
    assert_eq!(got.branch, "feat/abc");
    assert!(!got.docs_done);
    assert_eq!(got.gate_shell, None);
    assert_eq!(got.review_ref, None);
    assert_eq!(got.branch_entry, None);
    Ok(())
}

#[test]
fn v10_database_migrates_with_null_files_allowed() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let store = Store::open(&path)?;
    store.insert_task_run(&agmag::store::TaskRun {
        task_id: "abc".into(),
        state: "gate_checking".into(),
        ..Default::default()
    })?;
    store.conn().execute_batch(
        "ALTER TABLE task_runs DROP COLUMN files_allowed;
         PRAGMA user_version = 10;",
    )?;
    drop(store);

    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    let run = store.task_run("abc")?.expect("v10 run kept");
    assert_eq!(run.state, "gate_checking");
    assert_eq!(run.files_allowed, None);
    Ok(())
}

#[test]
fn migrates_v13_to_v14_adds_provider_wait_columns() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let store = Store::open(&path)?;
    store.insert_task_run(&agmag::store::TaskRun {
        task_id: "abc".into(),
        state: "spawning".into(),
        ..Default::default()
    })?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, state, updated_ms) VALUES ('t1', 'pending', 1)",
        [],
    )?;
    store.conn().execute_batch(
        "ALTER TABLE task_runs DROP COLUMN provider_wait_ms;
         ALTER TABLE rotations DROP COLUMN provider_wait_ms;
         PRAGMA user_version = 13;",
    )?;
    drop(store);

    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    let rotation_clock: Option<i64> = store.conn().query_row(
        "SELECT provider_wait_ms FROM rotations WHERE old_terminal = 't1' AND state = 'pending'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(rotation_clock, None);
    let run = store.task_run("abc")?.unwrap();
    assert_eq!(run.state, "spawning");
    assert_eq!(run.provider_wait_ms, None);
    Ok(())
}

#[test]
fn migrates_v7_to_v8_indexes_existing_rows() -> anyhow::Result<()> {
    use rusqlite::params;

    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let store = Store::open(&path)?;
    store.conn().execute(
        "INSERT INTO actions (ts_ms, actor, kind, target, detail, ok)
         VALUES (1, 't1', 'spawn', 'w1', 'legacy needle', 1)",
        params![],
    )?;
    store.conn().execute(
        "INSERT INTO messages (ts_ms, from_t, to_t, kind, task, text, status, detail)
         VALUES (2, 'w1', 'user', 'BÁO CÁO', NULL, 'legacy needle', 'inbox', NULL)",
        params![],
    )?;
    store.conn().execute_batch(
        "DROP TRIGGER actions_fts_ai;
         DROP TRIGGER actions_fts_ad;
         DROP TRIGGER actions_fts_au;
         DROP TRIGGER messages_fts_ai;
         DROP TRIGGER messages_fts_ad;
         DROP TRIGGER messages_fts_au;
         DROP TABLE actions_fts;
         DROP TABLE messages_fts;
         PRAGMA user_version = 7;",
    )?;
    drop(store);

    let store = Store::open(&path)?;
    let version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |r| r.get(0))?;
    assert_eq!(version, agmag::store::SCHEMA_VERSION);
    let hits = search(
        &store,
        &LogQuery {
            grep: Some("needle".into()),
            limit: 50,
            ..Default::default()
        },
    )?;
    assert_eq!(hits.len(), 2, "{hits:?}");
    Ok(())
}

#[test]
fn terminal_roundtrip_and_status() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut t = term("t7");
    t.labels.insert("agm.task".into(), "login-7".into());
    store.upsert_terminal(&t)?;
    store.set_terminal_status(
        "t7",
        Some("blocked"),
        Some("question"),
        Some("Chạy test?"),
        3,
        2000,
    )?;
    let got = store.terminal("t7")?.unwrap();
    assert_eq!(got.cwd.as_deref(), Some(r"D:\Dự án\wt"));
    assert_eq!(got.labels["agm.task"], "login-7");
    assert_eq!(
        (got.status.as_deref(), got.kind.as_deref(), got.turn),
        (Some("blocked"), Some("question"), 3)
    );
    store.finish_terminal("t7", Some(0), 3000)?;
    assert_eq!(store.terminal("t7")?.unwrap().state, "finished");
    assert!(store.terminals(true)?.is_empty());
    assert_eq!(store.terminals(false)?.len(), 1);
    Ok(())
}

#[test]
fn inbox_open_dedupes() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let a = store.open_inbox(Some("t7"), "blocked", Some("question"), "Chạy test?", 1)?;
    let b = store.open_inbox(Some("t7"), "blocked", Some("question"), "Chạy test?", 2)?;
    assert!(a.is_some() && b.is_none());
    assert_eq!(store.inbox(true)?.len(), 1);
    store.resolve_inbox_for_terminal("t7", "blocked", 3)?;
    assert!(store.inbox(true)?.is_empty());
    // Đã đóng thì cùng nội dung được mở lại.
    assert!(
        store
            .open_inbox(Some("t7"), "blocked", Some("question"), "Chạy test?", 4)?
            .is_some()
    );
    let id = store.inbox(true)?[0].id;
    store.resolve_inbox(id, Some("có"), 5)?;
    assert_eq!(
        store
            .inbox(false)?
            .iter()
            .filter(|r| r.reply.as_deref() == Some("có"))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn message_roundtrip() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let id = store.add_message(&MessageRow {
        ts_ms: 10,
        from: "codex-mgr".into(),
        to: "w-a-1".into(),
        kind: "GIAO".into(),
        task: Some("a".into()),
        text: "làm t1".into(),
        status: "queued".into(),
        ..Default::default()
    })?;
    store.set_message_status(id, "sent", Some("turn 4"))?;
    let m = &store.messages(10)?[0];
    assert_eq!(
        (m.status.as_str(), m.detail.as_deref(), m.text.as_str()),
        ("sent", Some("turn 4"), "làm t1")
    );
    Ok(())
}

#[test]
fn settings_budgets_actions() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    assert_eq!(store.setting("policy")?, None);
    store.set_setting("policy", "off")?;
    assert_eq!(store.setting("policy")?.as_deref(), Some("off"));
    store.set_budget(&BudgetRow {
        scope: "task:a".into(),
        unit: "tokens".into(),
        soft: 100.0,
        hard: 200.0,
        action: "notify".into(),
    })?;
    store.set_budget(&BudgetRow {
        scope: "task:a".into(),
        unit: "tokens".into(),
        soft: 150.0,
        hard: 300.0,
        action: "notify".into(),
    })?;
    assert_eq!(store.budgets()?.len(), 1);
    assert_eq!(store.budgets()?[0].soft, 150.0);
    assert!(store.rm_budget("task:a")?);
    store.log_action("user", "kill", "t7", "lý do", true, 9)?;
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM actions", [], |r| r.get(0))?;
    assert_eq!(n, 1);
    Ok(())
}

#[test]
fn context_keeps_known_window() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let sid = store.session_id_for_path(Source::Claude, "a.jsonl")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 10,
            window_tokens: Some(1000),
        },
    )?;
    // Lần quét log sau không biết cửa sổ (None) — không được xóa giá trị hook đã ghi.
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 2,
            used_tokens: 20,
            window_tokens: None,
        },
    )?;
    let w: Option<i64> = store
        .conn()
        .query_row("SELECT ctx_window FROM sessions", [], |r| r.get(0))?;
    assert_eq!(w, Some(1000));
    Ok(())
}

#[test]
fn link_terminal_to_session() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&term("t9"))?;
    let sid = store.session_id_for_path(Source::OpenCode, "opencode://ses_a")?;
    store.link_terminal("t9", sid, "auto")?;
    let t = store.terminal("t9")?.unwrap();
    assert_eq!(
        (t.session, t.link_source.as_deref()),
        (Some(sid), Some("auto"))
    );
    // upsert lại (sự kiện mới) không được xóa liên kết.
    store.upsert_terminal(&term("t9"))?;
    assert_eq!(store.terminal("t9")?.unwrap().session, Some(sid));
    Ok(())
}

#[test]
fn migration_normalizes_v1_path_keys() -> anyhow::Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    {
        let c = rusqlite::Connection::open(&path)?;
        c.execute_batch(include_str!("../src/store/schema.sql"))?;
        c.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO sessions(source, path) VALUES ('codex', 'C:/Users/A/Rollout-1.jsonl'), ('opencode', 'opencode://ses_X');
             INSERT INTO cursors VALUES ('C:/Users/A/Rollout-1.jsonl', 10, 10, 0, 0);",
        )?;
    }
    let store = Store::open(&path)?;
    let p: Vec<String> = store
        .conn()
        .prepare("SELECT path FROM sessions ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    assert_eq!(p, [r"c:\users\a\rollout-1.jsonl", "opencode://ses_X"]);
    assert!(store.cursor(r"c:\users\a\rollout-1.jsonl")?.is_some());
    Ok(())
}

#[test]
fn terminal_lookup_prefers_exact_address_and_keeps_labels() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut a = term("t1");
    a.name = Some("t2".into()); // tên trùng địa chỉ của terminal khác
    a.labels.insert("agm.task".into(), "x".into());
    store.upsert_terminal(&a)?;
    store.upsert_terminal(&term("t2"))?;
    assert_eq!(store.terminal("t2")?.unwrap().address, "t2");
    // Sự kiện sau không mang nhãn → không được xóa nhãn đã có.
    let mut again = term("t1");
    again.labels.clear();
    store.upsert_terminal(&again)?;
    assert_eq!(
        store
            .terminal("t1")?
            .unwrap()
            .labels
            .get("agm.task")
            .map(String::as_str),
        Some("x")
    );
    Ok(())
}
