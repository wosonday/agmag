mod common;

use agmag::actions;
use agmag::runs::{
    FinishReq, StartReq, asked, batch_cancelled, cancel_batch, finish, ls_text, parse_run_env,
    parse_run_party, run_party, show_text, start, tail,
};
use agmag::store::{MessageRow, RunFilter, Store};
use anyhow::Result;
use common::FakeHc;

fn request() -> StartReq {
    StartReq {
        tool: "codex".into(),
        model: Some("gpt-6.2-sol".into()),
        worktree: Some("/project/worktree".into()),
        plan: Some("plan.md".into()),
        task: Some("3".into()),
        title: Some("Task 3: Schema v9".into()),
        batch: Some("b1".into()),
        prompt: Some("Implement Task 3.\nRun the gates.\n".into()),
        log_path: Some("worker.log".into()),
        ..StartReq::default()
    }
}

fn failure(reason: &str) -> FinishReq {
    FinishReq {
        status: "failed".into(),
        reason: Some(reason.into()),
        ..FinishReq::default()
    }
}

#[test]
fn parse_run_party_and_env() {
    assert_eq!(parse_run_party("run:12"), Some(12));
    for invalid in ["run:", "run:x", "RUN:1", "12", "run:-1", " run:12"] {
        assert_eq!(parse_run_party(invalid), None, "{invalid:?}");
    }
    assert_eq!(parse_run_env("12"), Some(12));
    assert_eq!(parse_run_env(" run:7 "), Some(7));
    assert_eq!(parse_run_env("abc"), None);
    assert_eq!(run_party(5), "run:5");
}

#[test]
fn start_records_assign_from_parent() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    assert_eq!(store.run(run.id)?.as_ref(), Some(&run));
    assert_eq!(run.status, "running");
    assert_eq!(run.parent, "t1q");
    let messages = store.messages_for_run(run.id)?;
    assert_eq!(messages.len(), 1);
    let message = &messages[0];
    assert_eq!(message.from, "t1q");
    assert_eq!(message.to, format!("run:{}", run.id));
    assert_eq!(message.kind, "ASSIGN");
    assert_eq!(message.status, "recorded");
    assert_eq!(message.task.as_deref(), Some("3"));
    assert!(message.text.contains("Task 3: Schema v9"));
    assert!(message.text.contains("codex/gpt-6.2-sol"));
    assert!(message.text.contains(&format!("agm run show {}", run.id)));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn start_rejects_invalid_tool_worktree_and_prompt() -> Result<()> {
    let store = Store::open_in_memory()?;
    for invalid in [
        StartReq {
            tool: "unknown".into(),
            ..request()
        },
        StartReq {
            worktree: Some(String::new()),
            ..request()
        },
        StartReq {
            prompt: Some(String::new()),
            ..request()
        },
        StartReq {
            prompt: Some(format!("{}x", "é".repeat(32_768))),
            ..request()
        },
    ] {
        assert!(start(&store, invalid, "t1q", 100).is_err());
    }
    assert!(store.runs(&RunFilter::default())?.is_empty());
    assert!(store.messages(10)?.is_empty());

    let prompt = "é".repeat(32_768);
    let run = start(
        &store,
        StartReq {
            prompt: Some(prompt.clone()),
            ..request()
        },
        "t1q",
        100,
    )?;
    assert_eq!(run.prompt, prompt);
    Ok(())
}

