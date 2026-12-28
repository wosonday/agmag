mod common;

use agmag::config::{Config, TemplateCfg};
use agmag::model::{ContextSnapshot, QuotaSnapshot, QuotaWindow, Source, Usage, UsageRecord};
use agmag::policy::{self, spawn_blocked_by_budget, task_tokens, validate_budget};
use agmag::report;
use agmag::store::{BudgetRow, Store, TerminalRow};
use anyhow::Result;
use common::{
    FakeHc, PROVIDER_SCOPE, insert_provider_quota, provider_block_config, seed_provider_block,
};

/// Terminal của đầu việc `task`, liên kết với một phiên đã tiêu `output` token.
fn worker(store: &Store, addr: &str, app: &str, task: &str, output: u64) -> i64 {
    store
        .upsert_terminal(&TerminalRow {
            address: addr.into(),
            name: Some(format!("w-{addr}")),
            app: Some(app.into()),
            task: Some(task.into()),
            role: Some("worker".into()),
            state: "live".into(),
            ..Default::default()
        })
        .unwrap();
    let sid = store
        .session_id_for_path(Source::OpenCode, &format!("opencode://{addr}"))
        .unwrap();
    store
        .upsert_usage(
            sid,
            &UsageRecord {
                dedupe_key: "k".into(),
                ts_ms: 1,
                model: Some("gpt-6.1-sol".into()),
                usage: Usage {
                    output,
                    ..Default::default()
                },
            },
        )
        .unwrap();
    store.link_terminal(addr, sid, "auto").unwrap();
    sid
}

fn budget(store: &Store, scope: &str, unit: &str, soft: f64, hard: f64, action: &str) {
    store
        .set_budget(&BudgetRow {
            scope: scope.into(),
            unit: unit.into(),
            soft,
            hard,
            action: action.into(),
        })
        .unwrap();
}

#[test]
fn validate_budget_units_and_actions() {
    assert_eq!(
        validate_budget("task:a", 1.0, 2.0, "notify").unwrap(),
        "tokens"
    );
    assert_eq!(
        validate_budget("provider:codex:10080", 80.0, 95.0, "notify").unwrap(),
        "percent"
    );
    assert_eq!(
        validate_budget("provider:codex:10080", 80.0, 95.0, "block").unwrap(),
        "percent"
    );
    let err = validate_budget("task:a", 1.0, 2.0, "block")
        .unwrap_err()
        .to_string();
    assert!(err.contains("block"), "{err}");
    assert!(validate_budget("bogus", 1.0, 2.0, "notify").is_err());
    assert!(validate_budget("task:a", f64::NAN, 2.0, "notify").is_err());
    assert!(validate_budget("task:a", -1.0, 2.0, "notify").is_err());
    assert!(validate_budget("task:a", 3.0, 2.0, "notify").is_err());
    assert!(validate_budget("task:a", 1.0, 2.0, "explode").is_err());
}

#[test]
fn task_tokens_sums_linked_sessions() -> Result<()> {
    let store = Store::open_in_memory()?;
    worker(&store, "t1", "opencode", "a", 100);
    worker(&store, "t2", "opencode", "a", 50);
    worker(&store, "t3", "opencode", "b", 7);
    assert_eq!(task_tokens(&store, "a")?, 150);
    Ok(())
}

#[test]
fn task_soft_budget_opens_inbox_once() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    worker(&store, "t1", "opencode", "a", 120);
    budget(&store, "task:a", "tokens", 100.0, 1000.0, "notify");
    policy::tick(&store, &Config::builtin(), &hc, 1)?;
    policy::tick(&store, &Config::builtin(), &hc, 2)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert!(
        inbox[0].text.contains("task:a") && inbox[0].text.contains("mềm"),
        "{}",
        inbox[0].text
    );
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn manager_is_notified_when_configured() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    worker(&store, "t1", "opencode", "a", 120);
    budget(&store, "task:a", "tokens", 100.0, 1000.0, "notify");
    let mut cfg = Config::builtin();
    cfg.policy.manager = Some("codex-mgr".into());
    policy::tick(&store, &cfg, &hc, 1)?;
    policy::tick(&store, &cfg, &hc, 2)?;
    let calls = hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send codex-mgr if_idle=true"));
    Ok(())
}

