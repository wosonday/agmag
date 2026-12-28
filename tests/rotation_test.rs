mod common;

use std::cell::RefCell;

use agmag::config::Config;
use agmag::git::Git;
use agmag::model::{ContextSnapshot, QuotaSnapshot, QuotaWindow, Source};
use agmag::rotation;
use agmag::store::{BudgetRow, Store, TerminalRow};
use anyhow::Result;
use common::{FakeHc, PROVIDER_SCOPE, provider_block_config, seed_provider_block};

#[derive(Default)]
struct FakeGit {
    touched: Option<String>,
    clean: bool,
    asked: RefCell<Vec<String>>,
}

impl Git for FakeGit {
    fn head(&self, _cwd: &str) -> Result<String> {
        Ok("base".into())
    }
    fn is_clean(&self, _cwd: &str) -> Result<bool> {
        Ok(self.clean)
    }
    fn touched_since(&self, _cwd: &str, since: &str, path: &str) -> Result<Option<String>> {
        self.asked.borrow_mut().push(format!("{since} {path}"));
        Ok(self.touched.clone())
    }
}

const MIN: i64 = 60_000;

/// hc báo `t1` là OpenCode đang sống — đủ để agent kill qua kiểm tra phân loại mới.
fn opencode_hc() -> FakeHc {
    FakeHc {
        apps: vec![("t1".into(), "opencode".into())],
        ..Default::default()
    }
}

fn interactive_hc(app: &str, status: &str) -> FakeHc {
    FakeHc {
        get_responses: [(
            "t1".into(),
            serde_json::json!({
                "address":"t1", "state":"live", "status":{"app":app,"state":status}
            }),
        )]
        .into(),
        ..Default::default()
    }
}

fn setup(app: &str, status: &str) -> Result<Store> {
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        name: Some("w-a-1".into()),
        app: Some(app.into()),
        cwd: Some(r"D:\w".into()),
        task: Some("a".into()),
        role: Some("worker".into()),
        template: Some("worker-mid".into()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_status("t1", Some(status), None, None, 5, 0)?;
    let sid = store.session_id_for_path(Source::OpenCode, "opencode://s")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 380_000,
            window_tokens: Some(475_000),
        },
    )?; // 80%
    store.link_terminal("t1", sid, "auto")?;
    Ok(store)
}

fn state(store: &Store) -> String {
    store
        .conn()
        .query_row("SELECT state FROM rotations", [], |r| r.get(0))
        .unwrap()
}

fn go_idle(store: &Store, turn: i64) {
    store
        .set_terminal_status("t1", Some("idle"), None, None, turn, 0)
        .unwrap();
}

#[test]
fn rotation_waits_while_working() -> Result<()> {
    let store = setup("opencode", "working")?;
    let hc = FakeHc::default();
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
    assert_eq!(state(&store), "pending");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn rotation_requests_handoff_when_idle() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
    assert_eq!(state(&store), "requested");
    let calls = hc.calls.borrow();
    assert!(
        calls[0].starts_with("send t1 if_idle=true") && calls[0].contains(".agents/log/a.md"),
        "{calls:?}"
    );
    Ok(())
}

#[test]
fn rotation_kills_and_respawns_after_commit() -> Result<()> {
    #[cfg(windows)]
    if std::env::var_os("AGM_ROT_TEMPLATE_CHILD").is_none() {
        return with_worker_template("rotation_kills_and_respawns_after_commit");
    }
    let store = setup("opencode", "idle")?;
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc123".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?; // chưa có lượt mới → chờ
    assert_eq!(state(&store), "requested");
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, 2 * MIN)?;
    assert_eq!(state(&store), "done");
    assert_eq!(git.asked.borrow()[0], "base .agents/log/a.md");
    let calls = hc.calls.borrow();
    assert_eq!(calls[1], "kill t1");
    assert!(
        calls[2].starts_with("run [\"worker-mid\"")
            && calls[2].contains("w-a-2")
            && calls[2].contains(r"D:\\w"),
        "{calls:?}"
    );
    let new: String = store
        .conn()
        .query_row("SELECT new_terminal FROM rotations", [], |r| r.get(0))?;
    assert_eq!(new, "t99");
    Ok(())
}

#[test]
fn spawning_recovery_prefers_herdr_created_ms() -> Result<()> {
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("claude-code".into()),
        cwd: Some(r"D:\w".into()),
        state: "live".into(),
        managed: true,
        ..Default::default()
    })?;
    // Hàng kế nhiệm đến từ store với `created_ms` cũ (giờ tick agm), không phải giờ herdr.
    store.upsert_terminal(&TerminalRow {
        address: "t99".into(),
        app: Some("claude-code".into()),
        cwd: Some(r"D:\w".into()),
        state: "live".into(),
        created_ms: 5_000,
        labels: [("agm.parent_rotation".to_string(), "1".to_string())].into(),
        ..Default::default()
    })?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, app, cwd, state, updated_ms)
         VALUES ('t1', 'claude-code', ?1, 'spawning', 1000)",
        [r"D:\w"],
    )?;
    let hc = FakeHc {
        get_responses: [(
            "t99".into(),
            serde_json::json!({"address":"t99", "state":"live", "created_ms":12_345,
                               "status":{"app":"claude-code","state":"idle"}}),
        )]
        .into(),
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 2_000)?;
    assert_eq!(store.terminal("t99")?.unwrap().created_ms, 12_345);
    Ok(())
}

#[test]
fn rotation_fails_to_inbox_without_commit() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    let git = FakeGit {
        touched: None,
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    // Lượt đầu chưa thấy commit → vẫn chờ (agent có thể cần thêm lượt), không kill.
    assert_eq!(state(&store), "requested");
    rotation::tick(&store, &Config::builtin(), &hc, &git, 11 * MIN)?;
    assert_eq!(state(&store), "failed");
    assert!(!hc.calls.borrow().iter().any(|c| c.starts_with("kill")));
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.source == "rotation" && i.terminal.as_deref() == Some("t1"))
    );
    Ok(())
}

#[test]
fn rotation_timeout_to_inbox() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    let git = FakeGit {
        touched: Some("x".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 0)?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 11 * MIN)?;
    assert_eq!(state(&store), "failed");
    assert!(store.inbox(true)?.iter().any(|i| i.source == "rotation"));
    Ok(())
}

#[test]
fn rotation_only_for_opencode_workers() -> Result<()> {
    for app in ["codex", "claude-code"] {
        let store = setup(app, "idle")?;
        let hc = FakeHc::default();
        rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
        let n: i64 = store
            .conn()
            .query_row("SELECT COUNT(*) FROM rotations", [], |r| r.get(0))?;
        assert_eq!(n, 0, "{app}");
        assert!(hc.calls.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn rotation_respects_policy_off() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store.set_setting("policy", "off")?;
    let hc = FakeHc::default();
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM rotations", [], |r| r.get(0))?;
    assert_eq!(n, 0);
    Ok(())
}

#[test]
fn rotation_at_max_workers_replaces_old_worker() -> Result<()> {
    #[cfg(windows)]
    if std::env::var_os("AGM_ROT_TEMPLATE_CHILD").is_none() {
        return with_worker_template("rotation_at_max_workers_replaces_old_worker");
    }
    let store = setup("opencode", "idle")?;
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 1; // thợ cũ là thợ duy nhất
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &cfg, &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &cfg, &hc, &git, MIN)?;
    assert_eq!(state(&store), "done", "{:?}", hc.calls.borrow());
    assert_eq!(store.terminal("t1")?.unwrap().state, "finished");
    Ok(())
}

#[test]
fn rotation_blocked_provider_fails_before_kill() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    let cfg = provider_block_config();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &cfg, &hc, &git, 0)?;
    assert_eq!(state(&store), "requested");
    go_idle(&store, 6);
    seed_provider_block(&store, MIN)?;
    rotation::tick(&store, &cfg, &hc, &git, MIN)?;

    assert_eq!(state(&store), "failed");
    let detail: String = store
        .conn()
        .query_row("SELECT detail FROM rotations", [], |r| r.get(0))?;
    assert!(detail.contains(PROVIDER_SCOPE), "{detail}");
    let calls = hc.calls.borrow();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("kill ") || c.starts_with("run ")),
        "{calls:?}"
    );
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    Ok(())
}

#[test]
fn rotation_prechecks_before_kill() -> Result<()> {
    let store = setup("opencode", "idle")?;
    // Ngân sách cứng đã vượt → không được mở phiên mới → KHÔNG được kill phiên cũ.
    store.set_budget(&agmag::store::BudgetRow {
        scope: "task:a".into(),
        unit: "tokens".into(),
        soft: 0.0,
        hard: 0.0,
        action: "notify".into(),
    })?;
    let hc = FakeHc::default();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    assert_eq!(state(&store), "failed");
    assert!(
        !hc.calls.borrow().iter().any(|c| c.starts_with("kill")),
        "{:?}",
        hc.calls.borrow()
    );
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    Ok(())
}

