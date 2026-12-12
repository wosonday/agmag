use agmag::{
    correlate,
    model::Source,
    store::{Store, TerminalRow},
};

#[test]
fn wsl_session_links_only_to_same_account_even_when_both_terminals_match() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let id = store.session_id_for_path_in_account(Source::Codex, "abc", "wsl")?;
    store.conn().execute(
        "UPDATE sessions SET cwd='/mnt/d/project/agmag',started_ms=123 WHERE id=?1",
        [id],
    )?;
    let mut t = TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(r"D:\Project\agmag".into()),
        created_ms: 123,
        state: "live".into(),
        ..Default::default()
    };
    store.upsert_terminal(&t)?;
    assert_eq!(correlate::link_all(&store)?, 0);
    t.address = "t2".into();
    t.app = Some("wsl.exe".into());
    t.labels.insert("agm.account".into(), "wsl".into());
    t.labels.insert("agm.app".into(), "codex".into());
    store.upsert_terminal(&t)?;
    assert_eq!(correlate::link_all(&store)?, 1);
    assert_eq!(store.terminal("t2")?.unwrap().session, Some(id));
    assert_ne!(
        correlate::canonical_cwd("/home/A"),
        correlate::canonical_cwd("/home/a")
    );
    Ok(())
}
