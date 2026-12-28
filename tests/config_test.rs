use agmag::config::{Billing, Config, Price, WorkflowCfg, context_pct, cost_usd};
use agmag::model::{Source, Usage};

#[test]
fn embedded_catalogs_are_available_without_a_user_config() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = Config::load(&dir.path().join("providers.toml"))?;
    assert!(!cfg.providers.is_empty());
    assert!(!agmag::config::builtin_prices().is_empty());
    Ok(())
}

#[test]
fn branches_require_verdict_defaults_true_and_can_be_disabled() {
    assert!(Config::builtin().branches.require_verdict);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for text in ["", "[branches]\n"] {
        std::fs::write(&path, text).unwrap();
        assert!(Config::load(&path).unwrap().branches.require_verdict);
    }
    std::fs::write(&path, "[branches]\nrequire_verdict = false\n").unwrap();
    assert!(!Config::load(&path).unwrap().branches.require_verdict);
    std::fs::write(&path, "[branches]\nunknown = true\n").unwrap();
    assert!(Config::load(&path).is_err());
}

#[test]
fn require_lane_receipt_defaults_false() {
    assert!(!Config::builtin().branches.require_lane_receipt);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for text in ["", "[branches]\nrequire_verdict = false\n"] {
        std::fs::write(&path, text).unwrap();
        assert!(!Config::load(&path).unwrap().branches.require_lane_receipt);
    }
    std::fs::write(&path, "[branches]\nrequire_lane_receipt = true\n").unwrap();
    assert!(Config::load(&path).unwrap().branches.require_lane_receipt);
}

#[test]
fn tui_messages_max_age_defaults_to_72() {
    assert_eq!(Config::builtin().tui.messages_max_age_h, 72);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[tui]\nmessages_max_age_h = 0\n").unwrap();
    assert_eq!(Config::load(&path).unwrap().tui.messages_max_age_h, 0);

    std::fs::write(&path, "[tui]\nbogus = 1\n").unwrap();
    assert!(Config::load(&path).is_err());
}

#[test]
fn default_has_subscriptions() {
    let cfg = Config::builtin();
    assert_eq!(
        cfg.billing_for_model("gpt-6.1-sol"),
        Some(Billing::Subscription)
    );
    assert_eq!(
        cfg.billing_for_model("claude-opus-5-5"),
        Some(Billing::Subscription)
    );
    assert_eq!(cfg.providers["agy"].billing, Billing::Subscription);
    assert_eq!(cfg.providers["openrouter"].billing, Billing::Api);
    assert_eq!(cfg.providers["ollama"].billing, Billing::Api);
    for model in cfg.models.values() {
        assert!(model.price.is_none());
    }
    // Chỉ gpt-6.1-sol có cửa sổ mặc định (giá trị Codex tự báo); Claude chờ hook statusline.
    assert_eq!(cfg.model("claude-opus-5-5").unwrap().context_window, None);
}

#[test]
fn alias_resolves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(
        &path,
        r#"
[providers.claude]
billing = "subscription"
[models."claude-opus-5-5"]
provider = "claude"
[aliases]
opus = "claude-opus-5-5"
"#,
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.model("opus").unwrap().provider, "claude");
    assert!(std::ptr::eq(
        cfg.model("opus").unwrap(),
        cfg.model("claude-opus-5-5").unwrap()
    ));
    assert_eq!(cfg.billing_for_model("opus"), Some(Billing::Subscription));
}

#[test]
fn unknown_model_has_no_price() {
    let cfg = Config::builtin();
    assert!(cfg.model("nope").is_none());
    assert_eq!(cfg.billing_for_model("nope"), None);
}

#[test]
fn bad_toml_is_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for text in ["billing = 3", "[providers.codex]\nbilling = 3", "[broken"] {
        std::fs::write(&path, text).unwrap();
        assert!(Config::load(&path).is_err(), "accepted {text:?}");
    }
}

#[test]
fn missing_file_uses_builtin() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config::load(&dir.path().join("missing.toml")).unwrap();
    assert_eq!(
        cfg.billing_for_model("gpt-6.1-sol"),
        Some(Billing::Subscription)
    );
}

#[test]
fn read_error_is_not_hidden() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Config::load(dir.path()).is_err());
}

#[test]
fn user_config_loads_context_and_prices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(
        &path,
        r#"
[providers.openrouter]
billing = "api"
[models.custom]
provider = "openrouter"
context_window = 100000
[models.custom.price]
input = 3.0
cache_read = 0.3
cache_write = 3.75
output = 15.0
"#,
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    let model = cfg.model("custom").unwrap();
    assert_eq!(model.context_window, Some(100000));
    let price = model.price.as_ref().unwrap();
    assert_eq!(
        (
            price.input,
            price.cache_read,
            price.cache_write,
            price.output
        ),
        (3.0, 0.3, 3.75, 15.0)
    );
    assert_eq!(cfg.billing_for_model("custom"), Some(Billing::Api));
    assert!(cfg.model("gpt-6.1-sol").is_none());
}