#[test]
fn rotation_unknown_successor_never_kills() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET template='unknown-agent'", [])?;
    let hc = FakeHc::default();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    assert_eq!(state(&store), "failed");
    assert!(
        !hc.calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("kill") || c.starts_with("run"))
    );
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.source == "rotation" && i.text.contains("unknown-agent"))
    );
    Ok(())
}

#[test]
fn rotation_bare_opencode_uses_prompt_flag() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "rotation_bare_opencode_uses_prompt_flag_child",
            "--nocapture",
        ])
        .env("AGM_HC_TEMPLATES", dir.path())
        .env("AGM_ROT_CHILD", "opencode")
        .output()?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn rotation_bare_opencode_uses_prompt_flag_child() -> Result<()> {
    if std::env::var_os("AGM_ROT_CHILD").as_deref() != Some(std::ffi::OsStr::new("opencode")) {
        return Ok(());
    }
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET template='opencode'", [])?;
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc123".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    assert_eq!(state(&store), "done");
    let calls = hc.calls.borrow();
    assert_eq!(calls[1], "kill t1");
    assert!(
        calls[2].starts_with("run [\"opencode\", \"--prompt\",")
            && calls[2].contains(".agents/tasks/a.md"),
        "{calls:?}"
    );
    Ok(())
}

#[test]
fn rotation_opencode_template_file_wins_over_program_path() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("opencode.md"),
        "---\ncommand: opencode --agent worker\n---\nResume template.\n",
    )?;
    let out = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "rotation_opencode_template_file_wins_child",
            "--nocapture",
        ])
        .env("AGM_HC_TEMPLATES", dir.path())
        .env("AGM_ROT_CHILD", "opencode-template")
        .output()?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn rotation_opencode_template_file_wins_child() -> Result<()> {
    if std::env::var_os("AGM_ROT_CHILD").as_deref()
        != Some(std::ffi::OsStr::new("opencode-template"))
    {
        return Ok(());
    }
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET template='opencode'", [])?;
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc123".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    assert_eq!(state(&store), "done");
    let calls = hc.calls.borrow();
    assert_eq!(calls[1], "kill t1");
    // opencode.md exists on disk, so template treatment wins: task is joined as one arg,
    // not rewritten to `--prompt <resume>` program form.
    assert!(
        calls[2].starts_with("run [\"opencode\",") && !calls[2].contains("\"--prompt\""),
        "{calls:?}"
    );
    Ok(())
}

#[test]
fn rotation_listed_template_with_bad_disk_fallback() -> Result<()> {
    let base = tempfile::tempdir()?;
    for (name, content) in [
        ("missing-command", "---\n---\nbody\n"),
        ("shell-char", "---\ncommand: opencode | cat\n---\nbody\n"),
    ] {
        let dir = base.path().join(name);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("worker-mid.md"), content)?;
        let out = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "rotation_listed_template_with_bad_disk_fallback_child",
                "--nocapture",
            ])
            .env("AGM_HC_TEMPLATES", &dir)
            .env("AGM_ROT_BAD_DISK_CHILD", "1")
            .output()?;
        assert!(
            out.status.success(),
            "{name}\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn rotation_listed_template_with_bad_disk_fallback_child() -> Result<()> {
    if std::env::var_os("AGM_ROT_BAD_DISK_CHILD").is_none() {
        return Ok(());
    }
    let store = setup("opencode", "idle")?;
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc123".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    if cfg!(windows) {
        assert_eq!(state(&store), "failed");
        assert!(
            !hc.calls
                .borrow()
                .iter()
                .any(|c| c.starts_with("kill") || c.starts_with("run")),
            "{:?}",
            hc.calls.borrow()
        );
        assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    } else {
        // Listed template is enough off Windows; disk fallback is not required for preflight.
        let detail: String = store
            .conn()
            .query_row("SELECT detail FROM rotations", [], |r| r.get(0))?;
        assert_eq!(state(&store), "done", "{detail}");
        assert!(hc.calls.borrow().iter().any(|c| c.starts_with("kill")));
    }
    Ok(())
}

#[test]
fn failed_rotation_is_not_retried_automatically() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    let git = FakeGit {
        touched: None,
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, 11 * MIN)?; // thất bại (quá hạn)
    let sends_before = hc.calls.borrow().len();
    rotation::tick(&store, &Config::builtin(), &hc, &git, 12 * MIN)?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 13 * MIN)?;
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM rotations", [], |r| r.get(0))?;
    assert_eq!(n, 1);
    assert_eq!(hc.calls.borrow().len(), sends_before);
    // Người dùng chủ động xoay lại thì được.
    assert!(rotation::start(&store, "t1", None, true, 14 * MIN)?);
    Ok(())
}

#[test]
fn rotation_fails_early_without_cwd() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET cwd = NULL", [])?;
    let hc = FakeHc::default();
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
    assert_eq!(state(&store), "failed");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn rotation_does_not_send_handoff_while_done_only_when_idle() -> Result<()> {
    let store = setup("opencode", "done")?;
    let hc = FakeHc::default();
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 0)?;
    // `done` có thể vừa chuyển sang lượt mới; chỉ gửi khi `idle` (kèm --if idle).
    assert_eq!(state(&store), "pending");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn claude_managed_rotation_done_status_handoff_no_kill_and_inherits_launch() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo)?;
    // Tạo repo git thật để kiểm `ensure_handoff_excluded` qua `git rev-parse --git-path info/exclude`.
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()?
            .success()
    );
    let cwd = repo.to_string_lossy().to_string();

    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec(
        "claude-code",
        &[
            "claude".into(),
            "--model".into(),
            "opus".into(),
            "--add-dir".into(),
            "extra".into(),
        ],
        &cwd,
    )?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        name: Some("arch".into()),
        app: Some("claude-code".into()),
        cwd: Some(cwd.clone()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("done"), None, None, 5, 0)?;
    let sid = store.session_id_for_path(Source::Claude, "claude://s1")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 160_000,
            window_tokens: Some(200_000),
        },
    )?;
    store.link_terminal("t1", sid, "hook")?;

    let hc = interactive_hc("claude-code", "done");
    let git = FakeGit::default();
    // Tick 1: phát hiện 80% >= 70%, gửi yêu cầu bàn giao với if_idle=false (vì status="done").
    rotation::tick(&store, &Config::builtin(), &hc, &git, 1_000)?;
    assert_eq!(state(&store), "requested");
    let send_call = hc.calls.borrow()[0].clone();
    assert!(
        send_call.starts_with("send t1 if_idle=false force=false "),
        "{send_call}"
    );
    let exclude = std::fs::read_to_string(repo.join(".git/info/exclude"))?;
    assert!(
        exclude.lines().any(|l| l.trim() == ".agents/handoff/"),
        "{exclude}"
    );

    // Ghi tệp bàn giao đúng đường dẫn với marker ở dòng cuối (kèm CRLF).
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    let abs = repo.join(&rel);
    std::fs::write(
        &abs,
        "rotation_id: 1\r\nDa lam xong phan A, con phan B.\r\n<!-- agm:handoff-done -->\r\n",
    )?;
    store.set_terminal_status("t1", Some("done"), None, None, 6, 2_000)?;

    // Tick 2: handoff_ready → spawn t99 với `--` trước prompt 1 dòng ASCII, KHÔNG kill t1!
    hc.health.borrow_mut().busy.push("ram 99% > 95%".into());
    rotation::tick(&store, &Config::builtin(), &hc, &git, 2_000)?;
    assert_eq!(state(&store), "handoff_ready");
    assert!(!hc.calls.borrow().iter().any(|c| c.starts_with("run ")));
    hc.health.borrow_mut().busy.clear();
    rotation::tick(&store, &Config::builtin(), &hc, &git, 2_001)?;
    assert_eq!(state(&store), "awaiting_link");
    let calls = hc.calls.borrow().clone();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("kill") || c.starts_with("interrupt")),
        "{calls:?}"
    );
    let run_call = calls
        .iter()
        .find(|c| c.starts_with("run "))
        .expect("run call");
    assert!(
        run_call.contains("\"--add-dir\", \"extra\", \"--\", \"Read .agents/handoff/"),
        "{run_call}"
    );
    assert!(
        run_call.contains("\"agm.parent_rotation\": \"1\""),
        "{run_call}"
    );

    // `link_all` không ghép non terminal có `agm.parent_rotation`.
    let sid_new = store.session_id_for_path(Source::Claude, "claude://s2")?;
    store.set_meta(
        sid_new,
        &agmag::model::SessionMeta {
            session_id: "s2".into(),
            cwd: Some(cwd.clone()),
            cli_version: None,
            started_ms: Some(2_000),
        },
    )?;
    assert_eq!(agmag::correlate::link_all(&store)?, 0);

    // Nếu không phải hook thì Claude vẫn chưa tính là linked.
    store.link_terminal("t99", sid_new, "auto")?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 3_000)?;
    assert_eq!(state(&store), "awaiting_link");

    // Khi hook statusline gắn `link_source = "hook"` → hoàn tất và đánh dấu old handed_off + new managed.
    store.link_terminal("t99", sid_new, "hook")?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 4_000)?;
    assert_eq!(state(&store), "done");
    let old = store.terminal("t1")?.unwrap();
    let new = store.terminal("t99")?.unwrap();
    assert_eq!(old.handoff_state, "handed_off");
    assert_eq!(old.state, "live");
    assert!(new.managed);
    assert!(new.launch_spec.is_some());

    // Phiên cũ `handed_off` không bao giờ tự xoay vòng lần nữa.
    assert!(!rotation::start(&store, "t1", None, false, 5_000)?);
    Ok(())
}

