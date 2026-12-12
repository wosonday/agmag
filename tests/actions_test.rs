mod common;

use agmag::actions::{self, ApprovalDecision, Caller, SpawnReq};
use agmag::config::Config;
use agmag::store::{ApprovalGrant, Store, TerminalRow};
use anyhow::Result;
use common::{FakeHc, PROVIDER_SCOPE, provider_block_config, seed_provider_block};

fn approval_cfg(actions: &[&str]) -> Config {
    let mut cfg = Config::builtin();
    cfg.policy.delegated_actions = actions.iter().map(|a| (*a).to_string()).collect();
    cfg
}

fn approval_grant(
    store: &Store,
    lane: &str,
    task: &str,
    action: &str,
    expires_ms: Option<i64>,
) -> i64 {
    store
        .add_approval_grant(&ApprovalGrant {
            lane: Some(lane.into()),
            task: Some(task.into()),
            action: action.into(),
            approved_by: "user".into(),
            approved_ms: 100,
            expires_ms,
            reason: "test".into(),
            ..Default::default()
        })
        .unwrap()
}

fn approval_decision(
    store: &Store,
    cfg: &Config,
    action: &str,
    lane: Option<&str>,
    task: Option<&str>,
    now: i64,
) -> (ApprovalDecision, String) {
    let decision = actions::decide(store, cfg, action, lane, task, now).unwrap();
    (decision.decision, decision.source)
}

#[test]
fn approval_rule_allows_global_whitelist_without_grant() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&["continue_review"]);
    assert_eq!(
        approval_decision(&store, &cfg, "  continue_review  ", None, None, 500),
        (ApprovalDecision::Allowed, "global".into())
    );
}

#[test]
fn approval_rule_hard_prohibited_beats_whitelist_and_grant() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&["push"]);
    approval_grant(&store, "lane-a", "task-a", "push", None);
    assert_eq!(
        approval_decision(&store, &cfg, "push", Some("lane-a"), Some("task-a"), 500),
        (ApprovalDecision::HardProhibited, "hard".into())
    );
}

#[test]
fn approval_rule_active_grant_allows_with_grant_source() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    let id = approval_grant(&store, "lane-a", "task-a", "spawn_worker", Some(1000));
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::Allowed, format!("grant:{id}"))
    );
}

#[test]
fn approval_rule_expired_grant_requires_human() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    approval_grant(&store, "lane-a", "task-a", "spawn_worker", Some(1000));
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            1001
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
}

#[test]
fn approval_rule_revoked_grant_requires_human() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    approval_grant(&store, "lane-a", "task-a", "spawn_worker", None);
    store
        .revoke_approval_grant("lane-a", "task-a", "spawn_worker", 200)
        .unwrap();
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
}

#[test]
fn approval_rule_grant_for_other_lane_or_task_requires_human() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    approval_grant(&store, "lane-a", "task-a", "spawn_worker", None);
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-b"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-b"),
            500
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
}

#[test]
fn approval_rule_needs_both_lane_and_task_to_use_a_grant() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    approval_grant(&store, "lane-a", "task-a", "spawn_worker", None);
    for (lane, task) in [(None, None), (Some("lane-a"), None), (None, Some("task-a"))] {
        assert_eq!(
            approval_decision(&store, &cfg, "spawn_worker", lane, task, 500),
            (ApprovalDecision::RequiresHuman, "none".into())
        );
    }
}

#[test]
fn approval_rule_unknown_action_requires_human() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&["continue_review"]);
    assert_eq!(
        approval_decision(&store, &cfg, "spawn_worker", None, None, 500),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
}

#[test]
fn approval_rule_empty_action_is_error() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    let err = actions::decide(&store, &cfg, "   ", None, None, 500).unwrap_err();
    assert!(format!("{err:#}").contains("action"), "{err:#}");
}

#[test]
fn approval_grant_input_rejects_empty_fields_and_hard_prohibited() {
    for (lane, task, action, needle) in [
        ("", "task-a", "spawn_worker", "lane"),
        ("  ", "task-a", "spawn_worker", "lane"),
        ("lane-a", "", "spawn_worker", "task"),
        ("lane-a", " \t", "spawn_worker", "task"),
        ("lane-a", "task-a", "", "action"),
        ("lane-a", "task-a", "  ", "action"),
        ("lane-a", "task-a", "push", "push"),
        ("lane-a", "task-a", "  merge  ", "merge"),
    ] {
        let err = actions::validate_new_grant(lane, task, action).unwrap_err();
        assert!(
            format!("{err:#}").contains(needle),
            "{lane:?}/{task:?}/{action:?}: {err:#}"
        );
    }
    assert_eq!(
        actions::validate_new_grant("lane-a", "task-a", "  spawn_worker  ")
            .unwrap()
            .action,
        "spawn_worker"
    );
}

#[test]
fn approval_normalization_canonicalizes_action_and_keys() {
    assert_eq!(actions::normalize_action("  PuSh\n"), "push");
    assert_eq!(actions::normalize_key("  lane-a \t"), "lane-a");
}

#[test]
fn approval_hard_prohibited_ignores_case_and_surrounding_space() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    for raw in ["PUSH", "Push", " push ", "push\n", "  MERGE  "] {
        assert!(actions::is_hard_prohibited(raw), "{raw:?}");
        assert_eq!(
            approval_decision(&store, &cfg, raw, None, None, 500),
            (ApprovalDecision::HardProhibited, "hard".into()),
            "{raw:?}"
        );
    }
}

#[test]
fn approval_delegated_actions_match_case_insensitively() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[" Continue_Review ", "PUSH_OK"]);
    for (raw, action) in [
        ("continue_review", "continue_review"),
        ("  CONTINUE_REVIEW  ", "continue_review"),
        (" push_ok ", "push_ok"),
    ] {
        assert_eq!(
            approval_decision(&store, &cfg, raw, None, None, 500),
            (ApprovalDecision::Allowed, "global".into()),
            "{action:?}"
        );
    }
}

#[test]
fn approval_grant_input_normalizes_fields_and_rejects_hard_prohibited_case() {
    let input = actions::validate_new_grant(" lane-a ", " task-a ", "  Spawn_Worker  ").unwrap();
    assert_eq!(input.lane, "lane-a");
    assert_eq!(input.task, "task-a");
    assert_eq!(input.action, "spawn_worker");
    for action in ["PUSH", "Push", " push ", "push\n"] {
        let err = actions::validate_new_grant("lane-a", "task-a", action).unwrap_err();
        assert!(
            format!("{err:#}").contains("hard-prohibited"),
            "{action:?}: {err:#}"
        );
    }
}

#[test]
fn approval_decide_normalizes_lane_task_and_action_for_grant_lookup() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    let input = actions::validate_new_grant(" lane-a ", " task-a ", " Spawn_Worker ").unwrap();
    let id = approval_grant(&store, &input.lane, &input.task, &input.action, None);
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            " SPAWN_WORKER ",
            Some(" lane-a "),
            Some(" task-a "),
            500
        ),
        (ApprovalDecision::Allowed, format!("grant:{id}"))
    );
}