#[test]
fn retake_copies_and_appends_note() -> Result<()> {
    let store = Store::open_in_memory()?;
    let first = start(&store, request(), "t1q", 100)?;
    let retake = start(
        &store,
        StartReq {
            tool: "opencode".into(),
            retake_of: Some(first.id),
            note: Some("use X".into()),
            ..StartReq::default()
        },
        "new-parent",
        200,
    )?;
    assert_eq!(retake.tool, "opencode");
    assert_eq!(retake.model, first.model);
    assert_eq!(retake.worktree, first.worktree);
    assert_eq!(retake.plan, first.plan);
    assert_eq!(retake.task, first.task);
    assert_eq!(retake.title, first.title);
    assert_eq!(retake.parent, "new-parent");
    assert_eq!(retake.retake_of, Some(first.id));
    assert_eq!(
        retake.prompt,
        format!(
            "{}\n\nUser note (retake of run:{}): use X",
            first.prompt, first.id
        )
    );

    let second = start(
        &store,
        StartReq {
            retake_of: Some(retake.id),
            model: Some("other-model".into()),
            prompt: Some("replacement prompt".into()),
            ..StartReq::default()
        },
        "t1q",
        300,
    )?;
    assert_eq!(second.tool, "opencode");
    assert_eq!(second.model.as_deref(), Some("other-model"));
    assert_eq!(second.prompt, "replacement prompt");
    let show = show_text(&store, second.id, 400)?;
    assert!(show.contains(&format!("run:{} → run:{}", retake.id, first.id)));

    assert!(
        start(
            &store,
            StartReq {
                retake_of: Some(999),
                ..request()
            },
            "t1q",
            100,
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn finish_done_reports_to_parent() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    let finished = finish(
        &store,
        run.id,
        &FinishReq {
            status: "done".into(),
            exit_code: Some(0),
            commit: Some("3f2a9c1d".into()),
            tests: Some((412, 418)),
            ..FinishReq::default()
        },
        200,
    )?;
    assert_eq!(finished.status, "done");
    assert_eq!(finished.finished_ms, Some(200));
    assert_eq!(finished.exit_code, Some(0));
    assert_eq!(finished.commit_sha.as_deref(), Some("3f2a9c1d"));
    assert_eq!(
        (finished.tests_before, finished.tests_after),
        (Some(412), Some(418))
    );
    let messages = store.messages_for_run(run.id)?;
    assert_eq!(messages.len(), 2);
    let report = &messages[1];
    assert_eq!(report.from, "agm-run");
    assert_eq!(report.to, "t1q");
    assert_eq!(report.kind, "REPORT");
    assert_eq!(report.status, "recorded");
    assert!(report.text.contains(&format!("run:{}", run.id)));
    assert!(report.text.contains("committed 3f2a9c1"));
    assert!(!report.text.contains("3f2a9c1d"));
    assert!(report.text.contains("412→418"));
    assert!(report.text.contains("codex/gpt-6.2-sol"));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn finish_failed_reports_error_with_tail() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "user", 100)?;
    let detail = (1..=100)
        .map(|n| format!("line {n:03} {}\n", "é".repeat(59)))
        .collect::<String>();
    let finished = finish(
        &store,
        run.id,
        &FinishReq {
            detail: Some(detail),
            ..failure("gates")
        },
        200,
    )?;
    let detail = finished.detail.unwrap();
    assert!(detail.chars().count() <= 4000);
    assert!(detail.contains("line 100"));
    assert!(!detail.contains("line 001"));
    let messages = store.messages_for_run(run.id)?;
    assert_eq!(messages.len(), 2);
    let error = &messages[1];
    assert_eq!(error.kind, "ERROR");
    assert_eq!(error.to, "user");
    assert_eq!(error.status, "recorded");
    assert!(error.text.contains("failed (gates)"));
    assert!(!error.text.contains("line 085"));
    for n in 86..=100 {
        assert!(error.text.contains(&format!("line {n:03}")));
    }
    assert!(error.text.chars().count() <= 1200);
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn finish_stop_opens_one_blocked_item() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    finish(
        &store,
        run.id,
        &FinishReq {
            stop: true,
            ..failure("gates")
        },
        200,
    )?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    let item = &inbox[0];
    assert_eq!(item.source, "message");
    assert_eq!(item.kind.as_deref(), Some("BLOCKED"));
    let party = format!("run:{}", run.id);
    assert_eq!(item.terminal.as_deref(), Some(party.as_str()));
    assert!(item.text.starts_with("[BLOCKED]"));
    assert!(item.text.contains("STOP"));
    assert!(
        item.text
            .contains(&format!("scripts/agm-run.sh retake {}", run.id))
    );
    let messages = store.messages_for_run(run.id)?;
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[2].from, "agm-run");
    assert_eq!(messages[2].to, "user");
    assert_eq!(messages[2].kind, "BLOCKED");
    assert_eq!(messages[2].status, "inbox");
    Ok(())
}

#[test]
fn finish_twice_fails() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    let finished = finish(
        &store,
        run.id,
        &FinishReq {
            status: "abandoned".into(),
            reason: Some("cancelled".into()),
            ..FinishReq::default()
        },
        200,
    )?;
    let error = finish(&store, run.id, &failure("exit"), 300).unwrap_err();
    assert!(error.to_string().contains("is already abandoned"));
    assert_eq!(store.run(run.id)?.unwrap(), finished);
    let messages = store.messages_for_run(run.id)?;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].kind, "ERROR");
    assert!(messages[1].text.contains("abandoned (cancelled)"));
    Ok(())
}

#[test]
fn finish_rejects_unknown_status_or_reason() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    for status in ["bogus", "running"] {
        assert!(
            finish(
                &store,
                run.id,
                &FinishReq {
                    status: status.into(),
                    ..failure("gates")
                },
                200,
            )
            .is_err()
        );
    }
    assert!(finish(&store, run.id, &failure("bogus"), 200).is_err());
    assert!(finish(&store, 999, &failure("exit"), 200).is_err());
    assert_eq!(store.run(run.id)?.unwrap().status, "running");
    assert_eq!(store.messages_for_run(run.id)?.len(), 1);
    Ok(())
}

