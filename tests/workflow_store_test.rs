use agmag::store::{MessageRow, SCHEMA_VERSION, Store, TaskRun};

#[test]
fn audit_receipt_migrates_v9_and_round_trips() -> anyhow::Result<()> {
    use agmag::workflow::receipt::AuditReceipt;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("store.db");
    let row = TaskRun {
        files_allowed: None,
        ..run("abc")
    };
    {
        let store = Store::open(&path)?;
        store.insert_task_run(&row)?;
        store.conn().execute_batch(
            "DROP TABLE IF EXISTS audit_receipts;
             ALTER TABLE task_runs DROP COLUMN files_allowed;
             PRAGMA user_version = 9;",
        )?;
    }
    let store = Store::open(&path)?;
    assert_eq!(store.task_run("abc")?, Some(row));
    assert_eq!(
        store
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
        SCHEMA_VERSION
    );
    assert_eq!(store.audit_receipt("abc")?, None);
    let mut receipt = AuditReceipt {
        task_id: "abc".into(),
        head_sha: "head".into(),
        base_sha: "base".into(),
        config_hash: "cbf29ce484222325".into(),
        guard_ok: true,
        gate_exit: 0,
        finished_ms: 123,
    };
    store.save_audit_receipt(&receipt)?;
    assert_eq!(store.audit_receipt("abc")?, Some(receipt.clone()));
    receipt.head_sha = "new-head".into();
    receipt.finished_ms = 456;
    store.save_audit_receipt(&receipt)?;
    assert_eq!(store.audit_receipt("abc")?, Some(receipt));
    store.delete_task_run("abc")?;
    assert_eq!(store.audit_receipt("abc")?, None);
    Ok(())
}

fn run(task_id: &str) -> TaskRun {
    TaskRun {
        task_id: task_id.into(),
        repo_cwd: "D:/repo".into(),
        task_file: Some("D:/repo/.agents/tasks/abc.md".into()),
        worktree_path: "D:/repo.wt/abc".into(),
        branch: "feat/abc".into(),
        base_sha: "base-sha".into(),
        tier: "mid".into(),
        attempt: 2,
        tier_failures: 1,
        review_rounds: 3,
        state: "queued".into(),
        paused_from: Some("working".into()),
        terminal: Some("t1".into()),
        stage_terminal: Some("t2".into()),
        spawn_role: Some("worker".into()),
        spawn_name: Some("wf-abc-w4".into()),
        spawn_seq: 4,
        manager: Some("ceo".into()),
        gate_cmd: "cargo test --offline".into(),
        review_tpl: Some("reviewer".into()),
        docs_tpl: Some("docs".into()),
        head_sha: Some("head-sha".into()),
        last_error: Some("gate failed".into()),
        brief_extra: Some("retry this".into()),
        msg_seen_id: 5,
        stage_ms: 600,
        created_ms: 700,
        updated_ms: 800,
        gate_shell: None,
        docs_done: false,
        review_ref: None,
        branch_entry: None,
        files_allowed: Some("src/, tests/*.rs".into()),
        ..Default::default()
    }
}

#[test]
fn migration_v11_to_v12_defaults() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("store.db");
    let row = run("abc");
    {
        let store = Store::open(&path)?;
        store.insert_task_run(&row)?;
        store.conn().execute_batch(
            "ALTER TABLE task_runs DROP COLUMN retire_pending;
             ALTER TABLE task_runs DROP COLUMN gate_sha;
             ALTER TABLE task_runs DROP COLUMN review_cap_extra;
             PRAGMA user_version = 11;",
        )?;
    }
    for _ in 0..2 {
        let store = Store::open(&path)?;
        assert_eq!(
            store
                .conn()
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
            SCHEMA_VERSION
        );
        assert_eq!(store.task_run("abc")?, Some(row.clone()));
        assert_eq!(store.conn().query_row(
            "SELECT retire_pending, gate_sha, review_cap_extra FROM task_runs WHERE task_id = 'abc'",
            [],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?)),
        )?, (None, None, 0));
    }
    {
        let store = Store::open(&path)?;
        store.conn().execute_batch(
            "ALTER TABLE task_runs DROP COLUMN retire_pending;
             UPDATE task_runs SET gate_sha = 'gated-head', review_cap_extra = 1;
             PRAGMA user_version = 11;",
        )?;
    }
    let store = Store::open(&path)?;
    assert_eq!(
        store.task_run("abc")?,
        Some(TaskRun {
            gate_sha: Some("gated-head".into()),
            review_cap_extra: 1,
            ..row
        })
    );
    Ok(())
}