fn term(store: &Store, addr: &str, app: &str, role: Option<&str>) {
    store
        .upsert_terminal(&TerminalRow {
            address: addr.into(),
            name: Some(format!("n-{addr}")),
            app: Some(app.into()),
            role: role.map(String::from),
            state: "live".into(),
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn send_to_user_goes_to_inbox() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let m = actions::send(
        &store,
        &hc,
        "t5",
        "user",
        "HỎI",
        Some("a"),
        "đổi đặc tả?",
        1,
    )?;
    assert_eq!(m.status, "inbox");
    assert!(hc.calls.borrow().is_empty());
    let inbox = store.inbox(true)?;
    assert_eq!(
        (
            inbox[0].terminal.as_deref(),
            inbox[0].source.as_str(),
            inbox[0].text.as_str()
        ),
        (Some("t5"), "message", "[QUESTION] [ID a] đổi đặc tả?")
    );
    Ok(())
}

#[test]
fn parent_outside_run_fails() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();

    let error = actions::send(&store, &hc, "t1", "parent", "REPORT", None, "done", 1).unwrap_err();
    assert!(error.to_string().contains("headless run"), "{error}");
    assert!(hc.calls.borrow().is_empty());
    assert!(store.messages(10)?.is_empty());
    Ok(())
}

#[test]
fn reply_to_run_item_is_refused_with_hint() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let id = store
        .open_inbox(Some("run:3"), "message", Some("QUESTION"), "Decide?", 1)?
        .unwrap();

    let error = actions::reply(&store, &hc, id, "yes", 2).unwrap_err();
    assert!(error.to_string().contains("retake 3"), "{error}");
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(store.inbox_item(id)?.unwrap().resolved_ms, None);
    Ok(())
}

#[test]
fn send_records_message_and_calls_hc_if_idle() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let m = actions::send(
        &store,
        &hc,
        "codex-mgr",
        "w-a-1",
        "GIAO",
        Some("a"),
        "làm .agents/tasks/a.md",
        1,
    )?;
    assert_eq!(m.status, "sent");
    assert_eq!(
        hc.calls.borrow()[0],
        "send w-a-1 if_idle=true force=false [ASSIGN] [ID a] từ codex-mgr: làm .agents/tasks/a.md"
    );
    let failing = FakeHc {
        fail_send: true,
        ..Default::default()
    };
    let m2 = actions::send(&store, &failing, "codex-mgr", "w-a-1", "GIAO", None, "x", 2)?;
    assert_eq!(m2.status, "failed");
    assert_eq!(store.messages(10)?.len(), 2);
    assert!(actions::send(&store, &hc, "a", "b", "BỪA", None, "x", 3).is_err());
    Ok(())
}

#[test]
fn send_stores_canonical_kind() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    for kind in ["GIAO", "assign", "ASSIGN"] {
        actions::send(&store, &hc, "manager", "worker", kind, None, kind, 1)?;
        let messages = store.messages(10)?;
        let stored = messages.iter().find(|row| row.text == kind).unwrap();
        assert_eq!(stored.kind, "ASSIGN", "{kind}");
        assert_eq!(
            hc.calls.borrow().last().unwrap(),
            &format!("send worker if_idle=true force=false [ASSIGN] từ manager: {kind}")
        );
    }
    Ok(())
}

fn hc_with_state(addr: &str, state: &str) -> FakeHc {
    let mut hc = FakeHc::default();
    hc.get_responses.insert(
        addr.into(),
        serde_json::json!({"address": addr, "state": "live", "status": {"app": "claude-code", "state": state}}),
    );
    hc
}

#[test]
fn send_reaches_agent_whose_turn_is_done() -> Result<()> {
    // `done` = the agent finished its turn and is not working: typing is safe, but `hc send --if idle`
    // refuses it ("t3p is done, not idle"), so agm must send without the idle guard.
    let store = Store::open_in_memory()?;
    let hc = hc_with_state("t3p", "done");
    let m = actions::send(&store, &hc, "t1s", "t3p", "GIAO", None, "đọc lại docs", 1)?;
    assert_eq!(m.status, "sent");
    assert!(
        hc.calls.borrow()[0].starts_with("send t3p if_idle=false force=false"),
        "{:?}",
        hc.calls.borrow()
    );
    Ok(())
}

#[test]
fn send_keeps_idle_guard_for_working_blocked_or_unknown_agents() -> Result<()> {
    let store = Store::open_in_memory()?;
    for state in ["working", "blocked", "idle"] {
        let hc = hc_with_state("t5", state);
        actions::send(&store, &hc, "t1s", "t5", "GIAO", None, "x", 1)?;
        assert!(
            hc.calls.borrow()[0].starts_with("send t5 if_idle=true force=false"),
            "{state}: {:?}",
            hc.calls.borrow()
        );
    }
    let unreadable = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    actions::send(&store, &unreadable, "t1s", "t5", "GIAO", None, "x", 2)?;
    assert!(
        unreadable.calls.borrow()[0].starts_with("send t5 if_idle=true"),
        "hc get failed → keep the guard"
    );
    Ok(())
}

#[test]
fn reply_to_blocked_question_forces_and_resolves() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let id = store
        .open_inbox(Some("t1s"), "blocked", Some("question"), "Chạy test?", 1)?
        .unwrap();
    actions::reply(&store, &hc, id, "có", 2)?;
    assert_eq!(hc.calls.borrow()[0], "send t1s if_idle=false force=true có");
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn spawn_refuses_over_max_workers() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 1;
    term(&store, "t1", "opencode", Some("worker"));
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "a".into(),
        role: "worker".into(),
        ..Default::default()
    };
    let err = actions::spawn(&store, &hc, &cfg, &req, 1)
        .unwrap_err()
        .to_string();
    assert!(err.contains("max_workers"), "{err}");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn spawn_precheck_refuses_blocked_template() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let cfg = provider_block_config();
    let now = 60_000;
    seed_provider_block(&store, now)?;
    let mut req = SpawnReq {
        template: "worker-mid".into(),
        task: "a".into(),
        role: "worker".into(),
        ..Default::default()
    };

    let err = actions::spawn(&store, &hc, &cfg, &req, now)
        .expect_err("mapped template must be blocked")
        .to_string();
    assert!(
        err.contains(PROVIDER_SCOPE) && err.contains("worker-mid"),
        "{err}"
    );
    assert!(hc.calls.borrow().is_empty());
    assert!(store.terminals(false)?.is_empty());

    req.template = "worker-fast".into();
    assert_eq!(actions::spawn(&store, &hc, &cfg, &req, now)?, "t99");
    assert!(hc.calls.borrow()[0].starts_with("run "));
    Ok(())
}

#[test]
fn wsl_spawn_preserves_raw_args_and_rejects_unknown_account() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let mut cfg = Config::builtin();
    cfg.accounts.insert(
        "wsl".into(),
        toml::from_str("env='wsl'\ndistro='Ubuntu-D'")?,
    );
    let mut req = SpawnReq {
        template: "codex".into(),
        task: "test".into(),
        role: "worker".into(),
        cwd: Some(r"D:\Project\agmag".into()),
        account: Some("ghost".into()),
        text: vec!["hi & %PATH% $HOME ' |".into()],
        ..Default::default()
    };
    assert!(actions::spawn(&store, &hc, &cfg, &req, 1).is_err());
    assert!(hc.calls.borrow().is_empty());
    req.account = Some("wsl".into());
    actions::spawn(&store, &hc, &cfg, &req, 1)?;
    let call = hc.calls.borrow()[0].clone();
    for part in [
        "wsl-exec",
        "Ubuntu-D",
        "/mnt/d/Project/agmag",
        "agm.account",
        "agm.app",
        "codex",
        "hi & %PATH% $HOME ' |",
    ] {
        assert!(call.contains(part), "{call}");
    }
    assert!(!call.contains("cmd.exe"));
    Ok(())
}