#[test]
fn hard_budget_blocks_spawn() -> Result<()> {
    let store = Store::open_in_memory()?;
    worker(&store, "t1", "opencode", "a", 500);
    assert_eq!(spawn_blocked_by_budget(&store, "a")?, None);
    budget(&store, "task:a", "tokens", 100.0, 400.0, "notify");
    let reason = spawn_blocked_by_budget(&store, "a")?.unwrap();
    assert!(reason.contains("400"), "{reason}");
    Ok(())
}

#[test]
fn hard_action_never_kills_codex_claude() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc {
        apps: vec![
            ("t1".into(), "codex".into()),
            ("t2".into(), "opencode".into()),
        ],
        ..Default::default()
    };
    worker(&store, "t1", "codex", "a", 300);
    worker(&store, "t2", "opencode", "a", 300);
    budget(&store, "task:a", "tokens", 100.0, 400.0, "kill");
    policy::tick(&store, &Config::builtin(), &hc, 1)?;
    assert_eq!(hc.calls.borrow().as_slice(), ["kill t2"]);
    assert!(
        store
            .inbox(true)?
            .iter()
            .any(|i| i.source == "request" && i.terminal.as_deref() == Some("t1"))
    );
    Ok(())
}

#[test]
fn provider_block_reports_reason() -> Result<()> {
    let store = Store::open_in_memory()?;
    let cfg = provider_block_config();
    let now = 60_000;
    seed_provider_block(&store, now)?;
    let reason = policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", now)?
        .expect("provider quota over the hard limit must block");
    assert!(
        reason.contains(PROVIDER_SCOPE) && reason.contains("worker-mid"),
        "{reason}"
    );

    insert_provider_quota(&store, now + 1, 95.0)?;
    assert!(policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", now + 1)?.is_some());
    Ok(())
}

const CODEX_SCOPE: &str = "provider:codex:10080";
const QUOTA_NOW: i64 = 1_800_000_000_000;

fn codex_quota_fixture() -> Result<(Store, Config)> {
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.templates.insert(
        "worker-mid".into(),
        TemplateCfg {
            provider: Some("codex".into()),
            account: None,
        },
    );
    budget(&store, CODEX_SCOPE, "percent", 80.0, 90.0, "block");
    Ok((store, cfg))
}

fn insert_codex_quota(
    store: &Store,
    observed_ms: i64,
    used_percent: f64,
    resets_at_s: i64,
) -> Result<()> {
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: observed_ms,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent,
            resets_at_s,
        }],
    })
}

fn insert_stale_codex_quota(store: &Store, cfg: &Config) -> Result<()> {
    insert_codex_quota(
        store,
        QUOTA_NOW - (cfg.policy.quota_stale_min as i64 + 1) * 60_000,
        10.0,
        QUOTA_NOW / 1000 + 86_400,
    )
}

#[test]
fn template_checks_only_its_own_account_budget() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.templates.get_mut("worker-mid").unwrap().account = Some("wsl".into());
    insert_codex_quota(&store, QUOTA_NOW, 95., QUOTA_NOW / 1000 + 3600)?;
    assert!(policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?.is_none());
    budget(
        &store,
        "provider:codex@wsl:10080",
        "percent",
        80.,
        90.,
        "block",
    );
    cfg.policy.block_on_stale_quota = true;
    assert!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?
            .unwrap()
            .contains("stale")
    );
    store
        .conn()
        .execute("UPDATE quota SET provider='codex@wsl'", [])?;
    cfg.policy.block_on_stale_quota = false;
    assert!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?
            .unwrap()
            .contains("codex@wsl")
    );
    Ok(())
}

#[test]
fn stale_quota_blocks_template_spawn_when_flag_on() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    insert_stale_codex_quota(&store, &cfg)?;
    let reason = policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?;
    assert_eq!(
        reason.as_deref(),
        Some(
            "provider budget provider:codex:10080: quota data is stale or missing and [policy].block_on_stale_quota is on (template worker-mid is blocked)"
        )
    );
    Ok(())
}

#[test]
fn missing_quota_blocks_template_spawn_when_flag_on() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    let reason = policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?
        .expect("missing quota must block a mapped template");
    assert!(reason.contains("stale or missing"), "{reason}");
    Ok(())
}

#[test]
fn fresh_quota_below_hard_passes_when_flag_on() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    insert_codex_quota(&store, QUOTA_NOW - 60_000, 10.0, QUOTA_NOW / 1000 + 3600)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?,
        None
    );
    Ok(())
}

