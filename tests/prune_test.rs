use agmag::history::parse_age;
use agmag::store::{MessageRow, NewRun, RunFinish, Store, TaskRun};
use serde_json::json;

#[test]
fn parse_age_units() -> anyhow::Result<()> {
    assert_eq!(parse_age("30d")?, 2_592_000_000);
    assert_eq!(parse_age("48h")?, 172_800_000);
    assert_eq!(parse_age("24h")?, 86_400_000);
    for invalid in ["23h", "0d", "x", "-1d", "1", "1.5d", "9223372036854775807d"] {
        assert!(parse_age(invalid).is_err(), "accepted {invalid}");
    }
    Ok(())
}

fn message(text: &str, ts_ms: i64, task: Option<&str>) -> MessageRow {
    MessageRow {
        ts_ms,
        from: "worker".into(),
        to: "parent".into(),
        kind: "REPORT".into(),
        task: task.map(str::to_owned),
        text: text.into(),
        status: "recorded".into(),
        ..Default::default()
    }
}

#[test]
fn prune_deletes_old_and_keeps_protected() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let new_run = NewRun::default();
    let finished = RunFinish {
        status: "done".into(),
        ..Default::default()
    };
    let running_run = store.insert_run(&new_run, 1)?;
    let old_run = store.insert_run(&new_run, 1)?;
    assert!(store.finish_run(old_run, &finished, 9)?);
    let recent_run = store.insert_run(&new_run, 1)?;
    assert!(store.finish_run(recent_run, &finished, 10)?);
    for (task, state) in [("active", "reviewing"), ("complete", "ready")] {
        store.insert_task_run(&TaskRun {
            task_id: task.into(),
            state: state.into(),
            ..Default::default()
        })?;
    }
    store.add_message(&message("old plain", 9, None))?;
    let running = store.add_run_message(&message("old running", 9, None), running_run)?;
    store.add_run_message(&message("old finished", 9, None), old_run)?;
    let active = store.add_message(&message("old reviewing", 9, Some("active")))?;
    store.add_message(&message("old ready", 9, Some("complete")))?;
    let fresh = store.add_message(&message("at cutoff", 10, None))?;
    let resolved = store
        .open_inbox(None, "message", Some("QUESTION"), "resolved", 1)?
        .unwrap();
    let open = store
        .open_inbox(None, "message", Some("QUESTION"), "open", 1)?
        .unwrap();
    let recent = store
        .open_inbox(None, "message", Some("QUESTION"), "recent", 1)?
        .unwrap();
    store.resolve_inbox(resolved, None, 9)?;
    store.resolve_inbox(recent, None, 10)?;
    store.log_action("user", "reply", "worker", "audit trail", true, 1)?;

    let before_messages = store.messages(10)?;
    let before_inbox = store.inbox(false)?;
    let preview = serde_json::to_value(store.prune(10, true)?)?;
    assert_eq!(
        preview,
        json!({"messages": 3, "inbox": 1, "runs": 1, "kept_messages": 2, "open_inbox": 1})
    );
    assert_eq!(store.messages(10)?, before_messages);
    assert_eq!(store.inbox(false)?, before_inbox);
    assert!(store.run(old_run)?.is_some());

    assert_eq!(serde_json::to_value(store.prune(10, false)?)?, preview);
    let message_ids: Vec<_> = store.messages(10)?.iter().map(|row| row.id).collect();
    assert_eq!(message_ids, [fresh, active, running]);
    let inbox_ids: Vec<_> = store.inbox(false)?.iter().map(|row| row.id).collect();
    assert_eq!(inbox_ids, [open, recent]);
    assert!(store.run(old_run)?.is_none());
    assert!(store.run(running_run)?.is_some());
    assert!(store.run(recent_run)?.is_some());
    let audit_count: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))?;
    assert_eq!(audit_count, 1);
    Ok(())
}

#[test]
fn prune_keeps_fts_consistent() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    store.add_message(&message("unique-old-text", 1, None))?;
    store.add_message(&message("unique-fresh-text", 2, None))?;
    let conn = store.conn();
    let matches = |query: &str| -> rusqlite::Result<i64> {
        conn.query_row(
            "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?1",
            [query],
            |row| row.get(0),
        )
    };
    assert_eq!(matches(r#""unique-old-text""#)?, 1);
    store.prune(2, false)?;
    conn.execute(
        "INSERT INTO messages_fts(messages_fts, rank) VALUES ('integrity-check', 1)",
        [],
    )?;
    assert_eq!(matches(r#""unique-old-text""#)?, 0);
    assert_eq!(matches(r#""unique-fresh-text""#)?, 1);
    Ok(())
}

#[test]
fn prune_preserves_id_order_for_future_writes() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let new_run = NewRun::default();
    let running = store.insert_run(&new_run, 1)?;
    let removed_run = store.insert_run(&new_run, 1)?;
    let finished = RunFinish {
        status: "done".into(),
        ..Default::default()
    };
    assert!(store.finish_run(removed_run, &finished, 1)?);
    let removed = store.add_message(&message("old unrelated message", 1, None))?;
    store.insert_task_run(&TaskRun {
        task_id: "active".into(),
        state: "reviewing".into(),
        msg_seen_id: removed,
        ..Default::default()
    })?;
    // The open item still refers to the finished run after pruning.
    let party = format!("run:{removed_run}");
    store.open_inbox(
        Some(&party),
        "message",
        Some("QUESTION"),
        "open question",
        1,
    )?;
    let old_inbox = store
        .open_inbox(None, "message", None, "old decision", 1)?
        .unwrap();
    store.resolve_inbox(old_inbox, None, 1)?;

    store.prune(2, false)?;
    store.prune(2, false)?;
    let next_run = store.insert_run(&new_run, 2)?;
    assert!(next_run > removed_run);
    let next = store.add_message(&message("new verdict", 2, Some("active")))?;
    assert!(next > removed);
    let next_run_message = store.add_run_message(&message("new report", 2, None), running)?;
    assert!(next_run_message > next);
    let next_inbox = store
        .open_inbox_keyed("worker", "event", "BLOCKED", "new", 2)?
        .unwrap();
    assert!(next_inbox > old_inbox);
    Ok(())
}