#[test]
fn alias_takes_precedence() {
    let mut cfg = Config::builtin();
    cfg.aliases
        .insert("gpt-6.1-sol".into(), "claude-opus-5-5".into());
    assert_eq!(cfg.model("gpt-6.1-sol").unwrap().provider, "claude");
}

#[test]
fn source_provider_names() {
    assert_eq!(Config::provider_for_source(Source::Codex), "codex");
    assert_eq!(Config::provider_for_source(Source::Claude), "claude");
}

#[test]
fn context_pct_cases() {
    assert_eq!(context_pct(116029, Some(475000)), Some(24.4));
    assert_eq!(context_pct(5, None), None);
    assert_eq!(context_pct(5, Some(0)), None);
    assert_eq!(context_pct(0, Some(100)), Some(0.0));
    assert_eq!(context_pct(125, Some(100)), Some(125.0));
}

// Chờ người dùng: Learn by Doing — triển khai cost_usd; test này được phép FAIL.
#[test]
fn cost_basic() {
    let input_only = Usage {
        input_uncached: 1_000_000,
        cache_read: 0,
        cache_write: 0,
        output: 0,
        reasoning: 0,
    };
    let input_price = Price {
        input: 3.0,
        cache_read: 0.0,
        cache_write: 0.0,
        output: 0.0,
    };
    assert_eq!(cost_usd(&input_only, &input_price), 3.0);

    let cached_output = Usage {
        input_uncached: 0,
        cache_read: 1_000_000,
        cache_write: 0,
        output: 1_000_000,
        reasoning: 500_000,
    };
    let price = Price {
        input: 3.0,
        cache_read: 0.3,
        cache_write: 3.75,
        output: 15.0,
    };
    assert_eq!(cost_usd(&cached_output, &price), 15.3);
}

#[test]
fn spawn_wait_max_min_zero_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nspawn_wait_max_min = 0\n").unwrap();
    let err = Config::load(&path).unwrap_err();
    assert!(
        format!("{err:#}").contains("spawn_wait_max_min must be >= 1"),
        "{err:#}"
    );
}

#[test]
fn spawn_wait_max_min_defaults_and_accepts_one() {
    assert_eq!(Config::builtin().policy.spawn_wait_max_min, 30);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for text in ["", "[policy]\nmax_workers = 2\n"] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(Config::load(&path).unwrap().policy.spawn_wait_max_min, 30);
    }
    std::fs::write(&path, "[policy]\nspawn_wait_max_min = 1\n").unwrap();
    assert_eq!(Config::load(&path).unwrap().policy.spawn_wait_max_min, 1);
}

#[test]
fn provider_wait_max_min_defaults_to_0() {
    assert_eq!(Config::builtin().policy.provider_wait_max_min, 0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    assert_eq!(Config::load(&path).unwrap().policy.provider_wait_max_min, 0);
}

#[test]
fn provider_wait_max_min_parses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for value in [0, 1] {
        std::fs::write(
            &path,
            format!("[policy]\nprovider_wait_max_min = {value}\n"),
        )
        .unwrap();
        assert_eq!(
            Config::load(&path).unwrap().policy.provider_wait_max_min,
            value
        );
    }
}

#[test]
fn block_on_stale_quota_defaults_false_and_parses_true() {
    assert!(!Config::builtin().policy.block_on_stale_quota);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for text in ["", "[policy]\nmax_workers = 2\n"] {
        std::fs::write(&path, text).unwrap();
        assert!(!Config::load(&path).unwrap().policy.block_on_stale_quota);
    }
    std::fs::write(&path, "[policy]\nblock_on_stale_quota = true\n").unwrap();
    assert!(Config::load(&path).unwrap().policy.block_on_stale_quota);
}

#[test]
fn policy_defaults() {
    let p = Config::builtin().policy;
    assert_eq!(
        (
            p.max_workers,
            p.ctx_warn,
            p.ctx_rotate,
            p.handoff_timeout_min
        ),
        (3, 50.0, 70.0, 10)
    );
    assert_eq!(p.manager, None);
}

/// `[policy].quota_stale_min` (ngưỡng dữ liệu hạn mức cũ) và `[policy].codex_quota_poll_min`
/// phải đọc được từ config và có giá trị mặc định khi thiếu.
#[test]
fn quota_stale_policy_parses() {
    let cfg: Config = toml::from_str(
        r#"
[policy]
quota_stale_min = 90
codex_quota_poll_min = 5
"#,
    )
    .unwrap();
    assert_eq!(cfg.policy.quota_stale_min, 90);
    assert_eq!(cfg.policy.codex_quota_poll_min, 5);

    let d = Config::builtin().policy;
    assert_eq!(d.quota_stale_min, 60, "default stale threshold (60 phút)");
    assert_eq!(d.codex_quota_poll_min, 15, "default codex poll (15 phút)");
}

#[test]
fn quota_retire_days_defaults_to_14() {
    assert_eq!(Config::builtin().policy.quota_retire_days, 14);
    let cfg: Config = toml::from_str("[policy]\nquota_stale_min = 90\n").unwrap();
    assert_eq!(cfg.policy.quota_retire_days, 14);
}