#[test]
fn v12_db_migrates_with_empty_lane_receipts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("store.db");
    let row = run("abc");
    {
        let store = Store::open(&path)?;
        store.insert_task_run(&row)?;
        store.conn().execute_batch(
            "DROP TABLE IF EXISTS lane_receipts;
             PRAGMA user_version = 12;",
        )?;
    }

    for _ in 0..2 {
        let store = Store::open(&path)?;
        assert_eq!(
            store
                .conn()
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
            SCHEMA_VERSION
        );
        let receipt_count: i64 =
            store
                .conn()
                .query_row("SELECT COUNT(*) FROM lane_receipts", [], |r| r.get(0))?;
        assert_eq!(receipt_count, 0);
        assert_eq!(store.task_run("abc")?, Some(row.clone()));
    }
    Ok(())
}

#[test]
fn lane_receipt_round_trip_and_upsert() -> anyhow::Result<()> {
    use agmag::workflow::receipt::LaneReceipt;

    let store = Store::open_in_memory()?;
    let passing = LaneReceipt {
        entry: "repo/manual".into(),
        task_id: Some("manual-task".into()),
        worktree: "D:/repo.wt/manual".into(),
        head_sha: "head".into(),
        base_sha: "base".into(),
        gate_cmd: "cargo test --offline".into(),
        config_hash: "cbf29ce484222325".into(),
        guard_ok: true,
        gate_exit: 0,
        finished_ms: 4_000_000_123,
    };
    store.save_lane_receipt(&passing)?;
    assert_eq!(store.lane_receipt(&passing.entry)?, Some(passing.clone()));

    let other = LaneReceipt {
        entry: "repo/other".into(),
        ..passing.clone()
    };
    store.save_lane_receipt(&other)?;

    let failing = LaneReceipt {
        entry: passing.entry,
        task_id: None,
        worktree: "D:/repo.wt/next".into(),
        head_sha: "new-head".into(),
        base_sha: "new-base".into(),
        gate_cmd: "cargo clippy".into(),
        config_hash: "0123456789abcdef".into(),
        guard_ok: false,
        gate_exit: 1,
        finished_ms: 4_000_000_456,
    };
    store.save_lane_receipt(&failing)?;
    assert_eq!(store.lane_receipt(&failing.entry)?, Some(failing));
    assert_eq!(store.lane_receipt(&other.entry)?, Some(other));
    Ok(())
}

#[test]
fn lane_receipt_missing_entry_is_none() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    assert_eq!(store.lane_receipt("repo/missing")?, None);
    Ok(())
}

#[test]
fn insert_get_roundtrip() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    assert_eq!(store.task_run("missing")?, None);
    let row = run("abc");
    store.insert_task_run(&row)?;
    assert_eq!(store.task_run("abc")?, Some(row));
    Ok(())
}

#[test]
fn duplicate_insert_fails() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let row = run("abc");
    store.insert_task_run(&row)?;
    let mut duplicate = row.clone();
    duplicate.state = "cancelled".into();
    assert!(store.insert_task_run(&duplicate).is_err());
    assert_eq!(store.task_run("abc")?, Some(row));
    Ok(())
}

#[test]
fn task_runs_active_only_filters_final_states() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut queued = run("queued");
    queued.created_ms = 20;
    let mut paused = run("paused");
    paused.state = "paused".into();
    paused.created_ms = 10;
    let mut ready = run("ready");
    ready.state = "ready".into();
    ready.created_ms = 30;
    let mut cancelled = run("cancelled");
    cancelled.state = "cancelled".into();
    cancelled.created_ms = 30;
    for row in [&ready, &queued, &cancelled, &paused] {
        store.insert_task_run(row)?;
    }
    assert_eq!(store.task_runs(true)?, vec![paused.clone(), queued.clone()]);
    assert_eq!(
        store.task_runs(false)?,
        vec![paused, queued, cancelled, ready]
    );
    Ok(())
}

#[test]
fn cas_updates_only_when_state_matches() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let row = run("abc");
    store.insert_task_run(&row)?;
    // Clear the nullable stage columns while preserving the scope captured at submit.
    let changed = TaskRun {
        task_id: "abc".into(),
        state: "spawning".into(),
        created_ms: 700,
        ..Default::default()
    };
    assert!(store.cas_task_run(&changed, "queued")?);
    let expected = TaskRun {
        files_allowed: row.files_allowed,
        ..changed
    };
    assert_eq!(store.task_run("abc")?, Some(expected.clone()));
    let mut stale = run("abc");
    stale.state = "cancelled".into();
    assert!(!store.cas_task_run(&stale, "queued")?);
    assert_eq!(store.task_run("abc")?, Some(expected));
    assert!(!store.cas_task_run(&run("missing"), "queued")?);
    Ok(())
}

#[test]
fn cas_never_changes_created_ms_or_task_id() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let original = run("abc");
    store.insert_task_run(&original)?;
    let mut changed = original.clone();
    changed.created_ms = 999;
    changed.state = "spawning".into();
    assert!(store.cas_task_run(&changed, "queued")?);
    changed.created_ms = original.created_ms;
    assert_eq!(store.task_run("abc")?, Some(changed.clone()));
    changed.task_id = "different".into();
    assert!(!store.cas_task_run(&changed, "spawning")?);
    assert_eq!(store.task_run("different")?, None);
    assert_eq!(store.task_run("abc")?.unwrap().task_id, "abc");
    Ok(())
}