#[test]
fn wsl_codex_rotation_respects_weekly_limit_and_keeps_old_session_on_failure() -> Result<()> {
    let (store, sid, tmp) = managed_at("codex", Source::Codex, 90)?;
    let mut t = store.terminal("t1")?.unwrap();
    t.labels.insert("agm.account".into(), "wsl".into());
    store.upsert_terminal(&t)?;
    store
        .conn()
        .execute("UPDATE sessions SET account='wsl' WHERE id=?1", [sid])?;
    let mut cfg = Config::builtin();
    cfg.accounts.insert(
        "wsl".into(),
        toml::from_str("env='wsl'\ndistro='Ubuntu-D'")?,
    );
    let hc = interactive_hc("codex", "idle");
    let git = FakeGit::default();
    let tick = |now| rotation::tick(&store, &cfg, &hc, &git, now);
    let quota = |provider: &str, ts_ms, used_percent| {
        store.insert_quota(&QuotaSnapshot {
            provider: provider.into(),
            ts_ms,
            windows: vec![QuotaWindow {
                window_minutes: 10080,
                used_percent,
                resets_at_s: 604800,
            }],
        })
    };
    for provider in ["codex", "codex@wsl"] {
        store.set_budget(&BudgetRow {
            scope: format!("provider:{provider}:10080"),
            unit: "percent".into(),
            soft: 80.,
            hard: 95.,
            action: "block".into(),
        })?;
    }
    quota("codex", 1000, 10.)?;
    quota("codex@wsl", 1000, 95.)?;
    go_idle(&store, 5);
    tick(1000)?;
    assert_eq!(state(&store), "pending");
    assert!(hc.calls.borrow().is_empty());
    quota("codex", 2000, 99.)?;
    quota("codex@wsl", 2000, 94.)?;
    tick(2000)?;
    assert_eq!(state(&store), "requested");
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(rel),
        "rotation_id: 1\nContinue work in the same Ubuntu-D directory.\n<!-- agm:handoff-done -->\n",
    )?;
    go_idle(&store, 6);
    quota("codex@wsl", 3000, 95.)?;
    tick(3000)?;
    assert_eq!(state(&store), "handoff_ready");
    assert_eq!(hc.calls.borrow().len(), 1);
    quota("codex@wsl", 4000, 0.)?;
    tick(4000)?;
    assert_eq!(state(&store), "awaiting_link");
    let next = store.terminal("t99")?.unwrap();
    assert_eq!(next.account(), "wsl");
    assert_eq!(next.app.as_deref(), Some("codex"));
    assert!(hc.calls.borrow()[1].contains(r#""wsl-exec", "--distro", "Ubuntu-D""#));
    store.finish_terminal("t99", Some(1), 4500)?;
    tick(5000)?;
    assert_eq!(state(&store), "needs_attention");
    let old = store.terminal("t1")?.unwrap();
    assert_eq!(old.state, "live");
    assert_eq!(old.session, Some(sid));
    assert_eq!(old.handoff_state, "active");
    Ok(())
}

#[test]
fn managed_rotation_waits_while_successor_provider_blocked() -> Result<()> {
    let (store, _, tmp) = managed_at("claude-code", Source::Claude, 80)?;
    go_idle(&store, 5);
    let cfg = Config::builtin();
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    block_claude_successor(&store, 1_000)?;

    for now in [1_000, 2_000] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "pending");
    }
    assert!(hc.calls.borrow().is_empty());
    assert!(!tmp.path().join(".agents/handoff").exists());
    assert_one_rotation_wait(&store)?;

    assert!(store.rm_budget("provider:claude:300")?);
    rotation::tick(&store, &cfg, &hc, &git, 3_000)?;
    assert_eq!(state(&store), "requested");
    let calls = hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send t1 "), "{calls:?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("kill ") || c.starts_with("interrupt "))
    );
    Ok(())
}

#[test]
fn pending_provider_wait_past_deadline_needs_attention() -> Result<()> {
    let (store, cfg, hc, _tmp) = pending_provider_wait(1)?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 2_000)?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 2_000)?;
    go_idle(&store, 5);
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 61_001)?;

    assert_eq!(state(&store), "needs_attention");
    let reason: String = store
        .conn()
        .query_row("SELECT detail FROM rotations", [], |r| r.get(0))?;
    assert!(
        reason.starts_with("provider blocked for more than 1 min: "),
        "{reason}"
    );
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].kind.as_deref(), Some("needs_attention"));
    assert!(hc.calls.borrow().is_empty());
    let source = store.terminal("t1")?.unwrap();
    assert_eq!(source.state, "live");
    assert_eq!(source.handoff_state, "active");
    assert_eq!(provider_wait_clock(&store)?, None);
    Ok(())
}

#[test]
fn pending_provider_wait_at_deadline_keeps_waiting() -> Result<()> {
    let (store, cfg, hc, _tmp) = pending_provider_wait(1)?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 61_000)?;
    assert_eq!(state(&store), "pending");
    assert_eq!(provider_wait_clock(&store)?, Some(1_000));
    assert_one_rotation_wait(&store)?;
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn provider_wait_without_deadline_waits_forever() -> Result<()> {
    let (store, cfg, hc, _tmp) = pending_provider_wait(0)?;
    let now = 1_000 + 10 * 24 * 60 * MIN;
    block_claude_successor(&store, now)?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), now)?;
    assert_eq!(state(&store), "pending");
    assert_eq!(provider_wait_clock(&store)?, Some(1_000));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn block_lifted_at_deadline_proceeds() -> Result<()> {
    let (store, cfg, hc, _tmp) = pending_provider_wait(1)?;
    assert_eq!(provider_wait_clock(&store)?, Some(1_000));
    assert!(store.rm_budget("provider:claude:300")?);
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 61_001)?;
    assert_eq!(state(&store), "requested");
    assert!(store.inbox(true)?.is_empty());
    assert!(hc.calls.borrow()[0].starts_with("send t1 "));
    Ok(())
}

#[test]
fn handoff_ready_provider_precheck_past_deadline_needs_attention() -> Result<()> {
    let (store, cfg, hc, _tmp) = handoff_ready_provider_wait()?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 62_001)?;
    assert_eq!(state(&store), "needs_attention");
    assert_eq!(
        hc.calls.borrow().len(),
        1,
        "only the handoff request was sent"
    );
    Ok(())
}

#[test]
fn handoff_ready_provider_precheck_at_deadline_keeps_waiting() -> Result<()> {
    let (store, cfg, hc, _tmp) = handoff_ready_provider_wait()?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 2_000 + MIN)?;
    assert_eq!(state(&store), "handoff_ready");
    assert_eq!(provider_wait_clock(&store)?, Some(2_000));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

fn handoff_ready_provider_wait() -> Result<(Store, Config, FakeHc, tempfile::TempDir)> {
    let (store, _, tmp) = managed_at("claude-code", Source::Claude, 80)?;
    go_idle(&store, 5);
    let mut cfg = Config::builtin();
    cfg.policy.provider_wait_max_min = 1;
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(rel),
        "rotation_id: 1\nCompleted work and next steps.\n<!-- agm:handoff-done -->\n",
    )?;
    go_idle(&store, 6);
    block_claude_successor(&store, 2_000)?;
    rotation::tick(&store, &cfg, &hc, &git, 2_000)?;
    assert_eq!(state(&store), "handoff_ready");
    assert_eq!(provider_wait_clock(&store)?, Some(2_000));
    Ok((store, cfg, hc, tmp))
}

#[test]
fn provider_wait_clock_clears_on_state_change() -> Result<()> {
    let (store, cfg, hc, _tmp) = pending_provider_wait(1)?;
    assert_eq!(provider_wait_clock(&store)?, Some(1_000));
    assert!(store.rm_budget("provider:claude:300")?);
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 2_000)?;
    assert_eq!(state(&store), "requested");
    assert_eq!(provider_wait_clock(&store)?, None);
    Ok(())
}