#[test]
fn quota_retire_days_parses() {
    let cfg: Config = toml::from_str("[policy]\nquota_retire_days = 0\n").unwrap();
    assert_eq!(cfg.policy.quota_retire_days, 0);
}

#[test]
fn gpt_sol_has_window() {
    assert_eq!(
        Config::builtin()
            .model("gpt-6.1-sol")
            .unwrap()
            .context_window,
        Some(475000)
    );
}

/// OpenCode keys are `providerID/id`: the bare id's entry is reused; an exact `provider/id` entry wins.
#[test]
fn opencode_provider_keys_resolve_models() {
    let cfg: Config = toml::from_str(
        r#"
[providers.codex]
billing = "subscription"
[providers.openrouter]
billing = "api"
[models."gpt-6.1-sol"]
provider = "codex"
context_window = 475000
[models."openrouter/gpt-6.1-sol"]
provider = "openrouter"
context_window = 200000
"#,
    )
    .unwrap();
    assert_eq!(
        cfg.model("openai/gpt-6.1-sol").unwrap().context_window,
        Some(475000)
    );
    assert_eq!(
        cfg.model("openrouter/gpt-6.1-sol").unwrap().context_window,
        Some(200000)
    );
    assert!(cfg.model("opencode-go/deepseek-v4-pro").is_none());
    assert_eq!(
        agmag::config::split_provider("nvidia-kimi/moonshotai/kimi-k3.1-pro"),
        Some(("nvidia-kimi", "moonshotai/kimi-k3.1-pro"))
    );
    assert_eq!(agmag::config::split_provider("gpt-6.1-sol"), None);
    assert_eq!(agmag::config::split_provider("/x"), None);
}

/// Future OpenCode models need no [models] entry: the provider prefix alone decides billing.
#[test]
fn undeclared_opencode_model_billed_by_provider_prefix() {
    let cfg = Config::builtin();
    // Declared model wins over the prefix (ChatGPT login through OpenCode = Codex subscription).
    assert_eq!(
        cfg.billing_for_model("openai/gpt-6.1-sol"),
        Some(Billing::Subscription)
    );
    assert_eq!(
        cfg.billing_for_model("opencode-go/deepseek-v4-pro"),
        Some(Billing::Subscription)
    );
    assert_eq!(
        cfg.billing_for_model("opencode-go/some-model-from-2027"),
        Some(Billing::Subscription)
    );
    assert_eq!(
        cfg.billing_for_model("openrouter/qwen/qwen4-max"),
        Some(Billing::Api)
    );
    // Unknown provider (e.g. NVIDIA, fees unverified) stays unknown rather than guessed.
    assert_eq!(
        cfg.billing_for_model("nvidia-kimi/moonshotai/kimi-k3.1-pro"),
        None
    );
    assert_eq!(cfg.billing_for_model("nope"), None);
}

/// Claude Code/Codex có ngưỡng riêng (mặc định 40/50); thợ OpenCode giữ `ctx_warn`/`ctx_rotate` chung.
#[test]
fn interactive_ctx_thresholds_default_and_parse() {
    let p = Config::builtin().policy;
    assert_eq!(
        (p.interactive_ctx_warn, p.interactive_ctx_rotate),
        (40.0, 50.0)
    );
    assert_eq!(p.ctx_thresholds(Some("claude-code")), (40.0, 50.0));
    assert_eq!(p.ctx_thresholds(Some("codex")), (40.0, 50.0));
    assert_eq!(p.ctx_thresholds(Some("opencode")), (50.0, 70.0));
    assert_eq!(p.ctx_thresholds(None), (50.0, 70.0));

    let cfg: Config = toml::from_str(
        "[policy]\nctx_warn = 60\nctx_rotate = 80\ninteractive_ctx_warn = 35\ninteractive_ctx_rotate = 45\n",
    )
    .unwrap();
    assert_eq!(cfg.policy.ctx_thresholds(Some("codex")), (35.0, 45.0));
    assert_eq!(cfg.policy.ctx_thresholds(Some("opencode")), (60.0, 80.0));
}

/// providers.toml cũ chỉ có `ctx_warn`/`ctx_rotate` vẫn nạp được và giữ mặc định 40/50 cho Claude/Codex.
#[test]
fn old_policy_without_interactive_keys_keeps_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(
        &path,
        "[policy]\nmax_workers = 2\nctx_warn = 50\nctx_rotate = 70\n",
    )
    .unwrap();
    let p = Config::load(&path).unwrap().policy;
    assert_eq!(p.ctx_thresholds(Some("claude-code")), (40.0, 50.0));
    assert_eq!(p.ctx_thresholds(Some("opencode")), (50.0, 70.0));
}

#[test]
fn delegated_actions_reject_empty_and_hard_prohibited_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for (entry, needle) in [
        ("", "empty"),
        ("  ", "empty"),
        ("push", "push"),
        (" merge ", "merge"),
        ("PUSH", "push"),
        ("Push", "push"),
        (" push\\n", "push"),
        ("grant_extension", "grant_extension"),
    ] {
        std::fs::write(
            &path,
            format!("[policy]\ndelegated_actions = [\"{entry}\"]\n"),
        )
        .unwrap();
        let err = Config::load(&path).expect_err(entry);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [policy]"), "{entry:?}: {msg}");
        assert!(msg.contains(needle), "{entry:?}: {msg}");
    }
    std::fs::write(
        &path,
        "[policy]\ndelegated_actions = [\"continue_review\", \"spawn_worker\"]\n",
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.policy.delegated_actions.len(), 2);
}