#[test]
fn new_columns_round_trip_and_cas() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut row = run("abc");
    row.gate_shell = Some("pwsh".into());
    row.docs_done = true;
    row.review_ref = Some(".agents/reviews/abc-1.md@0123456789ab".into());
    row.branch_entry = Some("repo/abc".into());
    row.retire_pending = Some("t2".into());
    row.gate_sha = Some("gated-head".into());
    row.review_cap_extra = 1;
    store.insert_task_run(&row)?;
    assert_eq!(store.task_run("abc")?, Some(row.clone()));

    let mut changed = row.clone();
    changed.state = "spawning".into();
    changed.gate_shell = Some("cmd".into());
    changed.docs_done = false;
    changed.review_ref = Some(".agents/reviews/abc-2.md@abcdef012345".into());
    changed.branch_entry = Some("repo/other".into());
    changed.retire_pending = None;
    changed.gate_sha = Some("regated-head".into());
    changed.review_cap_extra = 2;
    assert!(store.cas_task_run(&changed, "queued")?);
    assert_eq!(store.task_run("abc")?, Some(changed));
    Ok(())
}

#[test]
fn max_message_id_and_messages_from_since() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    assert_eq!(store.max_message_id()?, 0);
    let mut messages = Vec::new();
    for (i, from) in ["t1", "w-a", "t1", "t2"].iter().enumerate() {
        let mut message = MessageRow {
            ts_ms: 100 - i as i64,
            from: (*from).into(),
            to: "t1".into(),
            kind: "BÁO CÁO".into(),
            task: Some("abc".into()),
            text: format!("report {i}"),
            status: "sent".into(),
            detail: Some("detail".into()),
            ..Default::default()
        };
        message.id = store.add_message(&message)?;
        messages.push(message);
    }
    assert_eq!(store.max_message_id()?, 4);
    assert_eq!(
        store.messages_from_since(&["t1".into(), "w-a".into()], 1)?,
        vec![messages[1].clone(), messages[2].clone()]
    );
    assert!(store.messages_from_since(&[], 0)?.is_empty());
    assert!(store.messages_from_since(&["t1".into()], 4)?.is_empty());
    assert!(
        store
            .messages_from_since(&["t1') OR 1=1 --".into()], 0)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn answered_since_rules() -> anyhow::Result<()> {
    let msg = |from: &str, to: &str| MessageRow {
        ts_ms: 100,
        from: from.into(),
        to: to.into(),
        kind: "BÁO CÁO".into(),
        status: "sent".into(),
        ..Default::default()
    };

    let store = Store::open_in_memory()?;
    let watermark = store.add_message(&msg("ceo", "t1"))?;
    assert!(store.answered_since(&["t1".into()], watermark - 1, 0)?);
    assert!(!store.answered_since(&["t1".into()], watermark, 0)?);

    // A message that never reached the terminal (send failed or still queued) is no answer.
    for status in ["failed", "queued"] {
        let store = Store::open_in_memory()?;
        let id = store.add_message(&MessageRow {
            status: status.into(),
            ..msg("ceo", "t1")
        })?;
        assert!(
            !store.answered_since(&["t1".into()], id - 1, 0)?,
            "{status}"
        );
    }

    // A message from the terminal itself is not an answer.
    let store = Store::open_in_memory()?;
    let own = store.add_message(&msg("t1", "t1"))?;
    assert!(!store.answered_since(&["t1".into()], own - 1, 0)?);

    // Address and name are both accepted.
    let store = Store::open_in_memory()?;
    let named = store.add_message(&msg("ceo", "w-a"))?;
    assert!(store.answered_since(&["t1".into(), "w-a".into()], named - 1, 0)?);
    assert!(!store.answered_since(&["t1".into()], named - 1, 0)?);

    // A successful reply counts from `since_ms`; a failed one never counts.
    let store = Store::open_in_memory()?;
    store.add_message(&msg("ceo", "t1"))?;
    store.log_action("user", "reply", "t1", "yes", true, 500)?;
    assert!(store.answered_since(&["t1".into()], 1, 500)?);
    assert!(!store.answered_since(&["t1".into()], 1, 501)?);
    assert!(!store.answered_since(&["other".into()], 1, 500)?);

    let store = Store::open_in_memory()?;
    store.log_action("user", "reply", "t1", "no", false, 500)?;
    assert!(!store.answered_since(&["t1".into()], 1, 500)?);
    Ok(())
}

#[test]
fn delete_task_run_reports_found() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    store.insert_task_run(&run("abc"))?;
    store.insert_task_run(&run("other"))?;
    assert!(store.delete_task_run("abc")?);
    assert!(!store.delete_task_run("abc")?);
    assert_eq!(store.task_run("abc")?, None);
    assert_eq!(store.task_run("other")?, Some(run("other")));
    Ok(())
}
