use agmag::store::{HeadlessRun, MessageRow, NewRun, RunFilter, RunFinish, Store};
use rusqlite::params;

#[test]
fn v8_database_migrates_kinds_and_keeps_fts() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let kinds = [
        ("GIAO", "ASSIGN"),
        ("BÁO CÁO", "REPORT"),
        ("LỖI", "ERROR"),
        ("HỎI", "QUESTION"),
        ("CHẶN", "BLOCKED"),
        ("ĐẠT", "PASS"),
        ("CHƯA ĐẠT", "FAIL"),
    ];
    let store = Store::open(&path)?;
    let conn = store.conn();
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= 9 {
        conn.execute_batch(
            "DROP TABLE headless_runs;
             DROP INDEX idx_messages_run;
             DROP INDEX idx_messages_ts;
             ALTER TABLE messages DROP COLUMN run_id;",
        )?;
    }
    conn.execute_batch("PRAGMA user_version = 8;")?;
    for (index, (legacy, english)) in kinds.iter().enumerate() {
        let body = if *english == "REPORT" {
            "needle-abc"
        } else {
            "body"
        };
        conn.execute(
            "INSERT INTO messages (ts_ms, from_t, to_t, kind, text, status)
             VALUES (?1, 'worker', 'user', ?2, ?3, 'inbox')",
            params![index as i64, legacy, body],
        )?;
    }
    conn.execute_batch(
        "INSERT INTO inbox (ts_ms, terminal, source, kind, text, resolved_ms, reply) VALUES
         (1, 'worker', 'message', 'HỎI', '[HỎI] [ID a] q?', 3, 'yes'),
         (2, 'worker', 'message', 'HỎI', '[HỎI] [ID a] q?', NULL, NULL),
         (3, 'worker', 'message', 'HỎI', 'body [HỎI]', NULL, NULL),
         (4, 'worker', 'request', 'kill', 'kill worker?', NULL, NULL),
         (5, 'worker', 'request', 'HỎI', '[HỎI] [ID a] q?', NULL, NULL);",
    )?;
    let before = store.inbox(false)?;
    drop(store);

    let store = Store::open(&path)?;
    let conn = store.conn();
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
        agmag::store::SCHEMA_VERSION
    );
    let messages = store.messages(20)?;
    assert_eq!(messages.len(), kinds.len());
    for (message, (_, english)) in messages.iter().rev().zip(kinds) {
        assert_eq!(message.kind, english);
    }
    let mut expected = before;
    for row in &mut expected[..3] {
        row.kind = Some("QUESTION".into());
    }
    expected[0].text = "[QUESTION] [ID a] q?".into();
    expected[1].text = "[QUESTION] [ID a] q?".into();
    assert_eq!(store.inbox(false)?, expected);

    conn.execute(
        "INSERT INTO messages_fts(messages_fts, rank) VALUES ('integrity-check', 1)",
        [],
    )?;
    let report_id = messages.iter().find(|m| m.kind == "REPORT").unwrap().id;
    let mut search = conn.prepare("SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?1")?;
    for phrase in [r#""REPORT""#, r#""needle-abc""#] {
        let ids = search
            .query_map([phrase], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        assert_eq!(ids, [report_id]);
    }
    Ok(())
}

#[test]
fn v9_step_is_idempotent() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("agm.db");
    let mut store = Store::open(&path)?;
    assert_eq!(
        store
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
        agmag::store::SCHEMA_VERSION
    );
    store.conn().execute_batch(
        "INSERT INTO headless_runs (id, tool, worktree, parent, prompt, status, started_ms, updated_ms)
         VALUES (7, 'codex', 'worktree', 'user', 'prompt', 'running', 1, 1);
         INSERT INTO messages (ts_ms, from_t, to_t, kind, text, status, run_id)
         VALUES (2, 'run:7', 'user', 'REPORT', 'body', 'recorded', 7);
         INSERT INTO inbox (ts_ms, source, kind, text)
         VALUES (3, 'message', 'QUESTION', '[QUESTION] body');",
    )?;
    let messages = store.messages(10)?;
    let inbox = store.inbox(false)?;

    for _ in 0..2 {
        store.conn().execute_batch("PRAGMA user_version = 8;")?;
        drop(store);
        store = Store::open(&path)?;
        let conn = store.conn();
        for (sql, expected) in [
            ("PRAGMA user_version", agmag::store::SCHEMA_VERSION),
            (
                "SELECT count(*) FROM pragma_table_info('messages') WHERE name = 'run_id'",
                1,
            ),
            ("SELECT count(*) FROM headless_runs", 1),
            ("SELECT id FROM headless_runs", 7),
            ("SELECT run_id FROM messages", 7),
        ] {
            assert_eq!(
                conn.query_row(sql, [], |r| r.get::<_, i64>(0))?,
                expected,
                "{sql}"
            );
        }
        assert_eq!(store.messages(10)?, messages);
        assert_eq!(store.inbox(false)?, inbox);
    }
    Ok(())
}