#[test]
fn tail_respects_line_and_unicode_character_limits() {
    assert_eq!(tail("old\r\nvery long\r\nαβγ\r\n", 1, 2), "βγ");
    assert_eq!(tail("one\ntwo\nthree", 2, 30), "two\nthree");
    assert_eq!(tail("one", 0, 30), "");
    assert_eq!(tail("one", 3, 0), "");
}

#[test]
fn asked_detects_question_or_blocked() -> Result<()> {
    let store = Store::open_in_memory()?;
    for kind in ["QUESTION", "BLOCKED", "HỎI", "CHẶN"] {
        let run = start(&store, request(), "t1q", 100)?;
        let party = format!("run:{}", run.id);
        let mut message = MessageRow {
            ts_ms: 200,
            from: "another-party".into(),
            to: party.clone(),
            kind: kind.into(),
            status: "recorded".into(),
            ..MessageRow::default()
        };
        store.add_run_message(&message, run.id)?;
        assert!(!asked(&store, run.id)?);
        message.from = party;
        message.to = "user".into();
        store.add_run_message(&message, run.id)?;
        assert!(asked(&store, run.id)?, "{kind}");
    }
    Ok(())
}

#[test]
fn batch_cancel_flag() -> Result<()> {
    let store = Store::open_in_memory()?;
    assert!(!batch_cancelled(&store, "b1")?);
    cancel_batch(&store, "b1", 1234)?;
    assert!(batch_cancelled(&store, "b1")?);
    assert!(!batch_cancelled(&store, "b2")?);
    assert_eq!(store.setting("run_cancel:b1")?.as_deref(), Some("1234"));
    Ok(())
}

#[test]
fn show_text_lists_prompt_and_parent() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    let shown = show_text(&store, run.id, 200)?;
    assert!(
        shown.contains("Implement Task 3.\nRun the gates.\n"),
        "{shown}"
    );
    assert!(shown.contains("Parent: t1q"), "{shown}");
    Ok(())
}

#[test]
fn ls_text_lists_done_commit() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    let finished = finish(
        &store,
        run.id,
        &FinishReq {
            status: "done".into(),
            commit: Some("abc1234".into()),
            ..FinishReq::default()
        },
        200,
    )?;
    let listing = ls_text(&[finished], 200);
    assert!(listing.contains("run:1"), "{listing}");
    assert!(listing.contains("done abc1234"), "{listing}");
    Ok(())
}

#[test]
fn show_text_contains_prompt_and_hint() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    let message = MessageRow {
        ts_ms: 101,
        from: format!("run:{}", run.id),
        to: "t1q".into(),
        kind: "BÁO CÁO".into(),
        text: "Worker summary\nFull second line".into(),
        status: "recorded".into(),
        ..MessageRow::default()
    };
    store.add_run_message(&message, run.id)?;
    let show = show_text(&store, run.id, 200)?;
    assert!(show.contains("Implement Task 3.\nRun the gates.\n"));
    assert!(show.contains("ASSIGN"));
    assert!(show.contains("REPORT"));
    assert!(show.contains("Worker summary\nFull second line"));
    assert!(show.contains("t1q"));
    assert!(show.contains(&format!("scripts/agm-run.sh retake {}", run.id)));

    let three_hours = 3 * 60 * 60 * 1000;
    assert!(ls_text(std::slice::from_ref(&run), run.started_ms + three_hours).contains("stale?"));
    assert!(!ls_text(std::slice::from_ref(&run), run.started_ms + two_hours()).contains("stale?"));
    let finished = finish(
        &store,
        run.id,
        &failure("exit"),
        run.started_ms + three_hours,
    )?;
    assert!(!ls_text(&[finished], run.started_ms + three_hours).contains("stale?"));
    Ok(())
}

fn two_hours() -> i64 {
    2 * 60 * 60 * 1000
}