#[test]
fn stale_quota_passes_when_flag_off() -> Result<()> {
    let (store, cfg) = codex_quota_fixture()?;
    insert_stale_codex_quota(&store, &cfg)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?,
        None
    );
    Ok(())
}

#[test]
fn reset_window_counts_as_fresh() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    insert_codex_quota(&store, QUOTA_NOW - 60_000, 96.0, QUOTA_NOW / 1000 - 1)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?,
        None
    );
    assert!(matches!(
        policy::provider_quota(&store, &cfg, "codex", 10080, QUOTA_NOW)?,
        policy::ProviderQuota::Fresh(0.0)
    ));
    Ok(())
}

#[test]
fn stale_quota_never_blocks_managed_successor() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    budget(
        &store,
        "provider:claude:300",
        "percent",
        80.0,
        90.0,
        "block",
    );
    store.insert_quota(&QuotaSnapshot {
        provider: "claude".into(),
        ts_ms: QUOTA_NOW - (cfg.policy.quota_stale_min as i64 + 1) * 60_000,
        windows: vec![QuotaWindow {
            window_minutes: 300,
            used_percent: 10.0,
            resets_at_s: QUOTA_NOW / 1000 + 3600,
        }],
    })?;
    insert_stale_codex_quota(&store, &cfg)?;
    for app in ["claude-code", "codex"] {
        assert_eq!(
            policy::successor_blocked(&store, &cfg, app, QUOTA_NOW)?,
            None
        );
    }
    Ok(())
}

#[test]
fn stale_block_reason_is_stable() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    insert_stale_codex_quota(&store, &cfg)?;
    let reason = policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?;
    assert!(reason.is_some());
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW + 3_600_000)?,
        reason
    );
    Ok(())
}

#[test]
fn hard_limit_takes_precedence_over_missing_quota() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    budget(
        &store,
        "provider:codex:1000",
        "percent",
        80.0,
        90.0,
        "block",
    );
    insert_codex_quota(&store, QUOTA_NOW, 90.0, QUOTA_NOW / 1000 + 3600)?;
    let reason = policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?
        .expect("fresh quota at the hard limit must block");
    assert!(reason.contains("exceeded the hard limit"), "{reason}");
    Ok(())
}

#[test]
fn stale_quota_flag_only_checks_block_budgets_for_the_mapped_provider() -> Result<()> {
    let (store, mut cfg) = codex_quota_fixture()?;
    cfg.policy.block_on_stale_quota = true;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-fast", QUOTA_NOW)?,
        None
    );
    budget(&store, CODEX_SCOPE, "percent", 80.0, 90.0, "notify");
    budget(
        &store,
        "provider:claude:300",
        "percent",
        80.0,
        90.0,
        "block",
    );
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", QUOTA_NOW)?,
        None
    );
    Ok(())
}

#[test]
fn successor_blocked_maps_apps() -> Result<()> {
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.policy.quota_stale_min = 2;
    let now = 1_000;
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
            resets_at_s: 18_001,
        }],
    })?;
    let reason = policy::successor_blocked(&store, &cfg, "claude-code", now)?
        .expect("fresh Claude quota over the hard limit must block");
    assert_eq!(
        reason,
        "provider budget provider:claude:300 exceeded the hard limit: 97% / 95% (successor session for claude-code is blocked)"
    );
    assert_eq!(policy::successor_blocked(&store, &cfg, "codex", now)?, None);
    assert_eq!(
        policy::successor_blocked(&store, &cfg, "opencode", now)?,
        None
    );
    let later = now + 120_001;
    assert_eq!(
        policy::successor_blocked(&store, &cfg, "claude-code", later)?,
        None
    );
    Ok(())
}

#[test]
fn provider_block_ignores_unmapped_template_notify_action_and_stale_data() -> Result<()> {
    let store = Store::open_in_memory()?;
    let mut cfg = provider_block_config();
    cfg.policy.quota_stale_min = 2;
    let now = 60_000;
    budget(&store, PROVIDER_SCOPE, "percent", 80.0, 95.0, "block");
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", now)?,
        None,
        "missing quota"
    );

    seed_provider_block(&store, now)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-fast", now)?,
        None,
        "unmapped template"
    );
    let later = now + 3 * 60_000;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", later)?,
        None,
        "stale quota"
    );
    insert_provider_quota(&store, later, 50.0)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", later)?,
        None,
        "below the hard limit"
    );

    budget(&store, PROVIDER_SCOPE, "percent", 80.0, 95.0, "notify");
    insert_provider_quota(&store, later + 1, 97.0)?;
    assert_eq!(
        policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", later + 1)?,
        None,
        "notification budget"
    );
    Ok(())
}