/// Ngưỡng phải hữu hạn, trong (0, 100] và warn ≤ rotate; nếu không daemon sẽ tạo rồi hủy vòng xoay mỗi tick.
#[test]
fn invalid_ctx_thresholds_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for policy in [
        "interactive_ctx_rotate = 35",
        "ctx_warn = 80",
        "interactive_ctx_warn = -1",
        "interactive_ctx_warn = 0",
        "ctx_rotate = 101",
        "interactive_ctx_rotate = nan",
        "ctx_warn = inf",
    ] {
        std::fs::write(&path, format!("[policy]\n{policy}\n")).unwrap();
        let err = Config::load(&path).expect_err(policy);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [policy]"), "{policy}: {msg}");
        assert!(
            msg.contains("must be a number in (0, 100]") || msg.contains("must not exceed"),
            "{policy}: {msg}"
        );
    }
    for policy in [
        "interactive_ctx_warn = 30\ninteractive_ctx_rotate = 35",
        "interactive_ctx_warn = 50\ninteractive_ctx_rotate = 50",
        "ctx_warn = 100\nctx_rotate = 100",
    ] {
        std::fs::write(&path, format!("[policy]\n{policy}\n")).unwrap();
        assert!(Config::load(&path).is_ok(), "{policy}");
    }
}

/// Old providers.toml files have no [workflow] section: the defaults must keep loading them.
#[test]
fn workflow_defaults_when_section_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.workflow, WorkflowCfg::default());
    let w = &cfg.workflow;
    assert_eq!(w.fast_template, "worker-fast");
    assert_eq!(w.mid_template, "worker-mid");
    assert_eq!(w.strong_template, "worker-strong");
    assert_eq!(w.reviewer_template, "reviewer");
    assert_eq!(w.docs_template, "");
    assert_eq!(w.default_gate, "");
    assert!(w.block_lint_bypass);
    assert!(!w.require_commit_prefix);
    assert!(w.retire_workers);
    assert_eq!(w.max_review_rounds, 2);
    assert_eq!(w.stage_timeout_min, 120);
    assert_eq!(w.gate_timeout_min, 30);
    assert_eq!(w.worktree_root, "");
}

#[test]
fn workflow_gate_allow_defaults_for_builtin_and_old_config() {
    assert!(WorkflowCfg::default().gate_allow.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[workflow]\ndefault_gate = 'echo old'\n").unwrap();
    let workflow = Config::load(&path).unwrap().workflow;
    assert!(workflow.gate_allow.is_empty());
    assert_eq!(workflow.default_gate, "echo old");
}

#[test]
fn max_brief_skills_defaults_to_3() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[workflow]\nmax_brief_skills = 3\n").unwrap();
    let explicit = Config::load(&path).unwrap().workflow;
    assert_eq!(explicit.max_brief_skills, 3);
    assert_eq!(Config::builtin().workflow, explicit);
    for text in ["", "[workflow]\n"] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(Config::load(&path).unwrap().workflow, explicit);
    }
}

#[test]
fn max_brief_skills_zero_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[workflow]\nmax_brief_skills = 0\n").unwrap();
    let err = Config::load(&path).unwrap_err();
    assert!(
        format!("{err:#}").contains("max_brief_skills must be >= 1"),
        "{err:#}"
    );
    std::fs::write(&path, "[workflow]\nmax_brief_skills = 1\n").unwrap();
    assert_eq!(Config::load(&path).unwrap().workflow.max_brief_skills, 1);
}

#[test]
fn workflow_parses_commit_prefix_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[workflow]\nrequire_commit_prefix = true\n").unwrap();
    assert!(Config::load(&path).unwrap().workflow.require_commit_prefix);
}

#[test]
fn workflow_phase4_defaults() {
    for w in [WorkflowCfg::default(), Config::builtin().workflow] {
        assert_eq!(w.gate_shell, "");
        assert!(w.regate_after_docs);
        assert!(!w.update_branches);
        assert_eq!(w.auto_resume, "off");
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    let w = Config::load(&path).unwrap().workflow;
    assert_eq!(w.gate_shell, "");
    assert!(w.regate_after_docs);
    assert!(!w.update_branches);
    assert_eq!(w.auto_resume, "off");
}

#[test]
fn workflow_phase4_values_validate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(
        &path,
        "[policy]\nmax_workers = 2\n[workflow]\ngate_shell = \"PWSH\"\nauto_resume = \"answered\"\n",
    )
    .unwrap();
    let w = Config::load(&path).unwrap().workflow;
    assert_eq!(w.gate_shell, "PWSH");
    assert_eq!(w.auto_resume, "answered");
    for (entry, needle) in [
        ("gate_shell = \"fish\"", "gate_shell"),
        ("auto_resume = \"maybe\"", "auto_resume"),
    ] {
        std::fs::write(
            &path,
            format!("[policy]\nmax_workers = 2\n[workflow]\n{entry}\n"),
        )
        .unwrap();
        let err = Config::load(&path).expect_err(entry);
        let msg = format!("{err:#}");
        assert!(msg.contains(needle), "{entry}: {msg}");
    }
}