fn pending_provider_wait(max_min: u64) -> Result<(Store, Config, FakeHc, tempfile::TempDir)> {
    let (store, _, tmp) = managed_at("claude-code", Source::Claude, 80)?;
    go_idle(&store, 5);
    let mut cfg = Config::builtin();
    cfg.policy.provider_wait_max_min = max_min;
    let hc = interactive_hc("claude-code", "idle");
    block_claude_successor(&store, 1_000)?;
    rotation::tick(&store, &cfg, &hc, &FakeGit::default(), 1_000)?;
    assert_eq!(state(&store), "pending");
    Ok((store, cfg, hc, tmp))
}

fn provider_wait_clock(store: &Store) -> Result<Option<i64>> {
    Ok(store
        .conn()
        .query_row("SELECT provider_wait_ms FROM rotations", [], |r| r.get(0))?)
}

#[test]
fn handoff_ready_waits_while_blocked() -> Result<()> {
    let (store, _, tmp) = managed_at("claude-code", Source::Claude, 80)?;
    go_idle(&store, 5);
    let cfg = Config::builtin();
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
    assert_eq!(state(&store), "requested");
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(rel),
        "rotation_id: 1\nCompleted work and next steps.\n<!-- agm:handoff-done -->\n",
    )?;
    go_idle(&store, 6);
    hc.health.borrow_mut().busy.push("ram 99% > 95%".into());
    rotation::tick(&store, &cfg, &hc, &git, 2_000)?;
    assert_eq!(state(&store), "handoff_ready");
    hc.health.borrow_mut().busy.clear();

    block_claude_successor(&store, 3_000)?;
    for now in [3_000, 4_000] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "handoff_ready");
    }
    assert!(!hc.calls.borrow().iter().any(|c| c.starts_with("run ")));
    assert_one_rotation_wait(&store)?;

    assert!(store.rm_budget("provider:claude:300")?);
    rotation::tick(&store, &cfg, &hc, &git, 5_000)?;
    assert_eq!(state(&store), "awaiting_link");
    let calls = hc.calls.borrow();
    assert_eq!(calls.iter().filter(|c| c.starts_with("run ")).count(), 1);
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("kill ") || c.starts_with("interrupt "))
    );
    Ok(())
}

fn block_claude_successor(store: &Store, now: i64) -> Result<()> {
    store.set_budget(&BudgetRow {
        scope: "provider:claude:300".into(),
        unit: "percent".into(),
        soft: 80.0,
        hard: 95.0,
        action: "block".into(),
    })?;
    store.insert_quota(&QuotaSnapshot {
        provider: "claude".into(),
        ts_ms: now,
        windows: vec![QuotaWindow {
            window_minutes: 300,
            used_percent: 97.0,
            resets_at_s: now / 1_000 + 18_000,
        }],
    })
}

fn assert_one_rotation_wait(store: &Store) -> Result<()> {
    let mut waits = store
        .conn()
        .prepare("SELECT actor, target, detail, ok FROM actions WHERE kind = 'rotation_wait'")?;
    let mut rows = waits.query([])?;
    let row = rows.next()?.expect("rotation wait action");
    assert_eq!(row.get::<_, String>("actor")?, agmag::policy::POLICY_ACTOR);
    assert_eq!(row.get::<_, String>("target")?, "t1");
    assert!(
        row.get::<_, String>("detail")?
            .contains("exceeded the hard limit")
    );
    assert!(!row.get::<_, bool>("ok")?);
    assert!(rows.next()?.is_none(), "duplicate rotation wait action");
    Ok(())
}

#[test]
fn pending_rotation_cancels_when_context_drops_below_warn() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec(
        "codex",
        &["codex".into()],
        &tmp.path().to_string_lossy(),
    )?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(tmp.path().to_string_lossy().into()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 0)?;
    let sid = store.session_id_for_path(Source::Codex, "codex://s1")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 380_000,
            window_tokens: Some(475_000),
        },
    )?;
    store.link_terminal("t1", sid, "auto")?;

    let hc = FakeHc::default();
    let git = FakeGit::default();
    rotation::tick(&store, &Config::builtin(), &hc, &git, 1_000)?;
    assert_eq!(state(&store), "pending");

    // Sau /compact, ngữ cảnh giảm xuống dưới ctx_warn (50%) → hủy pending.
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 2,
            used_tokens: 100_000,
            window_tokens: Some(475_000),
        },
    )?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 2_000)?;
    assert_eq!(state(&store), "cancelled");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn codex_rotation_continues_if_old_exits_after_handoff_ready_and_links_by_tag() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec(
        "codex",
        &["codex".into(), "-m".into(), "gpt-6.1-sol".into()],
        &cwd,
    )?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(cwd.clone()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("idle"), None, None, 1, 0)?;
    let sid = store.session_id_for_path(Source::Codex, "codex://old")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 380_000,
            window_tokens: Some(475_000),
        },
    )?;
    store.link_terminal("t1", sid, "auto")?;

    let hc = interactive_hc("codex", "idle");
    let git = FakeGit::default();
    rotation::tick(&store, &Config::builtin(), &hc, &git, 1_000)?;
    assert_eq!(state(&store), "requested");

    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(&rel),
        "rotation_id: 1\nNoi dung ban giao day du cho codex.\n<!-- agm:handoff-done -->\n",
    )?;
    store.set_terminal_status("t1", Some("idle"), None, None, 2, 2_000)?;
    // Phiên cũ thoát ngay sau khi chuyển sang handoff_ready vẫn phải mở/ghép tiếp.
    store.conn().execute(
        "UPDATE rotations SET state = 'handoff_ready', handoff_ms = 2000",
        [],
    )?;
    store.finish_terminal("t1", Some(0), 2_500)?;
    rotation::tick(&store, &Config::builtin(), &hc, &git, 3_000)?;
    assert_eq!(state(&store), "awaiting_link");

    // Codex ghi `<environment_context>` làm turn user đầu tiên, sau đó mới tới turn chứa `[agm-rot:1]`.
    let sid_new = store.session_id_for_path(Source::Codex, "codex://new")?;
    store.set_meta(
        sid_new,
        &agmag::model::SessionMeta {
            session_id: "new".into(),
            cwd: Some(cwd),
            cli_version: None,
            started_ms: Some(3_000),
        },
    )?;
    store.insert_turn(
        sid_new,
        &agmag::model::TurnSummary {
            ts_ms: 3_010,
            role: agmag::model::Role::User,
            summary: "<environment_context>...</environment_context>".into(),
            byte_offset: 0,
        },
    )?;
    store.insert_turn(
        sid_new,
        &agmag::model::TurnSummary {
            ts_ms: 3_020,
            role: agmag::model::Role::User,
            summary: "[agm-rot:1] Read .agents/handoff/1-1000.md...".into(),
            byte_offset: 100,
        },
    )?;

    rotation::tick(&store, &Config::builtin(), &hc, &git, 4_000)?;
    assert_eq!(state(&store), "done");
    assert_eq!(store.terminal("t99")?.unwrap().session, Some(sid_new));
    assert_eq!(store.terminal("t1")?.unwrap().handoff_state, "handed_off");
    Ok(())
}

#[test]
fn link_timeout_moves_to_needs_attention() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(cwd.clone()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.upsert_terminal(&TerminalRow {
        address: "t99".into(),
        app: Some("codex".into()),
        cwd: Some(cwd.clone()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, new_terminal, app, cwd, state, requested_ms, updated_ms)
         VALUES ('t1', 't99', 'codex', ?1, 'awaiting_link', 1000, 1000)",
        [&cwd],
    )?;
    rotation::tick(
        &store,
        &Config::builtin(),
        &FakeHc::default(),
        &FakeGit::default(),
        7 * MIN,
    )?;
    assert_eq!(state(&store), "needs_attention");
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.kind.as_deref() == Some("needs_attention"))
    );
    Ok(())
}

#[test]
fn manual_rotate_is_not_cancelled_below_ctx_warn() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec("codex", &["codex".into()], &cwd)?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(cwd),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("idle"), None, None, 1, 0)?;
    let sid = store.session_id_for_path(Source::Codex, "codex://s-manual")?;
    // Chỉ dùng 10% ngữ cảnh (< ctx_warn 50%) — gọi tay `agm rotate` vẫn phải chạy, không được hủy.
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 47_500,
            window_tokens: Some(475_000),
        },
    )?;
    store.link_terminal("t1", sid, "auto")?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let hc = interactive_hc("codex", "idle");
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 2_000)?;
    assert_eq!(state(&store), "requested");
    assert_eq!(hc.calls.borrow().len(), 1);
    Ok(())
}