#[test]
fn budgets_tick_block_text_mentions_blocked_spawns() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let now = 60_000;
    seed_provider_block(&store, now)?;
    policy::tick(&store, &provider_block_config(), &hc, now)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert!(inbox[0].text.contains(PROVIDER_SCOPE), "{}", inbox[0].text);
    assert!(
        inbox[0]
            .text
            .contains("spawns of templates mapped to opencode-go are blocked"),
        "{}",
        inbox[0].text
    );
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn provider_quota_budget() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: 1,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 86.0,
            resets_at_s: 9,
        }],
    })?;
    budget(
        &store,
        "provider:codex:10080",
        "percent",
        80.0,
        95.0,
        "notify",
    );
    policy::tick(&store, &Config::builtin(), &hc, 2)?;
    assert!(store.inbox(true)?[0].text.contains("provider:codex:10080"));
    Ok(())
}

#[test]
fn provider_budget_ignores_quota_whose_window_has_reset() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    // 96% used, window resets at t = 9 s; nothing newer has been logged since.
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: 1,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 96.0,
            resets_at_s: 9,
        }],
    })?;
    budget(
        &store,
        "provider:codex:10080",
        "percent",
        80.0,
        95.0,
        "notify",
    );
    let b = store.budgets()?.into_iter().next().unwrap();
    assert_eq!(
        policy::budget_value(&store, &Config::builtin(), &b, 5_000)?,
        Some(96.0),
        "before the reset the logged value counts"
    );
    assert_eq!(
        policy::budget_value(&store, &Config::builtin(), &b, 10_000)?,
        Some(0.0),
        "after the reset the old 96% must not count"
    );
    policy::tick(&store, &Config::builtin(), &hc, 10_000)?;
    assert!(
        store.inbox(true)?.is_empty(),
        "no budget alarm from a stale, already-reset window"
    );
    Ok(())
}

/// Dữ liệu stale xử lý như KHÔNG có dữ liệu: `provider_percent` trả `None` (nhánh unknown
/// hiện có) — không tự chặn và không tự nới ngân sách. Dữ liệu tươi giữ nguyên giá trị.
#[test]
fn provider_percent_unknown_on_stale_quota() -> Result<()> {
    let store = Store::open_in_memory()?;
    let now_ms = 1_800_000_000_000_i64;
    // (a) Quota cũ hơn ngưỡng 60 phút → unknown.
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: now_ms - 61 * 60_000,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 84.0,
            resets_at_s: now_ms / 1000 + 86_400,
        }],
    })?;
    assert_eq!(
        policy::provider_percent(&store, &Config::builtin(), "codex", 10080, now_ms)?,
        None,
        "quota stale phải ra unknown, không phải con số"
    );

    // (b) Quota mới nhưng có usage OpenCode `openai/*` sau observed_ms → unknown.
    let observed_ms = now_ms - 5 * 60_000;
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: observed_ms,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 84.0,
            resets_at_s: now_ms / 1000 + 86_400,
        }],
    })?;
    let sid = store.session_id_for_path(Source::OpenCode, "opencode://newer")?;
    store.upsert_usage(
        sid,
        &UsageRecord {
            dedupe_key: "k".into(),
            ts_ms: observed_ms + 60_000,
            model: Some("openai/gpt-6.1-sol".into()),
            usage: Usage {
                output: 10,
                ..Default::default()
            },
        },
    )?;
    assert_eq!(
        policy::provider_percent(&store, &Config::builtin(), "codex", 10080, now_ms)?,
        None,
        "usage mới cùng gói sau observed_ms phải ra unknown"
    );

    // Hồi quy: quota tươi (không usage mới) vẫn trả đúng giá trị đã dùng.
    let fresh_ms = now_ms - 60_000;
    store.insert_quota(&QuotaSnapshot {
        provider: "claude".into(),
        ts_ms: fresh_ms,
        windows: vec![QuotaWindow {
            window_minutes: 300,
            used_percent: 37.0,
            resets_at_s: now_ms / 1000 + 3_600,
        }],
    })?;
    assert_eq!(
        policy::provider_percent(&store, &Config::builtin(), "claude", 300, now_ms)?,
        Some(37.0),
        "dữ liệu tươi không đổi so với trước"
    );
    Ok(())
}