#[test]
fn workflow_section_parses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    let root = dir.path().join("wt");
    std::fs::write(
        &path,
        format!(
            "[workflow]\nfast_template = \"f1\"\nmid_template = \"m2\"\nstrong_template = \"s3\"\nreviewer_template = \"r4\"\ndocs_template = \"d5\"\ndefault_gate = \"git --version\"\nblock_lint_bypass = false\nretire_workers = false\nmax_review_rounds = 7\nstage_timeout_min = 45\ngate_timeout_min = 9\nworktree_root = '{}'\n",
            root.display()
        ),
    )
    .unwrap();
    let w = Config::load(&path).unwrap().workflow;
    assert_eq!(w.fast_template, "f1");
    assert_eq!(w.mid_template, "m2");
    assert_eq!(w.strong_template, "s3");
    assert_eq!(w.reviewer_template, "r4");
    assert_eq!(w.docs_template, "d5");
    assert_eq!(w.default_gate, "git --version");
    assert!(!w.block_lint_bypass);
    assert!(!w.retire_workers);
    assert_eq!(w.max_review_rounds, 7);
    assert_eq!(w.stage_timeout_min, 45);
    assert_eq!(w.gate_timeout_min, 9);
    assert_eq!(w.worktree_root, root.to_string_lossy());
}

#[test]
fn workflow_unknown_key_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[workflow]\nbogus = 1\n").unwrap();
    assert!(Config::load(&path).is_err());
}

#[test]
fn workflow_invalid_values_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for entry in [
        "fast_template = \"\"",
        "mid_template = \"a b\"",
        "max_review_rounds = 0",
        "stage_timeout_min = 0",
        "gate_timeout_min = 0",
        "worktree_root = \"relative/dir\"",
    ] {
        std::fs::write(
            &path,
            format!("[policy]\nmax_workers = 2\n[workflow]\n{entry}\n"),
        )
        .unwrap();
        let err = Config::load(&path).expect_err(entry);
        let msg = format!("{err:#}");
        assert!(msg.contains("[workflow]"), "{entry}: {msg}");
    }
}

#[test]
fn builtin_config_has_default_workflow() {
    assert_eq!(Config::builtin().workflow, WorkflowCfg::default());
}

#[test]
fn skills_and_templates_default_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.skills.paths.is_empty());
    assert!(cfg.templates.is_empty());

    let builtin = Config::builtin();
    assert!(builtin.skills.paths.is_empty());
    assert!(builtin.templates.is_empty());
}

#[test]
fn skills_builtin_defaults_true() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    assert!(Config::load(&path).unwrap().skills.builtin);
    assert!(Config::builtin().skills.builtin);

    std::fs::write(&path, "[skills]\nbuiltin = false\n").unwrap();
    assert!(!Config::load(&path).unwrap().skills.builtin);
}

#[test]
fn skills_and_templates_parse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(
        &path,
        r#"
[skills]
paths = ["D:/a", "/b"]
[templates."worker-mid"]
provider = "opencode-go"
"#,
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.skills.paths, vec!["D:/a", "/b"]);
    assert_eq!(cfg.templates.len(), 1);
    assert_eq!(
        cfg.templates["worker-mid"].provider.as_deref(),
        Some("opencode-go")
    );
}

#[test]
fn skills_unknown_key_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[skills]\nbogus = 1\n").unwrap();
    let err = Config::load(&path).expect_err("unknown [skills] key");
    assert!(format!("{err:#}").contains("bogus"), "{err:#}");
}

#[test]
fn template_unknown_key_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[templates.x]\nmodel = \"y\"\n").unwrap();
    let err = Config::load(&path).expect_err("unknown [templates] key");
    assert!(format!("{err:#}").contains("model"), "{err:#}");
}

#[test]
fn blank_values_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for (text, context) in [
        ("[skills]\npaths = [\" \"]\n", "Invalid [skills]"),
        ("[templates.x]\nprovider = \"a b\"\n", "Invalid [templates]"),
        ("[templates.x]\nprovider = \"\"\n", "Invalid [templates]"),
    ] {
        std::fs::write(&path, text).unwrap();
        let err = Config::load(&path).expect_err(text);
        let msg = format!("{err:#}");
        assert!(msg.contains(context), "{text}: {msg}");
    }
}

#[test]
fn spawn_health_policy_defaults() {
    let p = Config::builtin().policy;
    assert_eq!(p.spawn_max_ram_pct, Some(95.0));
    assert_eq!(p.spawn_warn_cpu_pct, Some(95.0));
    assert_eq!(p.spawn_cpu_samples, 5);
    assert_eq!(p.spawn_cpu_interval_ms, 1000);
    assert_eq!(p.spawn_min_free_disk_gb, None);
}

