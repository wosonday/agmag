use agmag::{ingest::ingest_file_for_account, model::Source, store::Store};

#[test]
fn codex_rollout_keeps_wsl_quota_separate() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Store::open(&dir.path().join("test.db"))?;
    let file = std::path::Path::new("tests/fixtures/codex/mini.jsonl");
    ingest_file_for_account(&db, Source::Codex, file, "wsl")?;
    let counts: (i64, i64) = db.conn().query_row(
        "SELECT count(*), sum(provider='codex@wsl') FROM quota",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(counts, (2, 2));
    let cfg = agmag::config::Config::builtin();
    assert!(agmag::report::quota_is_stale(&db, &cfg, "codex@wsl", 0, 1));
    assert!(!agmag::report::quota_is_stale(&db, &cfg, "codex", 0, 1));
    assert!(ingest_file_for_account(&db, Source::Codex, file, "win").is_err());
    Ok(())
}

#[test]
fn v14_sessions_keep_their_local_account() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.db");
    let db = Store::open(&path)?;
    db.session_id_for_path(Source::Codex, "win.jsonl")?;
    db.conn().execute_batch("DROP INDEX idx_sessions_account; ALTER TABLE sessions DROP COLUMN account; PRAGMA user_version=14;")?;
    drop(db);
    let db = Store::open(&path)?;
    let owner: String = db
        .conn()
        .query_row("SELECT account FROM sessions", [], |r| r.get(0))?;
    assert_eq!(owner, "win");
    db.session_id_for_path_in_account(Source::Codex, "wsl.jsonl", "wsl")?;
    Ok(())
}

#[test]
fn agy_reads_a_live_wal_and_keeps_posix_cwd() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let src = rusqlite::Connection::open(root.join("conversation_summaries.db"))?;
    src.execute_batch(
        r#"PRAGMA journal_mode=WAL;
      CREATE TABLE conversation_summaries(conversation_id TEXT,workspace_uris TEXT);
      INSERT INTO conversation_summaries VALUES('one','["file:///mnt/d/Project/agmag"]');"#,
    )?;
    let logs = root.join("brain/one/.system_generated/logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("transcript.jsonl"),
        r#"{"step_index":1,"type":"PLANNER_RESPONSE","created_at":"2026-11-18T13:09:40Z","model":"gemini","input_tokens":1000,"output_tokens":50}
"#,
    )?;
    let db = Store::open_in_memory()?;
    agmag::agy::ingest_agy_for_account(&db, root, 0, "wsl", agmag::config::AccountEnv::Wsl)?;
    let cwd:String = db.conn().query_row("SELECT cwd FROM sessions s JOIN usage u ON s.id=u.session WHERE account='wsl' AND u.output=50",[],|r|r.get(0))?;
    assert_eq!(cwd, "/mnt/d/Project/agmag");
    Ok(())
}