#[test]
fn ctx_warn_at_50() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    let sid = worker(&store, "t1", "opencode", "a", 1);
    store.set_context(
        sid,
        &ContextSnapshot {
            ts_ms: 1,
            used_tokens: 240_000,
            window_tokens: Some(475_000),
        },
    )?;
    policy::tick(&store, &Config::builtin(), &hc, 2)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(
        (inbox[0].source.as_str(), inbox[0].terminal.as_deref()),
        ("context", Some("t1"))
    );
    Ok(())
}

#[test]
fn policy_off_does_nothing() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    worker(&store, "t2", "opencode", "a", 300);
    budget(&store, "task:a", "tokens", 100.0, 200.0, "kill");
    store.set_setting("policy", "off")?;
    policy::tick(&store, &Config::builtin(), &hc, 1)?;
    assert!(hc.calls.borrow().is_empty());
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

#[test]
fn dismissed_budget_alert_does_not_fire_again() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc {
        apps: vec![("t2".into(), "opencode".into())],
        ..Default::default()
    };
    worker(&store, "t2", "opencode", "a", 300);
    budget(&store, "task:a", "tokens", 100.0, 200.0, "kill");
    policy::tick(&store, &Config::builtin(), &hc, 1)?;
    assert_eq!(hc.calls.borrow().len(), 1);
    for item in store.inbox(true)? {
        store.resolve_inbox(item.id, None, 2)?;
    }
    policy::tick(&store, &Config::builtin(), &hc, 3)?;
    policy::tick(&store, &Config::builtin(), &hc, 4)?;
    assert_eq!(hc.calls.borrow().len(), 1, "{:?}", hc.calls.borrow());
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

const DAY: i64 = 86_400_000;

#[test]
fn retired_budget_warns_once_after_dismiss() -> Result<()> {
    let (store, cfg) = codex_quota_fixture()?;
    let hc = FakeHc::default();
    let observed = QUOTA_NOW - 15 * DAY;
    insert_codex_quota(&store, observed, 95.0, QUOTA_NOW / 1_000 + 3_600)?;

    policy::tick(&store, &cfg, &hc, QUOTA_NOW)?;
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 1)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    let warning = &inbox[0];
    assert_eq!(warning.kind.as_deref(), Some("retired_budget"));
    assert!(warning.terminal.is_none());
    assert_eq!(warning.source, "quota");
    assert_eq!(
        warning.text,
        "budget provider:codex:10080 points at quota codex (10080 min) with no data for more than 14 days; remove it with agm budget rm provider:codex:10080"
    );
    let key = "quota_retired_warned:provider:codex:10080";
    assert_eq!(store.setting(key)?, Some(observed.to_string()));

    store.resolve_inbox(warning.id, None, QUOTA_NOW + 2)?;
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 3)?;
    assert!(store.inbox(true)?.is_empty());

    insert_codex_quota(&store, observed + 1, 95.0, QUOTA_NOW / 1_000 + 3_600)?;
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 4)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].kind.as_deref(), Some("retired_budget"));
    assert_ne!(inbox[0].id, warning.id);
    assert_eq!(store.setting(key)?, Some((observed + 1).to_string()));
    Ok(())
}

#[test]
fn fresh_budget_does_not_warn() -> Result<()> {
    let (store, cfg) = codex_quota_fixture()?;
    let hc = FakeHc::default();
    let observed = QUOTA_NOW - 14 * DAY;
    insert_codex_quota(&store, observed, 95.0, QUOTA_NOW / 1_000 + 3_600)?;

    policy::tick(&store, &cfg, &hc, QUOTA_NOW)?;
    assert!(store.inbox(true)?.is_empty());

    // The views retire on whole seconds: the pair becomes retired one second later.
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 1_000)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].kind.as_deref(), Some("retired_budget"));
    Ok(())
}