#[test]
fn run_report_to_parent_is_recorded_only() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "t1q", 100)?;
    let party = run_party(run.id);

    let message = actions::send(&store, &hc, &party, "parent", "report", None, "done", 200)?;
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(message.from, party);
    assert_eq!(message.to, "t1q");
    assert_eq!(message.kind, "REPORT");
    assert_eq!(message.status, "recorded");
    assert_eq!(message.task.as_deref(), Some("3"));
    assert_eq!(message.text, "done");
    assert_eq!(store.messages_for_run(run.id)?.get(1), Some(&message));
    assert_eq!(store.run(run.id)?.unwrap().status, "running");
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn run_question_to_user_opens_inbox() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "t1q", 100)?;
    let party = run_party(run.id);

    for (index, (kind, status, inbox_count)) in [
        ("REPORT", "recorded", 0),
        ("ERROR", "recorded", 0),
        ("PASS", "recorded", 0),
        ("FAIL", "recorded", 0),
        ("ASSIGN", "recorded", 0),
        ("QUESTION", "inbox", 1),
        ("BLOCKED", "inbox", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let message = actions::send(&store, &hc, &party, "user", kind, None, "Decide?", 200)?;
        assert_eq!(message.status, status, "{kind}");
        assert_eq!(
            store.messages_for_run(run.id)?.get(index + 1),
            Some(&message)
        );
        let inbox = store.inbox(true)?;
        assert_eq!(inbox.len(), inbox_count, "{kind}");
        if status == "inbox" {
            let item = inbox
                .iter()
                .find(|item| item.kind.as_deref() == Some(kind))
                .unwrap();
            assert_eq!(item.terminal.as_deref(), Some(party.as_str()));
            assert_eq!(item.source, "message");
            assert_eq!(item.text, format!("[{kind}] [ID 3] Decide?"));
        }
    }
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn run_send_to_other_terminal_is_not_typed() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "t1q", 100)?;
    let party = run_party(run.id);

    let message = actions::send(
        &store,
        &hc,
        &party,
        "t9",
        "QUESTION",
        Some("override"),
        "Decide?",
        200,
    )?;
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(message.status, "recorded");
    assert_eq!(message.to, "t9");
    assert_eq!(message.task.as_deref(), Some("override"));
    assert_eq!(store.messages_for_run(run.id)?.get(1), Some(&message));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn finished_or_unknown_run_cannot_send() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "t1q", 100)?;
    finish(&store, run.id, &failure("exit"), 200)?;
    let existing = store.messages(10)?;
    let finished_party = run_party(run.id);

    for (party, expected) in [
        (finished_party.as_str(), "failed"),
        ("run:999", "unknown run:999"),
    ] {
        let error = actions::send(&store, &hc, party, "user", "QUESTION", None, "Decide?", 300)
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(store.messages(10)?, existing);
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn malformed_run_sender_fails() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();

    let error = actions::send(&store, &hc, "run:x", "t9", "REPORT", None, "done", 100).unwrap_err();
    assert!(error.to_string().contains("run:x"), "{error}");
    assert!(hc.calls.borrow().is_empty());
    assert!(store.messages(10)?.is_empty());
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn message_to_run_is_recorded() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "t1q", 100)?;
    let party = run_party(run.id);

    let message = actions::send(&store, &hc, "t1q", &party, "ASSIGN", None, "next", 200)?;
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(message.from, "t1q");
    assert_eq!(message.to, party);
    assert_eq!(message.kind, "ASSIGN");
    assert_eq!(message.status, "recorded");
    assert_eq!(store.messages_for_run(run.id)?.get(1), Some(&message));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn run_send_rolls_back_when_inbox_cannot_open() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let run = start(&store, request(), "user", 100)?;
    let party = run_party(run.id);
    let existing = store.messages(10)?;
    store.conn().execute_batch(
        "CREATE TRIGGER reject_question BEFORE INSERT ON inbox
         BEGIN SELECT RAISE(ABORT, 'inbox unavailable'); END;",
    )?;

    let error = actions::send(
        &store, &hc, &party, "parent", "QUESTION", None, "Decide?", 200,
    )
    .unwrap_err();
    assert!(error.to_string().contains("inbox unavailable"), "{error}");
    assert_eq!(store.messages(10)?, existing);
    assert!(store.inbox(true)?.is_empty());
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn start_rolls_back_when_assign_cannot_be_recorded() -> Result<()> {
    let store = Store::open_in_memory()?;
    store.conn().execute_batch(
        "CREATE TRIGGER reject_assign BEFORE INSERT ON messages
         WHEN NEW.kind = 'ASSIGN' BEGIN SELECT RAISE(ABORT, 'recording unavailable'); END;",
    )?;
    assert!(start(&store, request(), "t1q", 100).is_err());
    assert!(store.runs(&RunFilter::default())?.is_empty());
    Ok(())
}

#[test]
fn finish_rolls_back_when_stop_cannot_open_inbox() -> Result<()> {
    let store = Store::open_in_memory()?;
    let run = start(&store, request(), "t1q", 100)?;
    store.conn().execute_batch(
        "CREATE TRIGGER reject_stop BEFORE INSERT ON inbox
         BEGIN SELECT RAISE(ABORT, 'inbox unavailable'); END;",
    )?;
    let req = FinishReq {
        stop: true,
        ..failure("gates")
    };
    assert!(finish(&store, run.id, &req, 200).is_err());
    assert_eq!(store.run(run.id)?.unwrap(), run);
    assert_eq!(store.messages_for_run(run.id)?.len(), 1);
    assert!(store.inbox(true)?.is_empty());

    store.conn().execute_batch("DROP TRIGGER reject_stop;")?;
    assert_eq!(finish(&store, run.id, &req, 300)?.status, "failed");
    assert_eq!(store.inbox(true)?.len(), 1);
    Ok(())
}