#[test]
fn unmanaged_claude_and_codex_warn_at_ctx_rotate() -> Result<()> {
    for (app, source, path, window) in [
        (
            "claude-code",
            Source::Claude,
            "claude://unmanaged",
            200_000_u64,
        ),
        ("codex", Source::Codex, "codex://unmanaged", 475_000_u64),
    ] {
        let store = Store::open_in_memory()?;
        store.upsert_terminal(&TerminalRow {
            address: "t1".into(),
            name: Some("tay".into()),
            app: Some(app.into()),
            state: "live".into(),
            ..Default::default()
        })?;
        let sid = store.session_id_for_path(source, path)?;
        // 86% ngữ cảnh (≥ ctx_rotate) ở tick đầu.
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: 1,
                used_tokens: window * 86 / 100,
                window_tokens: Some(window),
            },
        )?;
        store.link_terminal("t1", sid, "hook")?;

        let hc = FakeHc::default();
        rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 1_000)?;
        // % tăng lên 87% → nội dung cảnh báo đổi nhưng không được mở thêm mục mới.
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: 2,
                used_tokens: window * 87 / 100,
                window_tokens: Some(window),
            },
        )?;
        rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 2_000)?;

        // Không tạo rotation, không gọi hc, chỉ có đúng 1 cảnh báo `rotation`/`unmanaged` mang % mới nhất.
        let rot_cnt: i64 = store
            .conn()
            .query_row("SELECT COUNT(*) FROM rotations", [], |r| r.get(0))?;
        assert_eq!(rot_cnt, 0, "{app}");
        assert!(hc.calls.borrow().is_empty(), "{app}");
        let warns: Vec<_> = store
            .inbox(false)?
            .into_iter()
            .filter(|i| i.source == "rotation" && i.kind.as_deref() == Some("unmanaged"))
            .collect();
        assert_eq!(warns.len(), 1, "{app}: {warns:?}");
        assert!(warns[0].text.contains("agm manage t1"), "{app}");
        assert!(warns[0].text.contains(&format!("({app})")), "{app}");
        assert!(warns[0].text.contains("87%"), "{app}: {}", warns[0].text);
    }
    Ok(())
}

#[test]
fn ctx_rotate_triggers_from_catalog_only_window() -> Result<()> {
    let catalog = r#"{"data":[{"providerID":"opencode-go","id":"fixture-kimi","limit":{"context":1000000}}]}"#;
    let mut cfg = Config::builtin();
    cfg.opencode_models = Some(agmag::opencode_models::ModelCatalog::from_json(catalog)?);
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        name: Some("w-a-1".into()),
        app: Some("opencode".into()),
        cwd: Some(r"D:\w".into()),
        task: Some("a".into()),
        role: Some("worker".into()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 0)?;
    let sid = store.session_id_for_path(Source::OpenCode, "opencode://catalog-only")?;
    store.set_model(sid, "opencode-go/fixture-kimi")?;
    // 80% của 1 000 000 token (≥ ctx_rotate 70%) nhưng phiên chỉ có cửa sổ từ danh mục.
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 800_000,
            window_tokens: None,
        },
    )?;
    store.link_terminal("t1", sid, "auto")?;

    rotation::tick(&store, &cfg, &FakeHc::default(), &FakeGit::default(), 0)?;

    assert_eq!(state(&store), "pending");
    let pct: Option<f64> = store
        .conn()
        .query_row("SELECT ctx_pct FROM rotations", [], |r| r.get(0))?;
    assert_eq!(pct, Some(80.0));
    Ok(())
}

/// Terminal mở tay: shell `cwd` là gốc repo, người dùng `cd` sang dự án khác rồi gõ `claude`.
/// `launch_spec.cwd` (thư mục người dùng đã xác nhận ở `agm manage`) phải thắng `terminals.cwd`.
#[test]
fn rotation_start_uses_launch_spec_cwd_over_terminal_cwd() -> Result<()> {
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec("codex", &["codex".into()], r"D:\Project\other")?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(r"D:\Project\shell-root".into()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let cwd: String = store
        .conn()
        .query_row("SELECT cwd FROM rotations", [], |r| r.get(0))?;
    assert_eq!(cwd, r"D:\Project\other");
    Ok(())
}

/// Terminal do hc sinh (OpenCode) không có `launch_spec`: giữ nguyên hành vi cũ — lấy `terminals.cwd`.
#[test]
fn rotation_start_without_launch_spec_keeps_terminal_cwd() -> Result<()> {
    let store = Store::open_in_memory()?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("opencode".into()),
        cwd: Some(r"D:\w".into()),
        state: "live".into(),
        ..Default::default()
    })?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let cwd: String = store
        .conn()
        .query_row("SELECT cwd FROM rotations", [], |r| r.get(0))?;
    assert_eq!(cwd, r"D:\w");
    Ok(())
}

/// `launch_spec.cwd` rỗng (spec ghi tay/cũ) → rơi về `terminals.cwd`, không ghi `NULL`.
#[test]
fn rotation_start_blank_spec_cwd_falls_back_to_terminal_cwd() -> Result<()> {
    let store = Store::open_in_memory()?;
    let mut spec = agmag::launch::parse_launch_spec("codex", &["codex".into()], r"D:\x")?;
    spec.cwd = "  ".into();
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(r"D:\Project\shell-root".into()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let cwd: Option<String> = store
        .conn()
        .query_row("SELECT cwd FROM rotations", [], |r| r.get(0))?;
    assert_eq!(cwd.as_deref(), Some(r"D:\Project\shell-root"));
    Ok(())
}

/// Bàn giao của phiên managed phải trỏ vào thư mục của `launch_spec`, không phải thư mục shell.
#[test]
fn managed_handoff_targets_launch_spec_cwd() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let shell_root = tmp.path().join("shell-root");
    let project = tmp.path().join("project-a");
    std::fs::create_dir_all(&shell_root)?;
    std::fs::create_dir_all(&project)?;
    let store = Store::open_in_memory()?;
    let spec =
        agmag::launch::parse_launch_spec("codex", &["codex".into()], &project.to_string_lossy())?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(shell_root.to_string_lossy().to_string()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("idle"), None, None, 1, 0)?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let hc = interactive_hc("codex", "idle");
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 1_500)?;
    assert_eq!(state(&store), "requested");

    let (cwd, rel): (String, String) =
        store
            .conn()
            .query_row("SELECT cwd, handoff_path FROM rotations", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    assert_eq!(cwd, project.to_string_lossy());
    assert_eq!(
        project.join(&rel).parent(),
        Some(project.join(".agents/handoff").as_path()),
        "rel={rel}"
    );
    assert!(
        !shell_root.join(".agents").exists(),
        "không được ghi bàn giao vào thư mục shell {}",
        shell_root.display()
    );
    let calls = hc.calls.borrow();
    assert!(
        calls[0].contains(&rel),
        "lệnh bàn giao phải trỏ tệp {rel}: {calls:?}"
    );
    Ok(())
}

#[test]
fn requested_continues_when_handoff_file_ready_even_if_old_exited() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec("codex", &["codex".into()], &cwd)?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        cwd: Some(cwd.clone()),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("idle"), None, None, 1, 0)?;

    assert!(rotation::start(&store, "t1", None, true, 1_000)?);
    let hc = interactive_hc("codex", "idle");
    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 1_500)?;
    assert_eq!(state(&store), "requested");

    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(&rel),
        "rotation_id: 1\nNoi dung ban giao da hoan tat.\n<!-- agm:handoff-done -->\n",
    )?;
    store.finish_terminal("t1", Some(0), 2_000)?;

    rotation::tick(&store, &Config::builtin(), &hc, &FakeGit::default(), 2_500)?;
    assert_eq!(state(&store), "awaiting_link");
    assert_eq!(store.terminal("t99")?.unwrap().state, "live");
    Ok(())
}

#[cfg(windows)]
#[test]
fn rotation_successor_without_brief_needs_attention_not_respawn() -> Result<()> {
    with_worker_template("rotation_successor_without_brief_child")
}