#[test]
fn retired_budget_uses_the_view_second_boundary() -> Result<()> {
    let now = 1_800_000_000_500;
    let now_s = now / 1_000;
    // 14 days + 1 ms old: past the millisecond cutoff but inside the whole-second
    // window the views use.
    let row = now - 14 * DAY - 1;
    for (observed, hidden) in [(row, false), (row - 1_000, true)] {
        let (store, cfg) = codex_quota_fixture()?;
        let hc = FakeHc::default();
        insert_codex_quota(&store, observed, 95.0, now_s + 3_600)?;

        policy::tick(&store, &cfg, &hc, now)?;
        let inbox = store.inbox(true)?;
        let rows = report::quota_with_config(&store, &cfg, now_s)?;
        assert_eq!(inbox.len(), usize::from(hidden), "observed {observed}");
        assert_eq!(rows.is_empty(), hidden, "observed {observed}");
        if hidden {
            assert_eq!(inbox[0].kind.as_deref(), Some("retired_budget"));
        }
    }
    Ok(())
}

#[test]
fn newer_retired_row_warns_after_first_item_is_dismissed() -> Result<()> {
    let (store, cfg) = codex_quota_fixture()?;
    let hc = FakeHc::default();
    let observed = QUOTA_NOW - 15 * DAY;
    insert_codex_quota(&store, observed, 95.0, QUOTA_NOW / 1_000 + 3_600)?;

    policy::tick(&store, &cfg, &hc, QUOTA_NOW)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    let first = inbox[0].id;

    // A newer (still retired) row arrives while the first item stays open.
    insert_codex_quota(&store, observed + 1, 95.0, QUOTA_NOW / 1_000 + 3_600)?;
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 1)?;
    assert_eq!(store.inbox(true)?.len(), 1, "the open item is reused");
    assert_eq!(
        store.setting("quota_retired_warned:provider:codex:10080")?,
        Some(observed.to_string()),
        "the key must not advance while the item is still open"
    );

    store.resolve_inbox(first, None, QUOTA_NOW + 2)?;
    policy::tick(&store, &cfg, &hc, QUOTA_NOW + 3)?;
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].kind.as_deref(), Some("retired_budget"));
    assert_ne!(inbox[0].id, first);
    Ok(())
}

/// 45% ngữ cảnh: Claude Code cảnh báo (ngưỡng riêng 40%), thợ OpenCode thì chưa (ngưỡng chung 50%).
#[test]
fn ctx_warn_uses_interactive_threshold_for_claude_and_codex() -> Result<()> {
    for (app, expect) in [("claude-code", 1), ("codex", 1), ("opencode", 0)] {
        let store = Store::open_in_memory()?;
        let hc = FakeHc::default();
        let sid = worker(&store, "t1", app, "a", 1);
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: 1,
                used_tokens: 45_000,
                window_tokens: Some(100_000),
            },
        )?;
        policy::tick(&store, &Config::builtin(), &hc, 2)?;
        assert_eq!(store.inbox(true)?.len(), expect, "{app}");
    }
    Ok(())
}

/// Biên dưới: Claude Code ở 35% chưa cảnh báo; ở 40% cảnh báo và câu báo ghi đúng ngưỡng 40%.
#[test]
fn interactive_ctx_warn_boundary_and_text() -> Result<()> {
    for (used, expect) in [(35_000, 0), (40_000, 1)] {
        let store = Store::open_in_memory()?;
        let sid = worker(&store, "t1", "claude-code", "a", 1);
        store.set_context(
            sid,
            &ContextSnapshot {
                ts_ms: 1,
                used_tokens: used,
                window_tokens: Some(100_000),
            },
        )?;
        policy::tick(&store, &Config::builtin(), &FakeHc::default(), 2)?;
        let inbox = store.inbox(true)?;
        assert_eq!(inbox.len(), expect, "{used}");
        if let Some(item) = inbox.first() {
            assert!(item.text.contains("40%"), "{}", item.text);
        }
    }
    Ok(())
}