#[test]
fn spawn_sets_labels_name_and_records_terminal() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "login-7".into(),
        role: "worker".into(),
        cwd: Some("D:\\w".into()),
        text: vec!["Đọc".into(), ".agents/tasks/login-7.md".into()],
        ..Default::default()
    };
    let addr = actions::spawn(&store, &hc, &Config::builtin(), &req, 1)?;
    assert_eq!(addr, "t99");
    let call = hc.calls.borrow()[0].clone();
    assert!(
        call.contains("[\"worker-mid\", \"Đọc .agents/tasks/login-7.md\"]")
            && call.contains("Some(\"w-login-7-1\")"),
        "{call}"
    );
    assert!(
        call.contains("\"agm.role\": \"worker\"") && call.contains("\"agm.task\": \"login-7\""),
        "{call}"
    );
    assert_eq!(
        store.terminal("t99")?.unwrap().task.as_deref(),
        Some("login-7")
    );
    assert!(
        actions::spawn(
            &store,
            &hc,
            &Config::builtin(),
            &SpawnReq {
                task: "BAD ID".into(),
                ..req
            },
            2
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn spawn_program_preserves_each_argument() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let req = SpawnReq {
        template: "python".into(),
        task: "probe".into(),
        role: "probe".into(),
        text: vec![
            "-c".into(),
            "import sys;print(sys.argv)".into(),
            "--prompt".into(),
            "Bạn là thợ".into(),
            "".into(),
        ],
        ..Default::default()
    };
    actions::spawn(&store, &hc, &Config::builtin(), &req, 1)?;
    assert!(hc.calls.borrow()[0].starts_with("run [\"python\", \"-c\", \"import sys;print(sys.argv)\", \"--prompt\", \"Bạn là thợ\", \"\"]"));
    Ok(())
}

#[test]
fn spawn_stamps_herdr_created_ms_not_tick_time() -> Result<()> {
    let store = Store::open_in_memory()?;
    // `hc run` không trả `created_ms`; `hc get` biết giờ herdr thật, khác giờ tick agm lấy trước đó.
    let hc = FakeHc {
        get_responses: [(
            "t99".into(),
            serde_json::json!({"address":"t99", "state":"live", "created_ms": 10_500,
                               "status":{"app":"opencode","state":"idle"}}),
        )]
        .into(),
        ..Default::default()
    };
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "a".into(),
        role: "worker".into(),
        ..Default::default()
    };
    actions::spawn(&store, &hc, &Config::builtin(), &req, 20_000)?;
    assert_eq!(store.terminal("t99")?.unwrap().created_ms, 10_500);
    Ok(())
}

#[test]
fn spawn_created_ms_falls_back_to_tick_time_when_get_fails() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "a".into(),
        role: "worker".into(),
        ..Default::default()
    };
    actions::spawn(&store, &hc, &Config::builtin(), &req, 20_000)?;
    assert_eq!(store.terminal("t99")?.unwrap().created_ms, 20_000);
    Ok(())
}

#[test]
fn agent_cannot_kill_codex_or_claude() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    term(&store, "t1", "codex", None);
    term(&store, "t2", "claude-code", None);
    let agent = Caller::Agent(Some("t9".into()));
    for t in ["t1", "t2"] {
        assert!(actions::kill(&store, &hc, &agent, t, 1).is_err());
        assert!(actions::interrupt(&store, &hc, &agent, t, 1).is_err());
    }
    assert!(hc.calls.borrow().is_empty());
    // Đề nghị được chuyển vào hộp thư người dùng.
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.source == "request" && i.terminal.as_deref() == Some("t1"))
    );
    Ok(())
}

#[test]
fn agent_cannot_kill_opencode_worker_without_fresh_app() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    term(&store, "t3", "opencode", Some("worker"));
    let agent = Caller::Agent(Some("t9".into()));
    // CSDL ghi opencode nhưng hc get không trả app → không đủ căn cứ, từ chối.
    assert!(actions::kill(&store, &hc, &agent, "t3", 1).is_err());
    assert!(actions::interrupt(&store, &hc, &agent, "t3", 1).is_err());
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn agent_kill_and_interrupt_require_fresh_opencode_app() -> Result<()> {
    let store = Store::open_in_memory()?;
    let agent = Caller::Agent(Some("t9".into()));
    term(&store, "t3", "opencode", Some("worker"));
    // hc get lỗi: app đã lưu opencode không được dùng để cấp quyền.
    let failing = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    assert!(actions::kill(&store, &failing, &agent, "t3", 1).is_err());
    assert!(actions::interrupt(&store, &failing, &agent, "t3", 1).is_err());
    assert!(failing.calls.borrow().is_empty());
    // hc get báo codex dù CSDL ghi opencode: từ chối.
    let codex = FakeHc {
        apps: vec![("t3".into(), "codex".into())],
        ..Default::default()
    };
    assert!(actions::kill(&store, &codex, &agent, "t3", 1).is_err());
    assert!(actions::interrupt(&store, &codex, &agent, "t3", 1).is_err());
    assert!(codex.calls.borrow().is_empty());
    // hc get báo opencode: cho phép cả kill và interrupt.
    let open = FakeHc {
        apps: vec![("t3".into(), "opencode".into())],
        ..Default::default()
    };
    actions::kill(&store, &open, &agent, "t3", 1)?;
    actions::interrupt(&store, &open, &agent, "t3", 2)?;
    assert_eq!(open.calls.borrow().as_slice(), ["kill t3", "interrupt t3"]);
    Ok(())
}

#[test]
fn authorize_refuses_run_callers_for_opencode_targets() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc {
        apps: vec![("w1".into(), "opencode".into())],
        ..Default::default()
    };
    let caller = Caller::Agent(Some("run:1".into()));
    term(&store, "w1", "opencode", Some("worker"));
    let kill = actions::kill(&store, &hc, &caller, "w1", 1).unwrap_err();
    assert_eq!(kill.to_string(), "headless runs may not kill any terminal");
    let interrupt = actions::interrupt(&store, &hc, &caller, "w1", 2).unwrap_err();
    assert_eq!(
        interrupt.to_string(),
        "headless runs may not interrupt any terminal"
    );
    assert!(hc.calls.borrow().is_empty());
    let logged: i64 = store.conn().query_row(
        "SELECT COUNT(*) FROM actions WHERE actor = 'run:1' AND target = 'w1'
         AND kind IN ('kill', 'interrupt') AND ok = 0 AND detail LIKE 'từ chối:%'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(logged, 2);
    assert_eq!(
        store
            .inbox(true)?
            .iter()
            .filter(|item| item.source == "request")
            .count(),
        2
    );
    Ok(())
}

#[test]
fn user_kill_requires_confirmation() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    term(&store, "t1", "codex", None);
    assert!(actions::kill(&store, &hc, &Caller::User { confirmed: false }, "t1", 1).is_err());
    actions::kill(&store, &hc, &Caller::User { confirmed: true }, "t1", 2)?;
    assert_eq!(hc.calls.borrow().as_slice(), ["kill t1"]);
    Ok(())
}

#[test]
fn caller_detection() {
    // Không có terminal hc + có TTY → người dùng; terminal là agent đã báo 7501 → agent; không TTY → agent.
    assert!(matches!(
        actions::classify_caller(None, false, true, true),
        Caller::User { confirmed: true }
    ));
    assert!(matches!(
        actions::classify_caller(Some("t1s"), true, true, true),
        Caller::Agent(_)
    ));
    assert!(matches!(
        actions::classify_caller(Some("t1b"), false, true, false),
        Caller::User { confirmed: false }
    ));
    assert!(matches!(
        actions::classify_caller(None, false, false, true),
        Caller::Agent(None)
    ));
}