#[test]
fn spawn_health_policy_round_trip() {
    let cfg: Config = toml::from_str(
        r#"
[policy]
spawn_max_ram_pct = 90.5
spawn_warn_cpu_pct = 85.0
spawn_cpu_samples = 3
spawn_cpu_interval_ms = 1500
spawn_min_free_disk_gb = 12.5
"#,
    )
    .unwrap();
    let p = cfg.policy;
    assert_eq!(p.spawn_max_ram_pct, Some(90.5));
    assert_eq!(p.spawn_warn_cpu_pct, Some(85.0));
    assert_eq!(p.spawn_cpu_samples, 3);
    assert_eq!(p.spawn_cpu_interval_ms, 1500);
    assert_eq!(p.spawn_min_free_disk_gb, Some(12.5));
}

#[test]
fn old_policy_without_spawn_health_keys_keeps_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    let p = Config::load(&path).unwrap().policy;
    assert_eq!(p.spawn_max_ram_pct, Some(95.0));
    assert_eq!(p.spawn_warn_cpu_pct, Some(95.0));
    assert_eq!(p.spawn_cpu_samples, 5);
    assert_eq!(p.spawn_cpu_interval_ms, 1000);
    assert_eq!(p.spawn_min_free_disk_gb, None);
}

#[test]
fn invalid_spawn_health_thresholds_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for entry in [
        "spawn_max_ram_pct = 0",
        "spawn_max_ram_pct = 101",
        "spawn_max_ram_pct = nan",
        "spawn_warn_cpu_pct = -1",
        "spawn_warn_cpu_pct = inf",
        "spawn_min_free_disk_gb = -1",
        "spawn_min_free_disk_gb = nan",
    ] {
        std::fs::write(&path, format!("[policy]\n{entry}\n")).unwrap();
        let err = Config::load(&path).expect_err(entry);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [policy]"), "{entry}: {msg}");
        assert!(msg.contains("spawn_"), "{entry}: {msg}");
    }
}

#[test]
fn disabled_quota_providers_defaults_empty_and_checks_exact_match() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");

    // Missing key defaults to empty.
    std::fs::write(&path, "[policy]\nmax_workers = 2\n").unwrap();
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.policy.disabled_quota_providers.is_empty());
    assert!(!cfg.policy.quota_disabled("codex"));
    assert!(!cfg.policy.quota_disabled("codex@wsl"));
    assert!(!cfg.policy.quota_disabled("opencode-go"));

    // Explicit empty array.
    std::fs::write(&path, "[policy]\ndisabled_quota_providers = []\n").unwrap();
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.policy.disabled_quota_providers.is_empty());

    // Exact match: codex and codex@wsl are independent, no prefix/alias matching.
    std::fs::write(
        &path,
        r#"
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]

[policy]
disabled_quota_providers = ["codex@wsl", "opencode-go"]
"#,
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.policy.quota_disabled("codex@wsl"));
    assert!(cfg.policy.quota_disabled("opencode-go"));
    assert!(!cfg.policy.quota_disabled("codex"));
    assert!(!cfg.policy.quota_disabled("codex-wsl"));
    assert!(!cfg.policy.quota_disabled("opencode"));
    assert!(!cfg.policy.quota_disabled("agy-gemini@wsl"));

    // Disabling local codex does not disable codex@wsl.
    std::fs::write(
        &path,
        r#"
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]

[policy]
disabled_quota_providers = ["codex"]
"#,
    )
    .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.policy.quota_disabled("codex"));
    assert!(!cfg.policy.quota_disabled("codex@wsl"));
}