#[test]
fn disabled_quota_providers_preserve_all_budget_decisions_and_account_isolation() -> Result<()> {
    use agmag::policy::ProviderQuota;

    let states = ["fresh_over", "stale", "missing", "retired"];
    for state in states {
        for block_stale in [false, true] {
            let store = Store::open_in_memory()?;
            store.set_budget(&BudgetRow {
                scope: "provider:codex@wsl:10080".into(),
                unit: "percent".into(),
                soft: 80.0,
                hard: 95.0,
                action: "block".into(),
            })?;
            store.set_budget(&BudgetRow {
                scope: "provider:codex:10080".into(),
                unit: "percent".into(),
                soft: 80.0,
                hard: 95.0,
                action: "block".into(),
            })?;
            store.set_budget(&BudgetRow {
                scope: "provider:opencode-go:300".into(),
                unit: "percent".into(),
                soft: 80.0,
                hard: 95.0,
                action: "block".into(),
            })?;

            // Seed WSL codex and opencode-go in the test state; keep win codex healthy (fresh 10%).
            store.insert_quota(&QuotaSnapshot {
                provider: "codex".into(),
                ts_ms: QUOTA_NOW - 60_000,
                windows: vec![QuotaWindow {
                    window_minutes: 10080,
                    used_percent: 10.0,
                    resets_at_s: QUOTA_NOW / 1_000 + 3_600,
                }],
            })?;
            store.set_setting("quota_limited:opencode-go:300", "1")?;

            let ts = match state {
                "fresh_over" => Some(QUOTA_NOW - 60_000),
                "stale" => Some(QUOTA_NOW - 120 * 60_000),
                "retired" => Some(QUOTA_NOW - 15 * DAY),
                "missing" => None,
                _ => unreachable!(),
            };
            if let Some(ts_ms) = ts {
                store.insert_quota(&QuotaSnapshot {
                    provider: "codex@wsl".into(),
                    ts_ms,
                    windows: vec![QuotaWindow {
                        window_minutes: 10080,
                        used_percent: 96.0,
                        resets_at_s: QUOTA_NOW / 1_000 + 3_600,
                    }],
                })?;
                store.insert_quota(&QuotaSnapshot {
                    provider: "opencode-go".into(),
                    ts_ms,
                    windows: vec![QuotaWindow {
                        window_minutes: 300,
                        used_percent: 97.0,
                        resets_at_s: QUOTA_NOW / 1_000 + 3_600,
                    }],
                })?;
            }

            let build_cfg = |disabled: bool| -> Config {
                let mut cfg = Config::builtin();
                cfg.accounts.insert(
                    "wsl".into(),
                    toml::from_str("env = 'wsl'\ndistro = 'Ubuntu-D'\ntools = ['agy', 'codex']")
                        .unwrap(),
                );
                cfg.templates.insert(
                    "wsl-codex".into(),
                    agmag::config::TemplateCfg {
                        provider: Some("codex".into()),
                        account: Some("wsl".into()),
                    },
                );
                cfg.templates.insert(
                    "win-codex".into(),
                    agmag::config::TemplateCfg {
                        provider: Some("codex".into()),
                        account: Some("win".into()),
                    },
                );
                cfg.templates.insert(
                    "go-worker".into(),
                    agmag::config::TemplateCfg {
                        provider: Some("opencode-go".into()),
                        account: None,
                    },
                );
                cfg.policy.block_on_stale_quota = block_stale;
                if disabled {
                    cfg.policy.disabled_quota_providers =
                        vec!["codex@wsl".into(), "opencode-go".into()];
                }
                cfg
            };

            let before = build_cfg(false);
            let after = build_cfg(true);

            // Report hides disabled providers while keeping local codex visible.
            let after_report = report::quota_with_config(&store, &after, QUOTA_NOW / 1_000)?;
            assert!(
                after_report
                    .iter()
                    .all(|r| r.provider != "codex@wsl" && r.provider != "opencode-go")
            );

            // Every policy decision & reason must be byte-for-byte identical before and after disable.
            assert_eq!(
                policy::provider_quota(&store, &before, "codex@wsl", 10080, QUOTA_NOW)?,
                policy::provider_quota(&store, &after, "codex@wsl", 10080, QUOTA_NOW)?,
                "{state} block_stale={block_stale}"
            );
            assert_eq!(
                policy::provider_quota(&store, &before, "opencode-go", 300, QUOTA_NOW)?,
                policy::provider_quota(&store, &after, "opencode-go", 300, QUOTA_NOW)?,
                "{state} block_stale={block_stale}"
            );
            assert_eq!(
                policy::provider_quota_unknown(&store, &before, "codex@wsl", QUOTA_NOW)?,
                policy::provider_quota_unknown(&store, &after, "codex@wsl", QUOTA_NOW)?,
                "{state} block_stale={block_stale}"
            );
            assert_eq!(
                policy::spawn_blocked_by_provider(&store, &before, "wsl-codex", QUOTA_NOW)?,
                policy::spawn_blocked_by_provider(&store, &after, "wsl-codex", QUOTA_NOW)?,
                "{state} block_stale={block_stale}"
            );
            assert_eq!(
                policy::spawn_blocked_by_provider(&store, &before, "go-worker", QUOTA_NOW)?,
                policy::spawn_blocked_by_provider(&store, &after, "go-worker", QUOTA_NOW)?,
                "{state} block_stale={block_stale}"
            );
            assert_eq!(
                policy::spawn_blocked_by_provider(&store, &before, "win-codex", QUOTA_NOW)?,
                None,
                "wsl budget must never block win codex"
            );
            assert_eq!(
                policy::spawn_blocked_by_provider(&store, &after, "win-codex", QUOTA_NOW)?,
                None,
                "disabled wsl budget must never block win codex"
            );

            // Verify expected semantics for each state explicitly.
            let expected_pq = match state {
                "fresh_over" => ProviderQuota::Fresh(96.0),
                "stale" | "retired" => ProviderQuota::Stale,
                "missing" => ProviderQuota::Missing,
                _ => unreachable!(),
            };
            assert_eq!(
                policy::provider_quota(&store, &after, "codex@wsl", 10080, QUOTA_NOW)?,
                expected_pq
            );
            let blocked_wsl =
                policy::spawn_blocked_by_provider(&store, &after, "wsl-codex", QUOTA_NOW)?;
            let should_block = state == "fresh_over" || block_stale;
            assert_eq!(
                blocked_wsl.is_some(),
                should_block,
                "{state} block_stale={block_stale}: {blocked_wsl:?}"
            );

            // policy::tick still emits budget/retired_budget inbox items & preserves quota_limited flag.
            let hc = FakeHc::default();
            policy::tick(&store, &after, &hc, QUOTA_NOW)?;
            assert_eq!(
                store.setting("quota_limited:opencode-go:300")?.as_deref(),
                Some("1"),
                "disabling must not clear quota_limited"
            );
            let inbox = store.inbox(true)?;
            if state == "fresh_over" {
                assert!(
                    inbox.iter().any(|i| i.text.contains("codex@wsl")),
                    "hard budget warning must still fire for disabled provider"
                );
            } else if state == "retired" {
                assert!(
                    inbox
                        .iter()
                        .any(|i| i.kind.as_deref() == Some("retired_budget")
                            && i.text.contains("codex@wsl")),
                    "retired_budget warning must still fire for disabled provider"
                );
            }
        }
    }

    // Reverse isolation: win codex over hard limit must NOT block codex@wsl even when codex is disabled.
    let store = Store::open_in_memory()?;
    for provider in ["codex", "codex@wsl"] {
        store.set_budget(&BudgetRow {
            scope: format!("provider:{provider}:10080"),
            unit: "percent".into(),
            soft: 80.0,
            hard: 95.0,
            action: "block".into(),
        })?;
    }
    store.insert_quota(&QuotaSnapshot {
        provider: "codex".into(),
        ts_ms: QUOTA_NOW - 60_000,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 99.0,
            resets_at_s: QUOTA_NOW / 1_000 + 3_600,
        }],
    })?;
    store.insert_quota(&QuotaSnapshot {
        provider: "codex@wsl".into(),
        ts_ms: QUOTA_NOW - 60_000,
        windows: vec![QuotaWindow {
            window_minutes: 10080,
            used_percent: 20.0,
            resets_at_s: QUOTA_NOW / 1_000 + 3_600,
        }],
    })?;
    let mut cfg = Config::builtin();
    cfg.accounts.insert(
        "wsl".into(),
        toml::from_str("env = 'wsl'\ndistro = 'Ubuntu-D'\ntools = ['agy', 'codex']").unwrap(),
    );
    cfg.templates.insert(
        "wsl-codex".into(),
        agmag::config::TemplateCfg {
            provider: Some("codex".into()),
            account: Some("wsl".into()),
        },
    );
    cfg.templates.insert(
        "win-codex".into(),
        agmag::config::TemplateCfg {
            provider: Some("codex".into()),
            account: Some("win".into()),
        },
    );
    cfg.policy.disabled_quota_providers = vec!["codex".into()];
    assert!(policy::spawn_blocked_by_provider(&store, &cfg, "win-codex", QUOTA_NOW)?.is_some());
    assert!(policy::spawn_blocked_by_provider(&store, &cfg, "wsl-codex", QUOTA_NOW)?.is_none());
    Ok(())
}