#[cfg(windows)]
fn with_worker_template(test: &str) -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("worker-mid.md"),
        "---\ncommand: opencode --agent worker\n---\nBạn là thợ.\n",
    )?;
    let out = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .env("AGM_HC_TEMPLATES", dir.path())
        .env("AGM_ROT_TEMPLATE_CHILD", "1")
        .output()?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn rotation_successor_without_brief_child() -> Result<()> {
    if std::env::var_os("AGM_ROT_TEMPLATE_CHILD").is_none() {
        return Ok(());
    }
    let store = setup("opencode", "idle")?;
    // `hc run worker-mid` lỗi thiếu sh → chạy thẳng command:, nhưng phiên mới kết thúc trước khi nhận brief.
    let hc = FakeHc {
        missing_sh_for: Some("worker-mid".into()),
        apps: vec![("t1".into(), "opencode".into())],
        get_responses: [(
            "t99".into(),
            serde_json::json!({"address":"t99", "state":"finished"}),
        )]
        .into(),
        ..Default::default()
    };
    let git = FakeGit {
        touched: Some("abc123".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &Config::builtin(), &hc, &git, 0)?;
    go_idle(&store, 6);
    rotation::tick(&store, &Config::builtin(), &hc, &git, MIN)?;
    assert_eq!(state(&store), "needs_attention");
    let new: Option<String> =
        store
            .conn()
            .query_row("SELECT new_terminal FROM rotations", [], |r| r.get(0))?;
    assert_eq!(new.as_deref(), Some("t99"));
    let inbox = store.inbox(true)?;
    assert!(
        inbox
            .iter()
            .any(|i| i.source == "spawn" && i.text.contains("Bạn là thợ.")),
        "{inbox:?}"
    );
    // Phiên mới đã mở: không được bảo người dùng `agm spawn` lại (sẽ sinh trùng thợ).
    let rot = inbox
        .iter()
        .find(|i| i.source == "rotation")
        .expect("cần mục hộp thư rotation");
    assert!(rot.text.contains("t99"), "{}", rot.text);
    assert!(!rot.text.contains("agm spawn"), "{}", rot.text);
    Ok(())
}

/// Terminal `app` đã bật quản lý, liên kết với phiên dùng `pct`% ngữ cảnh.
fn managed_at(app: &str, source: Source, pct: u64) -> Result<(Store, i64, tempfile::TempDir)> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    let exe = if app == "codex" { "codex" } else { "claude" };
    let spec = agmag::launch::parse_launch_spec(app, &[exe.into()], &cwd)?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some(app.into()),
        cwd: Some(cwd),
        state: "live".into(),
        ..Default::default()
    })?;
    store.set_terminal_launch("t1", true, Some(&spec.to_json()?))?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 0)?;
    let sid = store.session_id_for_path(source, &format!("{app}://ctx"))?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: pct * 1_000,
            window_tokens: Some(100_000),
        },
    )?;
    store.link_terminal("t1", sid, "hook")?;
    Ok((store, sid, tmp))
}

fn rotation_count(store: &Store) -> Result<i64> {
    Ok(store
        .conn()
        .query_row("SELECT COUNT(*) FROM rotations", [], |r| r.get(0))?)
}

#[test]
fn managed_claude_and_codex_rotate_at_interactive_threshold() -> Result<()> {
    for (app, source) in [("claude-code", Source::Claude), ("codex", Source::Codex)] {
        // 45% < 50%: chưa xoay vòng.
        let (store, _sid, _tmp) = managed_at(app, source.clone(), 45)?;
        rotation::tick(
            &store,
            &Config::builtin(),
            &FakeHc::default(),
            &FakeGit::default(),
            1_000,
        )?;
        assert_eq!(rotation_count(&store)?, 0, "{app} 45%");

        // 55% ≥ 50% (dưới ngưỡng chung 70%): bắt đầu xoay vòng.
        let (store, _sid, _tmp) = managed_at(app, source, 55)?;
        rotation::tick(
            &store,
            &Config::builtin(),
            &FakeHc::default(),
            &FakeGit::default(),
            1_000,
        )?;
        assert_eq!(state(&store), "pending", "{app} 55%");
    }
    Ok(())
}

#[test]
fn opencode_worker_keeps_shared_ctx_rotate() -> Result<()> {
    let store = setup("opencode", "working")?;
    let sid = store.session_id_for_path(Source::OpenCode, "opencode://s")?;
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 2,
            used_tokens: 55_000,
            window_tokens: Some(100_000),
        },
    )?;
    rotation::tick(
        &store,
        &Config::builtin(),
        &FakeHc::default(),
        &FakeGit::default(),
        1_000,
    )?;
    assert_eq!(rotation_count(&store)?, 0);
    Ok(())
}

/// Vòng tự động của Claude/Codex chỉ hủy khi ngữ cảnh xuống dưới `interactive_ctx_warn` (40%), không phải 50%.
#[test]
fn interactive_pending_cancels_only_below_interactive_warn() -> Result<()> {
    let (store, sid, _tmp) = managed_at("codex", Source::Codex, 55)?;
    let git = FakeGit::default();
    rotation::tick(&store, &Config::builtin(), &FakeHc::default(), &git, 1_000)?;
    assert_eq!(state(&store), "pending");

    let at = |pct: u64, ts: i64| {
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: ts,
                used_tokens: pct * 1_000,
                window_tokens: Some(100_000),
            },
        )
    };
    at(45, 2)?;
    rotation::tick(&store, &Config::builtin(), &FakeHc::default(), &git, 2_000)?;
    assert_eq!(state(&store), "pending", "45% ≥ 40%: giữ vòng");
    at(30, 3)?;
    rotation::tick(&store, &Config::builtin(), &FakeHc::default(), &git, 3_000)?;
    assert_eq!(state(&store), "cancelled", "30% < 40%: hủy");
    Ok(())
}

/// Phiên Claude/Codex chưa `agm manage`: cảnh báo `unmanaged` ở 50% (không còn đợi 70%), chưa có ở 45%.
#[test]
fn unmanaged_claude_and_codex_warn_at_interactive_rotate() -> Result<()> {
    for app in ["claude-code", "codex"] {
        for (pct, expect) in [(45_u64, 0_usize), (55, 1)] {
            let store = Store::open_in_memory()?;
            store.upsert_terminal(&TerminalRow {
                address: "t1".into(),
                app: Some(app.into()),
                state: "live".into(),
                ..Default::default()
            })?;
            let sid =
                store.session_id_for_path(Source::Claude, &format!("claude://{app}-{pct}"))?;
            store.set_context(
                sid,
                &ContextSnapshot {
                    ts_ms: 1,
                    used_tokens: pct * 1_000,
                    window_tokens: Some(100_000),
                },
            )?;
            store.link_terminal("t1", sid, "hook")?;
            rotation::tick(
                &store,
                &Config::builtin(),
                &FakeHc::default(),
                &FakeGit::default(),
                1_000,
            )?;
            let warns = store
                .inbox(false)?
                .into_iter()
                .filter(|i| i.source == "rotation" && i.kind.as_deref() == Some("unmanaged"))
                .count();
            assert_eq!(warns, expect, "{app} {pct}%");
            assert_eq!(rotation_count(&store)?, 0, "{app} {pct}%");
        }
    }
    Ok(())
}

/// Ngưỡng hủy theo app của vòng xoay (đã chọn nhánh interactive), không theo `terminals.app` hiện tại.
#[test]
fn interactive_cancel_uses_rotation_app_and_covers_claude() -> Result<()> {
    for (app, source) in [("claude-code", Source::Claude), ("codex", Source::Codex)] {
        let (store, sid, _tmp) = managed_at(app, source, 55)?;
        let git = FakeGit::default();
        rotation::tick(&store, &Config::builtin(), &FakeHc::default(), &git, 1_000)?;
        assert_eq!(state(&store), "pending", "{app}");
        // App của terminal bị xóa sau khi vòng đã bắt đầu; vòng vẫn là của Claude/Codex.
        store
            .conn()
            .execute("UPDATE terminals SET app = NULL WHERE address = 't1'", [])?;
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: 2,
                used_tokens: 45_000,
                window_tokens: Some(100_000),
            },
        )?;
        rotation::tick(&store, &Config::builtin(), &FakeHc::default(), &git, 2_000)?;
        assert_eq!(state(&store), "pending", "{app}: 45% ≥ 40% không được hủy");
    }
    Ok(())
}

#[test]
fn rotation_waits_for_health_before_retiring_opencode_worker() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET template='opencode'", [])?;
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    let cfg = Config::builtin();
    rotation::tick(&store, &cfg, &hc, &git, 0)?;
    go_idle(&store, 6);
    hc.calls.borrow_mut().clear();
    hc.health.borrow_mut().busy.push("ram 99% > 95%".into());
    rotation::tick(&store, &cfg, &hc, &git, MIN)?;
    assert_eq!(state(&store), "requested");
    assert!(hc.calls.borrow().is_empty());
    hc.health.borrow_mut().busy.clear();
    rotation::tick(&store, &cfg, &hc, &git, 2 * MIN)?;
    assert_eq!(state(&store), "done");
    Ok(())
}