#[test]
fn disabled_quota_providers_rejects_invalid_entries_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    for (label, list) in [
        ("duplicate", r#"["codex", "codex"]"#),
        ("empty", r#"[""]"#),
        ("leading space", r#"[" codex"]"#),
        ("trailing space", r#"["codex "]"#),
        ("inner space", r#"["codex @wsl"]"#),
        ("hyphen alias", r#"["codex-wsl"]"#),
        ("non-canonical win", r#"["codex@win"]"#),
        ("opencode tool name", r#"["opencode"]"#),
        ("opencode-go on wsl", r#"["opencode-go@wsl"]"#),
        ("claude unsupported", r#"["claude"]"#),
        ("agy unsupported", r#"["agy-gemini"]"#),
        ("agy wsl unsupported", r#"["agy-gemini@wsl"]"#),
        ("bad account name", r#"["codex@BAD_NAME"]"#),
    ] {
        let content = format!(
            "[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\n\n[policy]\ndisabled_quota_providers = {list}\n"
        );
        std::fs::write(&path, &content).unwrap();
        let err = Config::load(&path).expect_err(label);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [policy]"), "{label}: {msg}");
    }
}

#[test]
fn set_quota_disabled_preserves_comments_crlf_and_creates_from_builtin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");

    // 1. Missing file uses embedded providers.default.toml as base.
    assert!(!path.exists());
    let changed = agmag::config::set_quota_disabled(&path, "opencode-go", true).unwrap();
    assert!(changed);
    assert!(path.exists());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[providers.codex]"), "must seed from default");
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.policy.disabled_quota_providers, vec!["opencode-go"]);

    // Repeating same command is a no-op (returns false).
    let before = std::fs::read(&path).unwrap();
    assert!(!agmag::config::set_quota_disabled(&path, "opencode-go", true).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // 2. Preserves comments, formatting, and CRLF line endings.
    let crlf_path = dir.path().join("crlf.toml");
    let crlf = concat!(
        "# top comment\r\n",
        "[accounts.wsl]\r\n",
        "env = \"wsl\"\r\n",
        "distro = \"Ubuntu-D\"\r\n",
        "tools = [\"agy\", \"codex\"] # keep comment\r\n",
        "\r\n",
        "[policy]\r\n",
        "# keep policy comment\r\n",
        "quota_retire_days = 8\r\n",
        "opencode_quota_poll_min = 0\r\n",
    );
    std::fs::write(&crlf_path, crlf).unwrap();
    assert!(agmag::config::set_quota_disabled(&crlf_path, "codex@wsl", true).unwrap());
    assert!(agmag::config::set_quota_disabled(&crlf_path, "opencode-go", true).unwrap());
    let edited = std::fs::read_to_string(&crlf_path).unwrap();
    assert!(edited.contains("# top comment\r\n"));
    assert!(edited.contains("# keep comment\r\n"));
    assert!(edited.contains("# keep policy comment\r\n"));
    assert!(edited.contains("quota_retire_days = 8\r\n"));
    assert!(edited.contains("opencode_quota_poll_min = 0\r\n"));
    assert!(
        !edited.replace("\r\n", "").contains('\n'),
        "CRLF must be preserved across edits:\n{edited:?}"
    );
    let cfg = Config::load(&crlf_path).unwrap();
    assert_eq!(
        cfg.policy.disabled_quota_providers,
        vec!["codex@wsl", "opencode-go"]
    );

    // Disable -> enable removes only the target entry.
    assert!(agmag::config::set_quota_disabled(&crlf_path, "codex@wsl", false).unwrap());
    let cfg = Config::load(&crlf_path).unwrap();
    assert_eq!(cfg.policy.disabled_quota_providers, vec!["opencode-go"]);
    assert!(!agmag::config::set_quota_disabled(&crlf_path, "codex@wsl", false).unwrap());
}

#[test]
fn set_quota_disabled_validates_accounts_allows_removing_stale_and_preserves_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");

    // Wrong account, tool name, whitespace, unsupported provider are rejected and file untouched.
    let base = "[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\ntools = [\"agy\", \"codex\"]\n\n[policy]\nquota_retire_days = 8\n";
    std::fs::write(&path, base).unwrap();
    for bad in [
        "codex@missing",
        "codex-wsl",
        "codex@win",
        "opencode",
        "opencode-go@wsl",
        "claude",
        "agy-gemini@wsl",
        " codex",
        "codex ",
        "",
    ] {
        assert!(
            agmag::config::set_quota_disabled(&path, bad, true).is_err(),
            "disable must reject {bad:?}"
        );
        assert!(
            agmag::config::set_quota_disabled(&path, bad, false).is_err(),
            "enable must reject {bad:?} when not saved"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), base);
    }

    // A declared account whose `tools` omits `codex` (e.g. `tools = ["agy"]`) still allows
    // disabling/enabling `codex@wsl` so historical quota rows can be hidden without `forget`.
    let no_codex = "[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\ntools = [\"agy\"]\n";
    std::fs::write(&path, no_codex).unwrap();
    assert!(agmag::config::set_quota_disabled(&path, "codex@wsl", true).unwrap());
    assert!(
        Config::load(&path)
            .unwrap()
            .policy
            .quota_disabled("codex@wsl")
    );
    assert!(agmag::config::set_quota_disabled(&path, "codex@wsl", false).unwrap());
    assert!(
        !Config::load(&path)
            .unwrap()
            .policy
            .quota_disabled("codex@wsl")
    );

    // Removing a previously saved entry works even after its account was removed,
    // and an old saved entry does not lock out editing other providers.
    let stale_saved = "[policy]\ndisabled_quota_providers = [\"codex@oldwsl\"]\n";
    std::fs::write(&path, stale_saved).unwrap();
    assert!(Config::load(&path).is_ok());
    assert!(agmag::config::set_quota_disabled(&path, "opencode-go", true).unwrap());
    let cfg = Config::load(&path).unwrap();
    assert_eq!(
        cfg.policy.disabled_quota_providers,
        vec!["codex@oldwsl", "opencode-go"]
    );
    assert!(agmag::config::set_quota_disabled(&path, "codex@oldwsl", false).unwrap());
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.policy.disabled_quota_providers, vec!["opencode-go"]);

    // Unknown key in existing file is rejected and file is preserved untouched.
    let unknown_key = "[policy]\nunknown_key = 1\n";
    std::fs::write(&path, unknown_key).unwrap();
    assert!(agmag::config::set_quota_disabled(&path, "opencode-go", true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), unknown_key);

    // Broken TOML in existing file is rejected and file is preserved untouched.
    let broken = "[policy\ndisabled_quota_providers = [\n";
    std::fs::write(&path, broken).unwrap();
    assert!(agmag::config::set_quota_disabled(&path, "opencode-go", true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
}

#[test]
fn set_quota_disabled_handles_concurrent_writers_and_external_modification() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    let init = "[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\ntools = [\"agy\", \"codex\"]\n\n[policy]\nquota_retire_days = 8\n";
    std::fs::write(&path, init).unwrap();

    // Two concurrent CLI writes must both succeed without losing either entry.
    let p1 = path.clone();
    let p2 = path.clone();
    let t1 =
        std::thread::spawn(move || agmag::config::set_quota_disabled(&p1, "opencode-go", true));
    let t2 = std::thread::spawn(move || agmag::config::set_quota_disabled(&p2, "codex@wsl", true));
    assert!(t1.join().unwrap().unwrap());
    assert!(t2.join().unwrap().unwrap());
    let cfg = Config::load(&path).unwrap();
    assert!(cfg.policy.quota_disabled("opencode-go"));
    assert!(cfg.policy.quota_disabled("codex@wsl"));

    // External modification between initial read and atomic replace must be refused.
    let ext_path = dir.path().join("external.toml");
    std::fs::write(&ext_path, init).unwrap();
    let external_content = format!("{init}# external editor saved this\n");
    let ext_clone = ext_path.clone();
    let ext_content_clone = external_content.clone();
    let err = agmag::config::set_quota_disabled_with_before_replace(
        &ext_path,
        "opencode-go",
        true,
        || {
            std::fs::write(&ext_clone, &ext_content_clone).unwrap();
        },
    )
    .expect_err("must refuse overwrite when file changed externally");
    assert!(
        format!("{err:#}").contains("changed") || format!("{err:#}").contains("concurrent"),
        "{err:#}"
    );
    assert_eq!(
        std::fs::read_to_string(&ext_path).unwrap(),
        external_content
    );
}

#[test]
fn quota_policy_reloader_hot_reloads_only_disabled_list_and_keeps_last_good_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");

    // Broken file on startup must fail.
    std::fs::write(&path, "[policy\nbroken").unwrap();
    assert!(agmag::config::QuotaPolicyReloader::load(path.clone()).is_err());

    // Valid startup.
    let v1 = "[policy]\nmax_workers = 2\ndisabled_quota_providers = [\"codex\"]\n";
    std::fs::write(&path, v1).unwrap();
    let mut reloader = agmag::config::QuotaPolicyReloader::load(path.clone()).unwrap();
    assert_eq!(reloader.config().policy.max_workers, 2);
    assert!(reloader.config().policy.quota_disabled("codex"));
    assert_eq!(reloader.parse_count(), 1);

    // Unchanged content does not re-parse.
    let mut warnings = Vec::new();
    assert!(!reloader.refresh_with(|w| warnings.push(w.to_string())));
    assert_eq!(reloader.parse_count(), 1);
    assert!(warnings.is_empty());

    // Same size AND same mtime (different bytes) MUST still be detected and re-parsed,
    // and ONLY disabled_quota_providers is hot-applied (max_workers stays 2).
    let v2 = "[policy]\nmax_workers = 9\ndisabled_quota_providers = [\"opencode-go\"]\n";
    // Pad v1/v2 with comment to force exact same byte length.
    let pad_a = "[policy]\nmax_workers = 2\ndisabled_quota_providers = [\"codex\"]       # a\n";
    let pad_b = "[policy]\nmax_workers = 9\ndisabled_quota_providers = [\"opencode-go\"] # b\n";
    assert_eq!(pad_a.len(), pad_b.len());
    std::fs::write(&path, pad_a).unwrap();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut reloader = agmag::config::QuotaPolicyReloader::load(path.clone()).unwrap();
    assert_eq!(reloader.parse_count(), 1);

    std::fs::write(&path, pad_b).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(mtime).unwrap();
    drop(file);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), pad_a.len() as u64);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), mtime);

    assert!(reloader.refresh_with(|w| warnings.push(w.to_string())));
    assert_eq!(reloader.parse_count(), 2);
    assert!(!reloader.config().policy.quota_disabled("codex"));
    assert!(reloader.config().policy.quota_disabled("opencode-go"));
    assert_eq!(
        reloader.config().policy.max_workers,
        2,
        "only disabled_quota_providers may be hot-applied"
    );
    assert!(warnings.is_empty());

    // Half-written / broken TOML keeps last good config and warns once.
    std::fs::write(
        &path,
        "[policy]\ndisabled_quota_providers = [\"opencode-go\"",
    )
    .unwrap();
    assert!(!reloader.refresh_with(|w| warnings.push(w.to_string())));
    assert!(reloader.config().policy.quota_disabled("opencode-go"));
    assert_eq!(warnings.len(), 1);
    // Next tick with same broken file does not warn again.
    assert!(!reloader.refresh_with(|w| warnings.push(w.to_string())));
    assert_eq!(warnings.len(), 1);

    // Fixing the file clears the error and applies the new list.
    std::fs::write(&path, "[policy]\ndisabled_quota_providers = []\n").unwrap();
    assert!(reloader.refresh_with(|w| warnings.push(w.to_string())));
    assert!(reloader.config().policy.disabled_quota_providers.is_empty());
    assert!(reloader.last_error().is_none());
    let _ = v2;
}