#[test]
fn agent_cannot_kill_unknown_or_unrecorded_app() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let agent = Caller::Agent(Some("t9".into()));
    // Terminal không có trong CSDL (daemon không chạy) → không rõ app → từ chối.
    assert!(actions::kill(&store, &hc, &agent, "t77", 1).is_err());
    // Shim npm chưa báo 7501: app đoán là "claude.cmd"/"node" → không phải opencode → từ chối.
    term(&store, "t8", "node", Some("worker"));
    assert!(actions::kill(&store, &hc, &agent, "t8", 1).is_err());
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn fresh_hc_app_overrides_stale_db_app() -> Result<()> {
    let store = Store::open_in_memory()?;
    // CSDL nói opencode, nhưng hc get hiện báo claude-code → phải từ chối.
    term(&store, "t3", "opencode", Some("worker"));
    let hc = FakeHc {
        apps: vec![("t3".into(), "claude-code".into())],
        ..Default::default()
    };
    assert!(actions::kill(&store, &hc, &Caller::Agent(None), "t3", 1).is_err());
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn detect_caller_fails_closed() -> Result<()> {
    let store = Store::open_in_memory()?;
    // HC_TERMINAL_ID có nhưng hc get lỗi → coi là agent, kể cả có TTY và --yes.
    let failing = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    assert!(matches!(
        actions::detect_caller(&store, &failing, Some("t9"), true, true),
        Caller::Agent(_)
    ));
    // Terminal là app agent (dù CSDL ghi reported=0) → agent.
    let hc = FakeHc {
        apps: vec![("t9".into(), "claude-code".into())],
        ..Default::default()
    };
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t9"), true, true),
        Caller::Agent(_)
    ));
    // Shell của người dùng (pwsh, không báo 7501) + TTY → người dùng.
    store.upsert_terminal(&TerminalRow {
        address: "t1b".into(),
        app: Some("pwsh".into()),
        state: "live".into(),
        ..Default::default()
    })?;
    assert!(matches!(
        actions::detect_caller(&store, &FakeHc::default(), Some("t1b"), true, true),
        Caller::User { confirmed: true }
    ));
    // Không có HC_TERMINAL_ID + TTY → người dùng; không TTY → agent.
    assert!(matches!(
        actions::detect_caller(&store, &FakeHc::default(), None, true, false),
        Caller::User { confirmed: false }
    ));
    assert!(matches!(
        actions::detect_caller(&store, &FakeHc::default(), None, false, true),
        Caller::Agent(None)
    ));
    Ok(())
}

fn hc_get(addr: &str, value: serde_json::Value) -> FakeHc {
    let mut hc = FakeHc::default();
    hc.get_responses.insert(addr.into(), value);
    hc
}