#[test]
fn concurrent_start_inserts_one_rotation() -> Result<()> {
    use std::ffi::{c_int, c_void};
    use std::sync::mpsc;
    use std::time::Duration;

    type Schedule = (mpsc::Sender<()>, mpsc::Receiver<()>);
    const WAIT: Duration = Duration::from_secs(5);

    // SAFETY: context must point to a live, aligned Schedule for every call. Only the
    // worker thread may access its Receiver, and calls must not overlap or reenter.
    unsafe extern "C" fn on_busy(context: *mut c_void, attempts: c_int) -> c_int {
        // SAFETY: the registration below passes the original Schedule pointer and
        // keeps it valid for this shared borrow. No reference escapes the callback.
        let (waiting, resume) = unsafe { &*context.cast::<Schedule>() };
        c_int::from(attempts == 0 && waiting.send(()).is_ok() && resume.recv_timeout(WAIT).is_ok())
    }

    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("rotations.db");
    let store = Store::open(&db)?;
    store.upsert_terminal(&TerminalRow {
        address: "t1".into(),
        app: Some("codex".into()),
        state: "live".into(),
        managed: true,
        ..Default::default()
    })?;
    let (ready, worker_ready) = mpsc::channel();
    let (start, worker_start) = mpsc::channel();
    let (waiting, worker_waiting) = mpsc::channel();
    let (resume, worker_resume) = mpsc::channel();
    let worker = std::thread::spawn(move || -> Result<bool> {
        let mut schedule: Schedule = (waiting, worker_resume);
        let other = Store::open(&db)?;
        // SAFETY: SQLite invokes on_busy synchronously on this worker's private connection.
        // The handler never calls SQLite. schedule stays in place and is otherwise unused,
        // and reverse declaration order drops other before schedule even on early returns.
        let rc = unsafe {
            rusqlite::ffi::sqlite3_busy_handler(
                other.conn().handle(),
                Some(on_busy),
                std::ptr::from_mut(&mut schedule).cast(),
            )
        };
        assert_eq!(rc, rusqlite::ffi::SQLITE_OK);
        ready.send(())?;
        worker_start.recv_timeout(WAIT)?;
        rotation::start(&other, "t1", None, true, 1)
    });
    worker_ready.recv_timeout(WAIT)?;
    let writer = store.conn().unchecked_transaction()?;
    writer.execute(
        "UPDATE terminals SET state = 'live' WHERE address = 't1'",
        [],
    )?;
    start.send(())?;
    worker_waiting.recv_timeout(WAIT)?;

    // Keep the competing call paused at its write while this connection starts first.
    writer.commit()?;
    assert!(rotation::start(&store, "t1", Some(80.0), false, 2)?);
    resume.send(())?;
    let second = worker.join().expect("manual start worker")?;
    assert!(!second);
    assert_eq!(rotation_count(&store)?, 1);
    Ok(())
}

#[test]
fn start_on_two_terminals_inserts_two() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store.upsert_terminal(&TerminalRow {
        address: "t2".into(),
        app: Some("codex".into()),
        state: "live".into(),
        managed: true,
        ..Default::default()
    })?;

    assert!(rotation::start(&store, "t1", None, false, 1)?);
    assert!(!rotation::start(&store, "t1", None, true, 2)?);
    assert!(store.conn().is_autocommit());
    assert!(rotation::start(&store, "t2", None, true, 3)?);
    assert_eq!(rotation_count(&store)?, 2);
    Ok(())
}

#[test]
fn start_rolls_back_on_insert_error() -> Result<()> {
    let store = setup("opencode", "idle")?;
    // FAIL preserves earlier trigger writes unless the whole transaction is rolled back.
    store.conn().execute_batch(
        "CREATE TEMP TRIGGER fail_rotation BEFORE INSERT ON rotations BEGIN
             UPDATE terminals SET state = 'finished' WHERE address = NEW.old_terminal;
             SELECT RAISE(FAIL, 'rotation insert failed');
         END;",
    )?;

    let err = rotation::start(&store, "t1", None, true, 1).unwrap_err();
    assert!(err.to_string().contains("rotation insert failed"), "{err}");
    assert!(store.conn().is_autocommit());
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    assert_eq!(rotation_count(&store)?, 0);

    store.conn().execute_batch("DROP TRIGGER fail_rotation;")?;
    assert!(rotation::start(&store, "t1", None, true, 2)?);
    assert_eq!(rotation_count(&store)?, 1);
    Ok(())
}

#[test]
fn cancelled_is_a_terminal_outcome() -> Result<()> {
    let (store, sid, _tmp) = managed_at("codex", Source::Codex, 55)?;
    let cfg = Config::builtin();
    let hc = FakeHc::default();
    let git = FakeGit::default();
    rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
    assert_eq!(state(&store), "pending");

    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 2,
            used_tokens: 30_000,
            window_tokens: Some(100_000),
        },
    )?;
    for now in [2_000, 3_000] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
    }
    // R2: cancellation is an accepted terminal outcome, never automatically resumed.
    assert_eq!(state(&store), "cancelled");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn busy_pending_warns_once_and_waits() -> Result<()> {
    for app in ["opencode", "claude-code", "codex"] {
        let (store, _tmp) = if app == "opencode" {
            (setup(app, "working")?, tempfile::tempdir()?)
        } else {
            let (store, _, tmp) = managed_at(app, Source::Codex, 80)?;
            (store, tmp)
        };
        let cfg = Config::builtin();
        let hc = interactive_hc(app, "working");
        let git = FakeGit::default();
        rotation::tick(&store, &cfg, &hc, &git, 1_000)?;

        let deadline = 1_000 + i64::try_from(cfg.policy.handoff_timeout_min)? * MIN;
        for now in [deadline + 1, 2 * deadline, 3 * deadline] {
            rotation::tick(&store, &cfg, &hc, &git, now)?;
        }
        assert_eq!(state(&store), "pending", "{app}");
        assert!(hc.calls.borrow().is_empty(), "{app}");
        let items = store.inbox(true)?;
        assert_eq!(items.len(), 1, "{app}: {items:?}");
        assert_eq!(items[0].source, "rotation");
        assert_eq!(items[0].kind.as_deref(), Some("waiting_idle"));
        assert_eq!(items[0].terminal.as_deref(), Some("t1"));
        assert!(items[0].text.contains("rotation 1"), "{}", items[0].text);
        assert!(items[0].text.contains("t1"), "{}", items[0].text);
    }
    Ok(())
}

#[test]
fn busy_pending_before_timeout_no_warning() -> Result<()> {
    for app in ["opencode", "claude-code", "codex"] {
        let (store, _tmp) = if app == "opencode" {
            (setup(app, "working")?, tempfile::tempdir()?)
        } else {
            let (store, _, tmp) = managed_at(app, Source::Codex, 80)?;
            (store, tmp)
        };
        let cfg = Config::builtin();
        let hc = FakeHc::default();
        let git = FakeGit::default();
        rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
        let deadline = 1_000 + i64::try_from(cfg.policy.handoff_timeout_min)? * MIN;
        for now in [deadline - 1, deadline] {
            rotation::tick(&store, &cfg, &hc, &git, now)?;
            assert_eq!(state(&store), "pending", "{app}");
            assert!(store.inbox(true)?.is_empty(), "{app}");
            assert!(hc.calls.borrow().is_empty(), "{app}");
        }
    }
    Ok(())
}

#[test]
fn idle_pending_blocked_by_provider_never_warns_waiting_idle() -> Result<()> {
    let (store, _, _tmp) = managed_at("claude-code", Source::Claude, 80)?;
    go_idle(&store, 5);
    let cfg = Config::builtin();
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    let deadline = 1_000 + i64::try_from(cfg.policy.handoff_timeout_min)? * MIN;
    for now in [1_000, deadline + 1, 2 * deadline] {
        block_claude_successor(&store, now)?;
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "pending");
    }
    assert!(hc.calls.borrow().is_empty());
    assert!(
        !store
            .inbox(true)?
            .iter()
            .any(|i| i.kind.as_deref() == Some("waiting_idle"))
    );
    Ok(())
}

#[test]
fn pending_wait_detail_keeps_first_seen_for_busy_warning() -> Result<()> {
    let (store, _, _tmp) = managed_at("claude-code", Source::Claude, 80)?;
    let cfg = Config::builtin();
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
    go_idle(&store, 5);
    block_claude_successor(&store, 2_000)?;
    rotation::tick(&store, &cfg, &hc, &git, 2_000)?;
    store.set_terminal_status("t1", Some("working"), None, None, 5, 3_000)?;
    let deadline = 1_000 + i64::try_from(cfg.policy.handoff_timeout_min)? * MIN;
    rotation::tick(&store, &cfg, &hc, &git, deadline + 1)?;
    assert_eq!(state(&store), "pending");
    assert!(hc.calls.borrow().is_empty());
    let items = store.inbox(true)?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind.as_deref(), Some("waiting_idle"));
    Ok(())
}

