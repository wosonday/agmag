use std::time::{Duration, Instant};

use agmag::history::{LogQuery, like_pattern, search};
use agmag::store::{Store, TaskRun};
use rusqlite::{TransactionBehavior, params};

fn action(store: &Store, ts: i64, kind: &str, target: &str, detail: &str) {
    store
        .conn()
        .execute(
            "INSERT INTO actions (ts_ms, actor, kind, target, detail, ok) VALUES (?1, 't1', ?2, ?3, ?4, 1)",
            params![ts, kind, target, detail],
        )
        .unwrap();
}

fn message(store: &Store, ts: i64, kind: &str, task: Option<&str>, text: &str) {
    store
        .conn()
        .execute(
            "INSERT INTO messages (ts_ms, from_t, to_t, kind, task, text, status, detail)
             VALUES (?1, 'w1', 'user', ?2, ?3, ?4, 'inbox', NULL)",
            params![ts, kind, task, text],
        )
        .unwrap();
}

fn run(store: &Store, task_id: &str, last_error: &str, updated_ms: i64) {
    let row = TaskRun {
        task_id: task_id.into(),
        state: "gate_checking".into(),
        last_error: Some(last_error.into()),
        created_ms: updated_ms,
        updated_ms,
        ..Default::default()
    };
    store.insert_task_run(&row).unwrap();
}

#[test]
fn like_pattern_escapes_wildcards() {
    assert_eq!(like_pattern("50%_a\\b"), "%50\\%\\_a\\\\b%");
}

#[test]
fn grep_matches_actions_messages_and_last_error() {
    let store = Store::open_in_memory().unwrap();
    action(&store, 100, "spawn", "w1", "boom here");
    message(&store, 200, "BÁO CÁO", None, "Boom");
    run(&store, "abc", "BOOM in gate", 300);
    action(&store, 400, "spawn", "w2", "unrelated");
    message(&store, 500, "BÁO CÁO", None, "unrelated");
    run(&store, "other", "nothing here", 600);

    let hits = search(
        &store,
        &LogQuery {
            grep: Some("boom".into()),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!(
        hits.iter().map(|h| h.ts_ms).collect::<Vec<_>>(),
        vec![300, 200, 100]
    );
    let sources = hits.iter().map(|h| h.source.as_str()).collect::<Vec<_>>();
    assert!(sources.contains(&"action"), "{sources:?}");
    assert!(sources.contains(&"message"), "{sources:?}");
    assert!(sources.contains(&"workflow"), "{sources:?}");
}

#[test]
fn task_filter() {
    let store = Store::open_in_memory().unwrap();
    action(
        &store,
        100,
        "spawn",
        "w1",
        "worker-mid task=abc role=worker",
    );
    action(&store, 200, "gate_check", "abc", "gate ok");
    action(&store, 300, "spawn", "w2", "task=abcd role=x");
    message(&store, 400, "BÁO CÁO", Some("abc"), "done");
    run(&store, "abc", "bad", 500);

    let hits = search(
        &store,
        &LogQuery {
            task: Some("abc".into()),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits.iter().all(|h| h.ts_ms != 300));
}

#[test]
fn kind_filter_maps_english_message_kinds() {
    let store = Store::open_in_memory().unwrap();
    message(&store, 100, "BÁO CÁO", None, "report text");
    action(&store, 200, "workflow_gate", "abc", "gate");

    for kind in ["REPORT", "report", "BÁO CÁO"] {
        let hits = search(
            &store,
            &LogQuery {
                kind: Some(kind.into()),
                limit: 50,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1, "kind={kind}: {hits:?}");
        assert_eq!(hits[0].source, "message");
    }
    let hits = search(
        &store,
        &LogQuery {
            kind: Some("WORKFLOW_GATE".into()),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].source, "action");
}

#[test]
fn filters_combine_with_and() {
    let store = Store::open_in_memory().unwrap();
    action(
        &store,
        100,
        "spawn",
        "abc",
        "worker-mid task=abc role=worker boom",
    );
    action(
        &store,
        200,
        "spawn",
        "abc",
        "worker-mid task=abc role=worker other",
    );
    action(
        &store,
        300,
        "spawn",
        "xyz",
        "worker-mid task=xyz role=worker boom",
    );

    let hits = search(
        &store,
        &LogQuery {
            grep: Some("boom".into()),
            task: Some("abc".into()),
            kind: Some("spawn".into()),
            limit: 50,
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].ts_ms, 100);
}

#[test]
fn limit_is_respected() {
    let store = Store::open_in_memory().unwrap();
    for ts in [100, 200, 300, 400, 500] {
        action(&store, ts, "spawn", "w1", "needle");
    }
    let hits = search(
        &store,
        &LogQuery {
            grep: Some("needle".into()),
            limit: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].ts_ms, 500);
    assert_eq!(hits[1].ts_ms, 400);
}

#[test]
fn search_is_fast_enough() {
    let store = Store::open_in_memory().unwrap();
    let tx =
        rusqlite::Transaction::new_unchecked(store.conn(), TransactionBehavior::Deferred).unwrap();
    {
        let mut a = tx
            .prepare(
                "INSERT INTO actions (ts_ms, actor, kind, target, detail, ok)
                 VALUES (?1, 't1', 'spawn', 'w1', ?2, 1)",
            )
            .unwrap();
        let mut m = tx
            .prepare(
                "INSERT INTO messages (ts_ms, from_t, to_t, kind, task, text, status, detail)
                 VALUES (?1, 'w1', 'user', 'BÁO CÁO', NULL, ?2, 'inbox', NULL)",
            )
            .unwrap();
        for i in 0..5000 {
            a.execute(params![i, format!("needle {i}")]).unwrap();
            m.execute(params![i, format!("needle {i}")]).unwrap();
        }
    }
    tx.commit().unwrap();

    let start = Instant::now();
    let hits = search(
        &store,
        &LogQuery {
            grep: Some("needle".into()),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(hits.len(), 50);
    assert!(
        elapsed < Duration::from_millis(200),
        "search took {elapsed:?}"
    );
}