#[test]
fn stale_reported_flag_with_shell_foreground_is_user() -> Result<()> {
    // t7y thật: Claude Code đã thoát nhưng `reported` còn true; status null, foreground là pwsh.
    let store = Store::open_in_memory()?;
    let hc = hc_get(
        "t7y",
        serde_json::json!({
            "address": "t7y",
            "reported": true,
            "status": null,
            "turn": 5,
            "foreground": {"name": "pwsh.exe", "cwd": "D:\\Project"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t7y"), true, false),
        Caller::User { confirmed: false }
    ));
    // Dạng viết hoa/đuôi .EXE của cùng shell cũng phải nhận ra.
    for shell in [
        "PowerShell.EXE",
        "cmd.exe",
        "pwsh",
        "bash",
        "zsh",
        "fish",
        "nu",
        "sh",
    ] {
        let hc = hc_get(
            "t7y",
            serde_json::json!({
                "address": "t7y",
                "reported": true,
                "status": null,
                "foreground": {"name": shell}
            }),
        );
        assert!(
            matches!(
                actions::detect_caller(&store, &hc, Some("t7y"), true, false),
                Caller::User { .. }
            ),
            "{shell} phải được coi là shell của người dùng"
        );
    }
    Ok(())
}

#[test]
fn stale_db_agent_app_with_shell_foreground_is_user() -> Result<()> {
    // t7q thật: hc đã hết agent (reported false, status null), CSDL còn app claude-code.
    let store = Store::open_in_memory()?;
    term(&store, "t7q", "claude-code", None);
    for shell in ["pwsh.exe", "PowerShell.EXE", "cmd.exe"] {
        let hc = hc_get(
            "t7q",
            serde_json::json!({
                "address": "t7q",
                "reported": false,
                "status": null,
                "foreground": {"name": shell}
            }),
        );
        assert!(
            matches!(
                actions::detect_caller(&store, &hc, Some("t7q"), true, true),
                Caller::User { confirmed: true }
            ),
            "{shell}: app claude-code cũ trong CSDL không được chặn người dùng"
        );
    }
    Ok(())
}

#[test]
fn live_agent_status_with_shell_foreground_stays_agent() -> Result<()> {
    // Trạng thái agent còn sống thắng foreground trông như shell.
    let store = Store::open_in_memory()?;
    let hc = hc_get(
        "t7y",
        serde_json::json!({
            "address": "t7y",
            "reported": true,
            "status": {"app": "codex", "state": "working"},
            "foreground": {"name": "pwsh.exe"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t7y"), true, true),
        Caller::Agent(_)
    ));
    Ok(())
}

#[test]
fn non_null_status_without_app_with_shell_foreground_stays_agent() -> Result<()> {
    // Một trạng thái còn sống (kể cả thiếu app) nghĩa là có thứ gì đó đang báo cáo: không coi là shell rảnh.
    let store = Store::open_in_memory()?;
    let hc = hc_get(
        "t7y",
        serde_json::json!({
            "address": "t7y",
            "reported": true,
            "status": {"state": "working"},
            "foreground": {"name": "pwsh.exe"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t7y"), true, true),
        Caller::Agent(_)
    ));
    Ok(())
}

#[test]
fn non_shell_foreground_keeps_current_rules() -> Result<()> {
    let store = Store::open_in_memory()?;
    // reported true + foreground node.exe → vẫn là agent.
    let hc = hc_get(
        "t1n",
        serde_json::json!({
            "address": "t1n",
            "reported": true,
            "status": null,
            "foreground": {"name": "node.exe"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t1n"), true, true),
        Caller::Agent(_)
    ));
    // foreground node.exe + app claude-code trong CSDL → vẫn là agent.
    term(&store, "t2n", "claude-code", None);
    let hc = hc_get(
        "t2n",
        serde_json::json!({
            "address": "t2n",
            "reported": false,
            "status": null,
            "foreground": {"name": "node.exe"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t2n"), true, true),
        Caller::Agent(_)
    ));
    Ok(())
}

#[test]
fn approval_grant_human_line_is_readable() {
    let grant = ApprovalGrant {
        id: 7,
        lane: Some("lane-a".into()),
        task: Some("task-a".into()),
        action: "spawn_worker".into(),
        approved_by: "user".into(),
        approved_ms: 10,
        expires_ms: None,
        revoked_ms: None,
        reason: "user approved".into(),
    };
    let line = actions::grant_human_line(&grant, 100);
    for part in [
        "#7",
        "lane-a",
        "task-a",
        "spawn_worker",
        "no expiry",
        "active",
        "user approved",
    ] {
        assert!(line.contains(part), "{part:?} not in {line:?}");
    }
    assert!(!line.contains("ApprovalGrant {"), "{line}");
    let expired = ApprovalGrant {
        expires_ms: Some(1234),
        revoked_ms: Some(999),
        ..grant
    };
    let line = actions::grant_human_line(&expired, 100);
    assert!(line.contains("expires=1234"), "{line}");
    assert!(line.contains("revoked"), "{line}");
    // Quá hạn nhưng chưa thu hồi: `expired`, không phải `active`.
    let lapsed = ApprovalGrant {
        expires_ms: Some(1234),
        revoked_ms: None,
        ..expired.clone()
    };
    let line = actions::grant_human_line(&lapsed, 1234);
    assert!(
        line.contains("expired") && !line.contains("active"),
        "{line}"
    );
    assert!(actions::grant_human_line(&lapsed, 1233).contains("active"));
}

#[test]
fn approval_refused_never_exits_zero() {
    for (decision, expected) in [
        (ApprovalDecision::Allowed, 1),
        (ApprovalDecision::RequiresHuman, 5),
        (ApprovalDecision::HardProhibited, 6),
    ] {
        let err: anyhow::Error = actions::ApprovalRefused {
            decision,
            action: "spawn_worker".into(),
            source: "none".into(),
        }
        .into();
        assert_eq!(actions::exit_code(&err), expected, "{decision:?}");
    }
}

#[test]
fn approval_new_grant_supersedes_older_ones() {
    let store = Store::open_in_memory().unwrap();
    let cfg = approval_cfg(&[]);
    let old = store
        .add_approval_grant(&ApprovalGrant {
            lane: Some("lane-a".into()),
            task: Some("task-a".into()),
            action: "spawn_worker".into(),
            approved_by: "user".into(),
            approved_ms: 100,
            expires_ms: None,
            reason: "old no-expiry grant".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::Allowed, format!("grant:{old}"))
    );
    let new = store
        .add_approval_grant(&ApprovalGrant {
            lane: Some("lane-a".into()),
            task: Some("task-a".into()),
            action: "spawn_worker".into(),
            approved_by: "user".into(),
            approved_ms: 200,
            expires_ms: Some(1000),
            reason: "new time-boxed grant".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::Allowed, format!("grant:{new}"))
    );
    // Khi grant mới hết hạn, grant cũ (không hạn) đã bị thu hồi nên không sống lại.
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            1001
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
}

#[test]
fn approval_expires_ms_must_be_absolute_future_deadline() {
    assert!(actions::validate_expires_ms(None, 1000).is_ok());
    assert!(actions::validate_expires_ms(Some(1001), 1000).is_ok());
    for expires in [Some(1000), Some(999), Some(0), Some(-1)] {
        let err = actions::validate_expires_ms(expires, 1000).unwrap_err();
        assert!(format!("{err:#}").contains("epoch"), "{err:#}");
    }
}

#[test]
fn approval_revoke_grant_reports_zero_rows_and_normalizes() -> Result<()> {
    let store = Store::open_in_memory()?;
    let cfg = approval_cfg(&[]);
    let input = actions::validate_new_grant(" lane-a ", " task-a ", " Spawn_Worker ").unwrap();
    approval_grant(&store, &input.lane, &input.task, &input.action, None);
    // Lane/task/action của lệnh revoke được chuẩn hóa trước khi khớp với grant đã lưu.
    actions::revoke_grant(&store, " lane-a ", " task-a ", " SPAWN_WORKER ", 200)?;
    assert_eq!(
        approval_decision(
            &store,
            &cfg,
            "spawn_worker",
            Some("lane-a"),
            Some("task-a"),
            500
        ),
        (ApprovalDecision::RequiresHuman, "none".into())
    );
    let err = actions::revoke_grant(&store, "lane-a", "task-a", "spawn_worker", 300).unwrap_err();
    assert!(format!("{err:#}").contains("không có grant"), "{err:#}");
    Ok(())
}

#[test]
fn approval_add_revoke_require_human_and_refuse_agent_in_hc_pty() -> Result<()> {
    let store = Store::open_in_memory()?;
    // Agent chạy trong PTY của hc: có TTY nhưng terminal là app agent → vẫn là agent.
    let agent_hc = FakeHc {
        apps: vec![("t9".into(), "opencode".into())],
        ..Default::default()
    };
    assert!(matches!(
        actions::detect_caller(&store, &agent_hc, Some("t9"), true, false),
        Caller::Agent(_)
    ));
    assert!(
        actions::require_human(
            &store,
            &agent_hc,
            Some("t9"),
            true,
            "approval add bị từ chối"
        )
        .is_err(),
        "agent trong PTY của hc không được add/revoke grant"
    );
    // Terminal shell của người (pwsh, không tự báo 7501) + TTY → người dùng.
    let user_hc = hc_get(
        "t1b",
        serde_json::json!({"address": "t1b", "state": "live", "foreground": {"name": "pwsh"}, "status": null}),
    );
    assert!(matches!(
        actions::detect_caller(&store, &user_hc, Some("t1b"), true, false),
        Caller::User { .. }
    ));
    assert!(
        actions::require_human(
            &store,
            &user_hc,
            Some("t1b"),
            true,
            "approval add bị từ chối"
        )
        .is_ok()
    );
    // Không có TTY, hoặc hc get lỗi khi có HC_TERMINAL_ID → fail closed, từ chối.
    assert!(
        actions::require_human(&store, &user_hc, None, false, "approval revoke bị từ chối")
            .is_err()
    );
    let failing = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    assert!(
        actions::require_human(
            &store,
            &failing,
            Some("t9"),
            true,
            "approval revoke bị từ chối"
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn hc_get_error_stays_agent_even_with_shell_looking_pane() -> Result<()> {
    let store = Store::open_in_memory()?;
    let failing = FakeHc {
        fail_get: true,
        ..Default::default()
    };
    assert!(matches!(
        actions::detect_caller(&store, &failing, Some("t7y"), true, true),
        Caller::Agent(_)
    ));
    Ok(())
}

#[test]
fn shell_foreground_without_tty_is_agent() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = hc_get(
        "t7y",
        serde_json::json!({
            "address": "t7y",
            "reported": true,
            "status": null,
            "foreground": {"name": "pwsh.exe"}
        }),
    );
    assert!(matches!(
        actions::detect_caller(&store, &hc, Some("t7y"), false, true),
        Caller::Agent(_)
    ));
    Ok(())
}

#[test]
fn reply_only_to_agent_questions_and_done_dismisses() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let req = store
        .open_inbox(
            Some("t11"),
            "request",
            Some("kill"),
            "t9 đề nghị kill t11",
            1,
        )?
        .unwrap();
    // Trả lời một "đề nghị" không được gõ chữ vào phiên Claude t11.
    assert!(actions::reply(&store, &hc, req, "đồng ý", 2).is_err());
    assert!(hc.calls.borrow().is_empty());
    let budget = store
        .open_inbox(None, "budget", Some("soft"), "Ngân sách task:a vượt mềm", 1)?
        .unwrap();
    actions::dismiss(&store, req, 3)?;
    actions::dismiss(&store, budget, 3)?;
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn spawn_successor_precheck_allows_no_task_and_checks_budget() -> Result<()> {
    use agmag::model::{QuotaSnapshot, QuotaWindow};
    use agmag::store::BudgetRow;

    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    let spec = agmag::launch::parse_launch_spec("codex", &["codex".into()], &cwd)?;
    let cfg = Config::builtin();
    let now = 1_000;
    let name = actions::spawn_successor_precheck(
        &store,
        &cfg,
        None,
        Some("main-codex"),
        "t1",
        5,
        &spec,
        now,
    )?;
    assert_eq!(name, "main-codex-r1");
    store.set_budget(&agmag::store::BudgetRow {
        scope: "task:x".into(),
        unit: "tokens".into(),
        soft: 0.0,
        hard: 0.0,
        action: "notify".into(),
    })?;
    assert!(
        actions::spawn_successor_precheck(&store, &cfg, Some("x"), None, "t1", 5, &spec, now)
            .is_err()
    );
    store.set_budget(&BudgetRow {
        scope: "provider:codex:300".into(),
        unit: "percent".into(),
        soft: 80.0,
        hard: 95.0,
        action: "block".into(),
    })?;
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: now,
        windows: vec![QuotaWindow {
            window_minutes: 300,
            used_percent: 97.0,
            resets_at_s: 18_001,
        }],
    })?;
    let err = actions::spawn_successor_precheck(
        &store,
        &cfg,
        None,
        Some("main-codex"),
        "t1",
        5,
        &spec,
        now,
    )
    .expect_err("fresh Codex quota over the hard limit must block");
    assert!(err.to_string().contains("exceeded the hard limit"), "{err}");
    Ok(())
}

#[test]
fn cleanup_batch_requires_confirmation_handles_live_and_exited_and_keeps_history() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc {
        get_responses: ["t1", "t2"]
            .into_iter()
            .map(|t| {
                (
                    t.into(),
                    serde_json::json!({
                        "address":t, "state":"live", "created_ms":1, "status":{"app":"claude-code"}
                    }),
                )
            })
            .collect(),
        ..Default::default()
    };
    // Cặp 1: t1 (live, handed_off) -> t2 (live, linked)
    term(&store, "t1", "claude-code", None);
    store.set_terminal_handoff_state("t1", "handed_off")?;
    term(&store, "t2", "claude-code", None);
    store.conn().execute(
        "UPDATE terminals SET created_ms=1 WHERE address IN ('t1','t2')",
        [],
    )?;
    let sid1 = store.session_id_for_path(agmag::model::Source::Claude, "c1.jsonl")?;
    let sid2 = store.session_id_for_path(agmag::model::Source::Claude, "c2.jsonl")?;
    store.upsert_usage(
        sid1,
        &agmag::model::UsageRecord {
            dedupe_key: "u1".into(),
            ts_ms: 10,
            model: None,
            usage: agmag::model::Usage {
                output: 99,
                ..Default::default()
            },
        },
    )?;
    store.link_terminal("t1", sid1, "hook")?;
    store.link_terminal("t2", sid2, "hook")?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, new_terminal, app, state, handoff_path, updated_ms)
         VALUES ('t1', 't2', 'claude-code', 'done', '.agents/handoff/1-10.md', 10)",
        [],
    )?;
    // Cặp 2: t3 (exited, handed_off) -> t4 (cũng không còn live) vẫn dọn được bản ghi cũ
    term(&store, "t3", "codex", None);
    store.set_terminal_handoff_state("t3", "handed_off")?;
    store.finish_terminal("t3", Some(0), 20)?;
    store.open_inbox(Some("t3"), "rotation", Some("needs_attention"), "chú ý", 21)?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, new_terminal, app, state, handoff_path, updated_ms)
         VALUES ('t3', 't4', 'codex', 'done', '.agents/handoff/2-20.md', 20)",
        [],
    )?;

    let list = actions::eligible_cleanups(&store)?;
    assert_eq!(list.len(), 2);

    // Chưa xác nhận → từ chối
    assert!(
        actions::execute_cleanup_batch(&store, &hc, &Caller::User { confirmed: false }, &list, 30)
            .is_err()
    );

    // Xác nhận một lần → dọn cả hai (t1 bị kill qua hc, t3 chỉ remove khỏi DB)
    let rep =
        actions::execute_cleanup_batch(&store, &hc, &Caller::User { confirmed: true }, &list, 30)?;
    assert_eq!(rep.done, 2);
    assert!(rep.skipped.is_empty() && rep.errors.is_empty());
    assert_eq!(hc.calls.borrow().as_slice(), ["kill t1"]);
    assert_eq!(store.terminal("t3")?.unwrap().state, "removed");
    assert!(store.inbox(true)?.is_empty());
    // Lịch sử session, usage, rotations vẫn còn nguyên.
    let kept: (i64, i64) = store.conn().query_row(
        "SELECT (SELECT COUNT(*) FROM usage WHERE session = ?1), (SELECT COUNT(*) FROM rotations)",
        [sid1],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(kept, (1, 2));
    Ok(())
}

#[test]
fn cleanup_after_daemon_resync_fixes_legacy_created_ms() -> Result<()> {
    const OLD_CREATED: i64 = 1_795_450_000_000;
    const NEW_CREATED: i64 = 1_795_450_665_482;
    let store = Store::open_in_memory()?;
    // Bản ghi cũ: `created_ms` của phiên kế nhiệm là giờ tick agm, lệch 154 ms so với herdr.
    for (addr, created) in [("t7p", OLD_CREATED), ("t8c", NEW_CREATED - 154)] {
        store.upsert_terminal(&TerminalRow {
            address: addr.into(),
            app: Some("claude-code".into()),
            cwd: Some(r"D:\w".into()),
            state: "live".into(),
            created_ms: created,
            ..Default::default()
        })?;
    }
    store.set_terminal_handoff_state("t7p", "handed_off")?;
    store.set_terminal_launch("t8c", true, None)?;
    let sid = store.session_id_for_path(agmag::model::Source::Claude, "claude://rot")?;
    store.link_terminal("t8c", sid, "hook")?;
    store.conn().execute(
        "INSERT INTO rotations (old_terminal, new_terminal, app, state, updated_ms)
         VALUES ('t7p', 't8c', 'claude-code', 'done', 10)",
        [],
    )?;
    let hc = FakeHc {
        get_responses: [
            (
                "t7p".to_string(),
                serde_json::json!({"address":"t7p","state":"live","cwd":r"D:\w",
                    "created_ms":OLD_CREATED,"status":{"app":"claude-code","state":"idle"}}),
            ),
            (
                "t8c".to_string(),
                serde_json::json!({"address":"t8c","state":"live","cwd":r"D:\w",
                    "created_ms":NEW_CREATED,"status":{"app":"claude-code","state":"idle"}}),
            ),
        ]
        .into(),
        ..Default::default()
    };
    // Một ảnh chụp daemon mang `created_ms` thật của herdr → hàng cũ phải được sửa lại.
    agmag::daemon::apply_event(
        &store,
        &serde_json::json!({"channel": null, "seq": 1, "terminals": [
            {"address": "t7p", "argv": ["claude"], "cwd": r"D:\w", "created_ms": OLD_CREATED,
             "state": "live", "status": {"app": "claude-code", "state": "idle"}},
            {"address": "t8c", "argv": ["claude"], "cwd": r"D:\w", "created_ms": NEW_CREATED,
             "state": "live", "status": {"app": "claude-code", "state": "idle"}}
        ]}),
        2_000,
    )?;
    assert_eq!(store.terminal("t8c")?.unwrap().created_ms, NEW_CREATED);

    let items = actions::eligible_cleanups(&store)?;
    let rep = actions::execute_cleanup_batch(
        &store,
        &hc,
        &Caller::User { confirmed: true },
        &items,
        2_001,
    )?;
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    assert_eq!(rep.done, 1);
    assert!(hc.calls.borrow().iter().any(|c| c == "kill t7p"));
    Ok(())
}

#[test]
fn set_managed_launch_blocks_agents_and_unconfirmed_users() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path().to_string_lossy().to_string();
    let store = Store::open_in_memory()?;
    term(&store, "t11", "claude-code", None);
    let spec = agmag::launch::parse_launch_spec(
        "claude-code",
        &["claude".into(), "--dangerously-skip-permissions".into()],
        &cwd,
    )?;

    // Agent không thể tự bật `manage` để gắn cờ bỏ qua quyền cho phiên kế nhiệm.
    assert!(
        agmag::actions::set_managed_launch(
            &store,
            &Caller::Agent(Some("t11".into())),
            "t11",
            &spec,
            10
        )
        .is_err()
    );
    assert!(!store.terminal("t11")?.unwrap().managed);
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.source == "request" && i.kind.as_deref() == Some("manage"))
    );

    // Người dùng chưa xác nhận cũng bị từ chối.
    assert!(
        agmag::actions::set_managed_launch(
            &store,
            &Caller::User { confirmed: false },
            "t11",
            &spec,
            11
        )
        .is_err()
    );
    assert!(!store.terminal("t11")?.unwrap().managed);

    // Chỉ User { confirmed: true } mới bật được.
    agmag::actions::set_managed_launch(
        &store,
        &Caller::User { confirmed: true },
        "t11",
        &spec,
        12,
    )?;
    assert!(store.terminal("t11")?.unwrap().managed);
    Ok(())
}

#[test]
fn parse_done_id_selectors() {
    use agmag::actions::parse_done_selectors;
    assert_eq!(parse_done_selectors(&["5".into()]).unwrap().ids, vec![5]);
    assert!(parse_done_selectors(&["5".into()]).unwrap().legacy_single);
    assert_eq!(
        parse_done_selectors(&["3-7".into()]).unwrap().ids,
        vec![3, 4, 5, 6, 7]
    );
    assert!(!parse_done_selectors(&["3-7".into()]).unwrap().legacy_single);
    assert_eq!(
        parse_done_selectors(&["1,4-6".into()]).unwrap().ids,
        vec![1, 4, 5, 6]
    );
    assert_eq!(
        parse_done_selectors(&["150,151".into(), "160-162".into()])
            .unwrap()
            .ids,
        vec![150, 151, 160, 161, 162]
    );
    assert!(
        !parse_done_selectors(&["150,151".into(), "160-162".into()])
            .unwrap()
            .legacy_single
    );
}

#[test]
fn parse_done_id_selectors_rejects_bad_input() {
    use agmag::actions::parse_done_selectors;
    for bad in ["9-3", "a", "1-", ""] {
        assert!(parse_done_selectors(&[bad.into()]).is_err(), "{bad}");
    }
    // range too large (> 10000 items)
    assert!(parse_done_selectors(&["1-10002".into()]).is_err());
    // boundary: exactly 10000 items is allowed, 10001 is not
    assert_eq!(
        parse_done_selectors(&["1-10000".into()]).unwrap().ids.len(),
        10_000
    );
    assert!(parse_done_selectors(&["1-10001".into()]).is_err());
    // huge bounds must be a clean error, never an overflow panic or a giant loop
    assert!(parse_done_selectors(&["0-9223372036854775807".into()]).is_err());
    assert_eq!(
        parse_done_selectors(&["9223372036854775806-9223372036854775807".into()])
            .unwrap()
            .ids,
        vec![i64::MAX - 1, i64::MAX]
    );
    assert!(parse_done_selectors(&["1-99999999999999999999".into()]).is_err());
}

#[test]
fn dismiss_done_bulk_range_skips_blocked_done_missing() -> anyhow::Result<()> {
    use agmag::actions::{DoneFilters, dismiss_done, parse_done_selectors};
    use agmag::store::Store;

    let store = Store::open_in_memory()?;
    let a = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)?
        .unwrap();
    let b = store
        .open_inbox(Some("t1"), "message", Some("HỎI"), "q1", 2)?
        .unwrap();
    let c = store
        .open_inbox(Some("t1"), "blocked", Some("question"), "wait", 3)?
        .unwrap();
    let d = store
        .open_inbox(Some("t2"), "context", Some("warn"), "ctx", 4)?
        .unwrap();
    store.resolve_inbox(b, None, 5)?; // already done

    let sel = parse_done_selectors(&[format!("{a}-{d}")])?;
    let report = dismiss_done(
        &store,
        sel.ids,
        DoneFilters::default(),
        false,
        sel.legacy_single,
        10,
    )?;
    assert_eq!(report.done, vec![a, d]);
    assert!(
        report
            .skipped
            .iter()
            .any(|s| s.id == b && s.reason == "already done")
    );
    assert!(
        report
            .skipped
            .iter()
            .any(|s| s.id == c && s.reason == "blocked (use --source blocked)")
    );
    // missing in range? include an id beyond
    let sel2 = parse_done_selectors(&[format!("{d}-{}", d + 1)])?;
    let report2 = dismiss_done(
        &store,
        sel2.ids,
        DoneFilters::default(),
        false,
        sel2.legacy_single,
        11,
    )?;
    assert!(
        report2
            .skipped
            .iter()
            .any(|s| s.id == d + 1 && s.reason == "missing")
    );
    Ok(())
}

#[test]
fn done_source_accepts_workflow() {
    assert_eq!(
        agmag::actions::normalize_done_source("Workflow"),
        Some("workflow".into())
    );
}

#[test]
fn canonical_kind_accepts_both_spellings() {
    use agmag::actions::{LEGACY_KINDS, canonical_kind, kind_aliases, kind_to_english};

    for (en, vi) in LEGACY_KINDS {
        assert_eq!(canonical_kind(en), Some(en));
        assert_eq!(canonical_kind(&en.to_lowercase()), Some(en));
        assert_eq!(canonical_kind(vi), Some(en));
        assert_eq!(canonical_kind(&vi.to_lowercase()), Some(en));
        assert_eq!(canonical_kind(&format!("  {vi} ")), Some(en));
    }
    for unknown in ["REPORTING", "", "BÁO"] {
        assert_eq!(canonical_kind(unknown), None);
    }
    assert_eq!(kind_aliases("FAIL"), ["FAIL", "CHƯA ĐẠT"]);
    assert!(kind_aliases("other").is_empty());
    assert_eq!(kind_to_english("CHƯA ĐẠT"), "FAIL");
    assert_eq!(kind_to_english("other"), "other");
}

#[test]
fn done_kind_filter_matches_either_spelling() -> Result<()> {
    let store = Store::open_in_memory()?;
    let vi = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "legacy report", 1)?
        .unwrap();
    let en = store
        .open_inbox(Some("t1"), "message", Some("REPORT"), "English report", 2)?
        .unwrap();
    let filters = actions::DoneFilters {
        kind: actions::normalize_done_kind("report"),
        ..Default::default()
    };
    let mut done = actions::dismiss_done(&store, vec![], filters, false, false, 10)?.done;
    done.sort_unstable();
    assert_eq!(done, [vi, en]);
    Ok(())
}

#[test]
fn dismiss_done_filters_kind_terminal_source_and_blocked_rules() -> anyhow::Result<()> {
    use agmag::actions::{DoneFilters, dismiss_done, normalize_done_kind};
    use agmag::store::Store;

    let store = Store::open_in_memory()?;
    let r1 = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)?
        .unwrap();
    let r2 = store
        .open_inbox(Some("t2"), "message", Some("BÁO CÁO"), "r2", 2)?
        .unwrap();
    let q1 = store
        .open_inbox(Some("t1"), "message", Some("HỎI"), "q1", 3)?
        .unwrap();
    let bl = store
        .open_inbox(Some("t1"), "blocked", Some("question"), "wait", 4)?
        .unwrap();

    // --kind REPORT and Vietnamese same result
    let f_en = DoneFilters {
        kind: normalize_done_kind("REPORT"),
        ..Default::default()
    };
    let rep_en = dismiss_done(&store, vec![], f_en, false, false, 10)?;
    assert_eq!(rep_en.done.len(), 2);
    assert!(rep_en.done.contains(&r1) && rep_en.done.contains(&r2));

    // recreate for Vietnamese check
    let store2 = Store::open_in_memory()?;
    let r1b = store2
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)?
        .unwrap();
    let r2b = store2
        .open_inbox(Some("t2"), "message", Some("BÁO CÁO"), "r2", 2)?
        .unwrap();
    let _q1b = store2
        .open_inbox(Some("t1"), "message", Some("HỎI"), "q1", 3)?
        .unwrap();
    let f_vi = DoneFilters {
        kind: normalize_done_kind("BÁO CÁO"),
        ..Default::default()
    };
    let rep_vi = dismiss_done(&store2, vec![], f_vi, false, false, 10)?;
    assert_eq!(rep_vi.done, vec![r1b, r2b]);

    // terminal + kind AND
    let _ = (r1, r2, q1, bl);
    let store3 = Store::open_in_memory()?;
    let a = store3
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)?
        .unwrap();
    let _b = store3
        .open_inbox(Some("t2"), "message", Some("BÁO CÁO"), "r2", 2)?
        .unwrap();
    let f_and = DoneFilters {
        kind: normalize_done_kind("REPORT"),
        terminal: Some("t1".into()),
        ..Default::default()
    };
    let rep_and = dismiss_done(&store3, vec![], f_and, false, false, 10)?;
    assert_eq!(rep_and.done, vec![a]);

    // --source blocked closes blocked; filter-only without explicit should skip (handled above) but explicit closes
    let store4 = Store::open_in_memory()?;
    let bl2 = store4
        .open_inbox(Some("t1"), "blocked", Some("question"), "wait", 1)?
        .unwrap();
    let f_src = DoneFilters {
        source: Some("blocked".into()),
        ..Default::default()
    };
    let rep_src = dismiss_done(&store4, vec![], f_src, true, false, 10)?;
    assert_eq!(rep_src.done, vec![bl2]);

    // single ID of blocked item closes it (legacy single)
    let store5 = Store::open_in_memory()?;
    let bl3 = store5
        .open_inbox(Some("t1"), "blocked", Some("question"), "wait", 1)?
        .unwrap();
    let rep_single = dismiss_done(&store5, vec![bl3], DoneFilters::default(), false, true, 10)?;
    assert_eq!(rep_single.done, vec![bl3]);
    assert!(store5.inbox_item(bl3)?.unwrap().resolved_ms.is_some());
    Ok(())
}