#[test]
fn interactive_blocked_spawn_times_out_to_attention() -> Result<()> {
    let (store, _, tmp) = managed_at("claude-code", Source::Claude, 80)?;
    let mut cfg = Config::builtin();
    cfg.policy.spawn_wait_max_min = 1;
    let hc = interactive_hc("claude-code", "idle");
    let git = FakeGit::default();
    go_idle(&store, 5);
    rotation::tick(&store, &cfg, &hc, &git, 1_000)?;
    assert_eq!(state(&store), "requested");
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |row| row.get(0))?;
    std::fs::write(
        tmp.path().join(rel),
        "rotation_id: 1\nCompleted work and next steps.\n<!-- agm:handoff-done -->\n",
    )?;
    go_idle(&store, 6);
    hc.health
        .borrow_mut()
        .busy
        .push("RAM above the limit".into());
    rotation::tick(&store, &cfg, &hc, &git, 2_000)?;
    assert_eq!(state(&store), "handoff_ready");

    hc.calls.borrow_mut().clear();
    // A later wait detail must not restart the deadline measured from handoff_ms.
    store.conn().execute(
        "UPDATE rotations SET updated_ms = 3000 WHERE state = 'handoff_ready'",
        [],
    )?;
    let deadline = 2_000 + i64::try_from(cfg.policy.spawn_wait_max_min)? * MIN;
    for now in [deadline - 1, deadline] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "handoff_ready");
    }
    for now in [deadline + 1, 2 * deadline] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "needs_attention");
    }
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    assert!(hc.calls.borrow().is_empty());
    let items = store.inbox(true)?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind.as_deref(), Some("needs_attention"));
    Ok(())
}

#[test]
fn blocked_spawn_before_deadline_keeps_waiting() -> Result<()> {
    for app in ["opencode", "claude-code", "codex"] {
        let (store, tmp) = if app == "opencode" {
            (setup(app, "idle")?, tempfile::tempdir()?)
        } else {
            let (store, _, tmp) = managed_at(app, Source::Codex, 80)?;
            go_idle(&store, 5);
            (store, tmp)
        };
        let mut cfg = Config::builtin();
        cfg.policy.spawn_wait_max_min = 1;
        let hc = FakeHc::default();
        hc.health
            .borrow_mut()
            .busy
            .push("RAM above the limit".into());
        let git = FakeGit {
            touched: Some("abc".into()),
            clean: true,
            ..Default::default()
        };
        assert!(rotation::start(&store, "t1", None, true, 0)?);
        let waiting = if app == "opencode" {
            "requested"
        } else {
            "handoff_ready"
        };
        store.conn().execute(
            "UPDATE rotations SET state = ?1, requested_ms = 1000, handoff_ms = 2000,
             head_before = 'base', turn_before = 4, handoff_path = '.agents/handoff/1.md', cwd = ?2",
            rusqlite::params![waiting, tmp.path().to_string_lossy()],
        )?;
        let deadline = if app == "opencode" {
            1_000 + i64::try_from(cfg.policy.handoff_timeout_min + 1)? * MIN
        } else {
            2_000 + MIN
        };
        rotation::tick(&store, &cfg, &hc, &git, deadline - 1)?;
        assert_eq!(state(&store), waiting, "{app}");
        assert_eq!(store.terminal("t1")?.unwrap().state, "live", "{app}");
        assert!(hc.calls.borrow().is_empty(), "{app}");
        assert!(store.inbox(true)?.is_empty(), "{app}");
    }
    Ok(())
}

#[test]
fn opencode_blocked_spawn_times_out_to_attention() -> Result<()> {
    let store = setup("opencode", "idle")?;
    store
        .conn()
        .execute("UPDATE terminals SET template='opencode'", [])?;
    let cfg = Config::builtin();
    let hc = opencode_hc();
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &cfg, &hc, &git, 0)?;
    assert_eq!(state(&store), "requested");
    go_idle(&store, 6);
    hc.calls.borrow_mut().clear();
    hc.health
        .borrow_mut()
        .busy
        .push("RAM above the limit".into());

    let deadline =
        i64::try_from(cfg.policy.handoff_timeout_min + cfg.policy.spawn_wait_max_min)? * MIN;
    for now in [deadline - 1, deadline] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "requested");
        assert_eq!(store.terminal("t1")?.unwrap().state, "live");
        assert!(hc.calls.borrow().is_empty());
    }
    for now in [deadline + 1, 2 * deadline] {
        rotation::tick(&store, &cfg, &hc, &git, now)?;
        assert_eq!(state(&store), "needs_attention");
    }
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    let items = store.inbox(true)?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind.as_deref(), Some("needs_attention"));
    Ok(())
}

#[test]
fn rotation_blocked_provider_fails_before_kill_even_when_quota_disabled() -> Result<()> {
    let store = setup("opencode", "idle")?;
    let hc = FakeHc::default();
    let mut cfg = provider_block_config();
    cfg.policy.disabled_quota_providers = vec!["opencode-go".into()];
    let git = FakeGit {
        touched: Some("abc".into()),
        clean: true,
        ..Default::default()
    };
    rotation::tick(&store, &cfg, &hc, &git, 0)?;
    assert_eq!(state(&store), "requested");
    go_idle(&store, 6);
    seed_provider_block(&store, MIN)?;
    // Provider is hidden in report, yet rotation MUST still fail before killing old worker.
    assert!(agmag::report::quota_with_config(&store, &cfg, MIN / 1_000)?.is_empty());
    rotation::tick(&store, &cfg, &hc, &git, MIN)?;

    assert_eq!(state(&store), "failed");
    let detail: String = store
        .conn()
        .query_row("SELECT detail FROM rotations", [], |r| r.get(0))?;
    assert!(detail.contains(PROVIDER_SCOPE), "{detail}");
    let calls = hc.calls.borrow();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("kill ") || c.starts_with("run ")),
        "{calls:?}"
    );
    assert_eq!(store.terminal("t1")?.unwrap().state, "live");
    Ok(())
}

#[test]
fn wsl_codex_rotation_respects_weekly_limit_when_codex_wsl_quota_disabled() -> Result<()> {
    let (store, sid, tmp) = managed_at("codex", Source::Codex, 90)?;
    let mut t = store.terminal("t1")?.unwrap();
    t.labels.insert("agm.account".into(), "wsl".into());
    store.upsert_terminal(&t)?;
    store
        .conn()
        .execute("UPDATE sessions SET account='wsl' WHERE id=?1", [sid])?;
    let mut cfg = Config::builtin();
    cfg.accounts.insert(
        "wsl".into(),
        toml::from_str("env='wsl'\ndistro='Ubuntu-D'")?,
    );
    cfg.policy.disabled_quota_providers = vec!["codex@wsl".into()];
    let hc = interactive_hc("codex", "idle");
    let git = FakeGit::default();
    let tick = |now| rotation::tick(&store, &cfg, &hc, &git, now);
    let quota = |provider: &str, ts_ms, used_percent| {
        store.insert_quota(&QuotaSnapshot {
            provider: provider.into(),
            ts_ms,
            windows: vec![QuotaWindow {
                window_minutes: 10080,
                used_percent,
                resets_at_s: 604800,
            }],
        })
    };
    for provider in ["codex", "codex@wsl"] {
        store.set_budget(&BudgetRow {
            scope: format!("provider:{provider}:10080"),
            unit: "percent".into(),
            soft: 80.,
            hard: 95.,
            action: "block".into(),
        })?;
    }

    // WSL at 95% (disabled in report) MUST keep old session in pending with zero hc calls.
    quota("codex", 1000, 10.)?;
    quota("codex@wsl", 1000, 95.)?;
    assert!(
        agmag::report::quota_with_config(&store, &cfg, 1)?
            .iter()
            .all(|r| r.provider != "codex@wsl")
    );
    go_idle(&store, 5);
    tick(1000)?;
    assert_eq!(state(&store), "pending");
    assert!(hc.calls.borrow().is_empty());

    // WSL at 94% MUST still be allowed to request handoff even when Windows is at 99%.
    quota("codex", 2000, 99.)?;
    quota("codex@wsl", 2000, 94.)?;
    tick(2000)?;
    assert_eq!(state(&store), "requested");
    let rel: String = store
        .conn()
        .query_row("SELECT handoff_path FROM rotations", [], |r| r.get(0))?;
    std::fs::write(
        tmp.path().join(rel),
        "rotation_id: 1\nContinue work in the same Ubuntu-D directory.\n<!-- agm:handoff-done -->\n",
    )?;

    // WSL hits 95% after handoff is ready -> stays handoff_ready, does not spawn successor.
    go_idle(&store, 6);
    quota("codex@wsl", 3000, 95.)?;
    tick(3000)?;
    assert_eq!(state(&store), "handoff_ready");
    assert_eq!(hc.calls.borrow().len(), 1);

    // Once WSL drops below hard limit, successor spawns on Ubuntu-D and failure keeps old session live.
    quota("codex@wsl", 4000, 0.)?;
    tick(4000)?;
    assert_eq!(state(&store), "awaiting_link");
    let next = store.terminal("t99")?.unwrap();
    assert_eq!(next.account(), "wsl");
    assert_eq!(next.app.as_deref(), Some("codex"));
    store.finish_terminal("t99", Some(1), 4500)?;
    tick(5000)?;
    assert_eq!(state(&store), "needs_attention");
    let old = store.terminal("t1")?.unwrap();
    assert_eq!(old.state, "live");
    assert_eq!(old.session, Some(sid));
    assert_eq!(old.handoff_state, "active");
    Ok(())
}