#[test]
fn insert_and_finish_run() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let new = NewRun {
        tool: "codex".into(),
        model: Some("test-model".into()),
        worktree: "worktree".into(),
        plan: Some("plan.md".into()),
        task: Some("3".into()),
        title: Some("Schema v9".into()),
        batch: Some("b1".into()),
        parent: "orchestrator".into(),
        retake_of: Some(17),
        prompt: "full request\nsecond line".into(),
        log_path: Some("run.log".into()),
    };
    let filter = RunFilter::default();
    let now = filter.now_ms;
    let old = now - 86_400_001;
    let id = store.insert_run(&new, old)?;
    assert!(id > 0);
    assert_eq!(store.run(-1)?, None);
    let running = HeadlessRun {
        id,
        tool: new.tool.clone(),
        model: new.model.clone(),
        worktree: new.worktree.clone(),
        plan: new.plan.clone(),
        task: new.task.clone(),
        title: new.title.clone(),
        batch: new.batch.clone(),
        parent: new.parent.clone(),
        retake_of: new.retake_of,
        prompt: new.prompt.clone(),
        log_path: new.log_path.clone(),
        status: "running".into(),
        started_ms: old,
        updated_ms: old,
        ..Default::default()
    };
    assert_eq!(store.run(id)?, Some(running.clone()));

    let done = RunFinish {
        status: "done".into(),
        reason: Some("exit".into()),
        exit_code: Some(0),
        commit_sha: Some("abc1234".into()),
        tests_before: Some(7),
        tests_after: Some(11),
        detail: Some("gate output".into()),
    };
    assert!(store.finish_run(id, &done, now - 1)?);
    assert!(!store.finish_run(id, &done, now)?);
    assert_eq!(
        store.run(id)?,
        Some(HeadlessRun {
            status: done.status.clone(),
            reason: done.reason.clone(),
            exit_code: done.exit_code,
            commit_sha: done.commit_sha.clone(),
            tests_before: done.tests_before,
            tests_after: done.tests_after,
            detail: done.detail.clone(),
            finished_ms: Some(now - 1),
            updated_ms: now - 1,
            ..running
        })
    );

    let old_done = store.insert_run(&new, old - 3)?;
    assert!(store.finish_run(old_done, &done, old)?);
    let old_running = store.insert_run(&new, old - 2)?;
    let other = NewRun {
        batch: Some("b2".into()),
        task: Some("4".into()),
        ..new
    };
    let newest = store.insert_run(&other, now)?;
    let ids = |filter: &RunFilter| -> anyhow::Result<Vec<i64>> {
        Ok(store.runs(filter)?.into_iter().map(|run| run.id).collect())
    };
    assert_eq!(ids(&filter)?, [newest, id, old_running]);
    assert_eq!(
        ids(&RunFilter {
            batch: Some("b1".into()),
            ..filter.clone()
        })?,
        [id, old_running]
    );
    assert_eq!(
        ids(&RunFilter {
            task: Some("3".into()),
            all: true,
            ..filter.clone()
        })?,
        [id, old_running, old_done]
    );
    assert_eq!(ids(&RunFilter { limit: 1, ..filter })?, [newest]);
    Ok(())
}

#[test]
fn run_messages_round_trip() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let new = NewRun {
        tool: "codex".into(),
        worktree: "worktree".into(),
        parent: "user".into(),
        prompt: "test".into(),
        ..Default::default()
    };
    let run_id = store.insert_run(&new, 0)?;
    let other_run_id = store.insert_run(&new, 0)?;
    let mut report = MessageRow {
        ts_ms: 2,
        from: format!("run:{run_id}"),
        to: "user".into(),
        kind: "REPORT".into(),
        task: Some("3".into()),
        text: "run message".into(),
        status: "recorded".into(),
        detail: Some("worker output".into()),
        ..Default::default()
    };
    report.id = store.add_run_message(&report, run_id)?;
    let mut assign = MessageRow {
        ts_ms: 1,
        kind: "ASSIGN".into(),
        ..report.clone()
    };
    assign.id = store.add_run_message(&assign, run_id)?;
    let other_id = store.add_run_message(&report, other_run_id)?;
    let ordinary_id = store.add_message(&report)?;

    assert_eq!(
        store.messages_for_run(run_id)?,
        [assign.clone(), report.clone()]
    );
    assert_eq!(store.messages_for_run(other_run_id)?[0].id, other_id);
    assert_eq!(
        store
            .messages(10)?
            .into_iter()
            .map(|m| m.id)
            .collect::<Vec<_>>(),
        [ordinary_id, other_id, assign.id, report.id]
    );
    Ok(())
}