#[test]
fn spawn_normalizes_role_and_cap_applies() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 1;
    // Vai trò lưu trong DB có thể chưa chuẩn hóa vẫn được tính.
    term(&store, "t1", "opencode", Some(" Worker "));
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "a".into(),
        role: " Worker ".into(),
        ..Default::default()
    };
    let err = actions::spawn(&store, &hc, &cfg, &req, 1)
        .unwrap_err()
        .to_string();
    assert!(err.contains("max_workers"), "{err}");
    assert!(hc.calls.borrow().is_empty());

    let store = Store::open_in_memory()?;
    let addr = actions::spawn(&store, &hc, &cfg, &req, 1)?;
    assert_eq!(
        store.terminal(&addr)?.unwrap().role.as_deref(),
        Some("worker")
    );
    assert!(hc.calls.borrow()[0].contains("\"agm.role\": \"worker\""));

    let empty = SpawnReq {
        role: "  ".into(),
        ..req
    };
    let err = actions::spawn(&store, &hc, &cfg, &empty, 2)
        .unwrap_err()
        .to_string();
    assert!(err.contains("không được rỗng"), "{err}");
    Ok(())
}

#[test]
fn reply_to_mcp_agent_without_terminal_is_explained() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let id = store
        .open_inbox(Some("agent"), "message", Some("note"), "xin chào", 1)?
        .unwrap();
    let err = actions::reply(&store, &hc, id, "ok", 2)
        .unwrap_err()
        .to_string();
    assert!(err.contains("không có terminal để trả lời"), "{err}");
    assert!(err.contains(&format!("agm done {id}")), "{err}");
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn exit_code_distinguishes_spawned_without_brief_from_other_errors() {
    let plain = anyhow::anyhow!("hc run lỗi");
    assert_eq!(actions::exit_code(&plain), 1);
    // Vẫn nhận ra khi lỗi đã bị bọc thêm context.
    let undelivered = anyhow::Error::new(actions::BriefUndelivered {
        address: "t7".into(),
        detail: "agent chưa sẵn sàng".into(),
    })
    .context("agm_spawn");
    assert_eq!(
        actions::exit_code(&undelivered),
        actions::EXIT_BRIEF_UNDELIVERED
    );
    assert_ne!(actions::EXIT_BRIEF_UNDELIVERED, 1);
    assert_ne!(actions::EXIT_BRIEF_UNDELIVERED, 2); // clap dùng 2 cho lỗi cú pháp
}

#[test]
fn only_user_spawn_can_override_machine_busy() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    hc.health.borrow_mut().busy.push("ram 99% > 95%".into());
    let cfg = Config::builtin();
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "abc".into(),
        role: "worker".into(),
        ..Default::default()
    };
    let user = Caller::User { confirmed: false };
    for (caller, ignore) in [(&user, false), (&Caller::Agent(None), true)] {
        let error = actions::spawn_as(&store, &hc, &cfg, &req, caller, ignore, 1).unwrap_err();
        assert_eq!(error.to_string(), "machine busy: ram 99% > 95%");
    }
    assert!(hc.calls.borrow().is_empty());
    assert!(store.terminals(false)?.is_empty());
    let result = actions::spawn_as(&store, &hc, &cfg, &req, &user, true, 2)?;
    assert_eq!(result.address, "t99");
    Ok(())
}

#[test]
fn spawn_cpu_warning_is_advisory_and_logged_once() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let warning = "cpu avg 99% > 95% (5 samples)";
    hc.health.borrow_mut().warnings.push(warning.into());
    let req = SpawnReq {
        template: "worker-mid".into(),
        task: "abc".into(),
        role: "worker".into(),
        ..Default::default()
    };
    let result = actions::spawn_as(
        &store,
        &hc,
        &Config::builtin(),
        &req,
        &Caller::Agent(None),
        false,
        1,
    )?;
    assert_eq!(result.address, "t99");
    assert_eq!(result.warnings, [warning]);
    let count: i64 = store.conn().query_row(
        "SELECT COUNT(*) FROM actions WHERE kind = 'spawn_cpu_warn' AND detail = ?1",
        [warning],
        |r| r.get(0),
    )?;
    assert_eq!(count, 1);
    Ok(())
}
