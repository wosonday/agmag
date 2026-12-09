use agmag::branches::*;

fn kv(k: &str, v: &str) -> (String, String) {
    (k.to_string(), v.to_string())
}

#[test]
fn read_entry_strips_inline_comment_but_keeps_hash_in_value() {
    let t = "### tap-hoa/low-stock\n- head: 9f8e7d6c5b4a      # SHA cuối\n- summary: sửa issue #12\n- tier: vừa\n";
    let f = read_entry(t, "tap-hoa/low-stock").unwrap().unwrap();
    assert_eq!(
        f,
        vec![
            kv("head", "9f8e7d6c5b4a"),
            kv("summary", "sửa issue #12"),
            kv("tier", "vừa")
        ]
    );
}

#[test]
fn read_entry_missing_returns_none() {
    assert!(read_entry("# Sổ\n", "a/x").unwrap().is_none());
}

#[test]
fn upsert_replaces_existing_and_appends_new_keys_inside_block_only() {
    let t = "# Sổ\n\n### a/x\n- status: wip\n\n### b/y\n- status: wip\n";
    let (out, created) =
        upsert_entry(t, "a/x", &[kv("status", "blocked"), kv("summary", "chờ")]).unwrap();
    assert!(!created);
    assert_eq!(
        out,
        "# Sổ\n\n### a/x\n- status: blocked\n- summary: chờ\n\n### b/y\n- status: wip\n"
    );
}

#[test]
fn upsert_drops_old_comment_on_replaced_line() {
    let t = "### a/x\n- head: abc # cũ\n";
    let (out, _) = upsert_entry(t, "a/x", &[kv("head", "def")]).unwrap();
    assert_eq!(out, "### a/x\n- head: def\n");
}

#[test]
fn upsert_new_entry_appends_with_one_blank_line() {
    let (out, created) = upsert_entry("# Sổ\n", "a/x", &[kv("status", "wip")]).unwrap();
    assert!(created);
    assert_eq!(out, "# Sổ\n\n### a/x\n- status: wip\n");
}

#[test]
fn upsert_new_entry_when_text_lacks_trailing_newline_or_has_blank_lines() {
    let (out, _) = upsert_entry("# Sổ", "a/x", &[kv("status", "wip")]).unwrap();
    assert_eq!(out, "# Sổ\n\n### a/x\n- status: wip\n");
    let (out, _) = upsert_entry("# Sổ\n\n\n", "a/x", &[kv("status", "wip")]).unwrap();
    assert_eq!(out, "# Sổ\n\n### a/x\n- status: wip\n");
}

#[test]
fn upsert_into_empty_heading_inserts_after_heading() {
    let (out, _) = upsert_entry("### a/x\n\n### b/y\n", "a/x", &[kv("status", "wip")]).unwrap();
    assert_eq!(out, "### a/x\n- status: wip\n\n### b/y\n");
}

#[test]
fn upsert_preserves_crlf() {
    let (out, _) = upsert_entry(
        "### a/x\r\n- status: wip\r\n",
        "a/x",
        &[kv("status", "ready")],
    )
    .unwrap();
    assert_eq!(out, "### a/x\r\n- status: ready\r\n");
}

#[test]
fn duplicate_heading_is_an_error() {
    let t = "### a/x\n- status: wip\n\n### a/x\n- status: wip\n";
    let e = upsert_entry(t, "a/x", &[kv("status", "ready")]).unwrap_err();
    assert!(e.to_string().contains("nhiều lần"));
    assert!(read_entry(t, "a/x").is_err());
}

#[test]
fn validation_rejects_bad_input() {
    assert!(validate_entry("a/b/c").is_err());
    assert!(validate_entry("A/x").is_err());
    assert!(validate_entry("a/x").is_ok());
    assert!(validate_entry("ax").is_err());
    assert!(validate_entry("a/").is_err());
    assert!(validate_fields(&[kv("status", "done")]).is_err());
    assert!(validate_fields(&[kv("status", "wip")]).is_ok());
    assert!(validate_fields(&[kv("owner", "x")]).is_err());
    assert!(validate_fields(&[kv("summary", "a\nb")]).is_err());
    assert!(validate_fields(&[kv("summary", "  ")]).is_err());
    assert!(validate_fields(&[kv("summary", "a"), kv("summary", "b")]).is_err());
}

#[test]
fn validate_fields_rejects_value_that_would_be_cut_as_comment() {
    let e = validate_fields(&[kv("summary", "a # b")]).unwrap_err();
    assert!(e.to_string().contains("summary"));
    assert!(validate_fields(&[kv("summary", "a\t# b")]).is_err());
    assert!(validate_fields(&[kv("summary", "issue #12")]).is_ok());
}

#[test]
fn validate_fields_rejects_value_that_reads_back_empty() {
    assert!(validate_fields(&[kv("summary", "# x")]).is_err());
    assert!(validate_fields(&[kv("summary", "  # x")]).is_err());
    assert!(validate_fields(&[kv("summary", "#")]).is_err());
    assert!(validate_fields(&[kv("summary", "#12")]).is_ok());
}

#[test]
fn update_missing_file_errors_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    let e = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("status", "wip")], None),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("không thấy"), "{e}");
    assert!(!file.exists());
    assert!(!dir.path().join(".agents").exists());
}

#[test]
fn upsert_duplicate_update_keys_last_wins() {
    let t = "### a/x\n- status: wip\n";
    let (out, _) = upsert_entry(t, "a/x", &[kv("lane", "1"), kv("lane", "2")]).unwrap();
    assert_eq!(out, "### a/x\n- status: wip\n- lane: 2\n");
    let (out, _) =
        upsert_entry(t, "a/x", &[kv("status", "ready"), kv("status", "blocked")]).unwrap();
    assert_eq!(out, "### a/x\n- status: blocked\n");
}

#[test]
fn crlf_file_keeps_crlf_on_insert_and_create() {
    let t = "# So\r\n\r\n### a/x\r\n- status: wip\r\n";
    let (out, created) = upsert_entry(t, "a/x", &[kv("lane", "1")]).unwrap();
    assert!(!created);
    assert_eq!(out, "# So\r\n\r\n### a/x\r\n- status: wip\r\n- lane: 1\r\n");
    let (out, created) = upsert_entry(t, "b/y", &[kv("status", "wip")]).unwrap();
    assert!(created);
    assert_eq!(
        out,
        "# So\r\n\r\n### a/x\r\n- status: wip\r\n\r\n### b/y\r\n- status: wip\r\n"
    );
    assert!(!out.replace("\r\n", "").contains('\n'));
}

// ---- Task 2: khóa, ghi nguyên tử, update ----

use agmag::config::Config;
use agmag::git::Git;
use agmag::store::{Store, TerminalRow};
use agmag::workflow::receipt::LaneReceipt;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct FakeGit {
    receipt_ancestor: bool,
    head: String,
    clean: bool,
    /// Nội dung tệp review ở HEAD (None = HEAD không chứa tệp).
    review_text: Option<String>,
    /// Tệp ngoài `.agents/` đổi từ commit đã review tới HEAD.
    changed: Vec<String>,
}

impl Git for FakeGit {
    fn is_ancestor(&self, _: &str, _: &str, _: &str) -> anyhow::Result<bool> {
        Ok(self.receipt_ancestor)
    }
    fn head(&self, _: &str) -> anyhow::Result<String> {
        Ok(self.head.clone())
    }
    fn is_clean(&self, _: &str) -> anyhow::Result<bool> {
        Ok(self.clean)
    }
    fn touched_since(&self, _: &str, _: &str, _: &str) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
    fn file_at_head(&self, _: &str, path: &str) -> anyhow::Result<Option<String>> {
        Ok(self.review_text.clone().filter(|_| path == REVIEW_PATH))
    }
    fn changed_outside_agents(&self, _: &str, _: &str) -> anyhow::Result<Vec<String>> {
        Ok(self.changed.clone())
    }
}

const REVIEW_PATH: &str = ".agents/reviews/x-1.md";
/// Review đã chạy trên commit `aaaa11112222`; sau đó chỉ commit tệp review (HEAD deadbeef…).
const REVIEW: &str = ".agents/reviews/x-1.md@aaaa11112222";

fn fake(clean: bool) -> FakeGit {
    FakeGit {
        receipt_ancestor: true,
        head: "deadbeef0000ffff".into(),
        clean,
        review_text: Some("verdict: PASS\n- Đối tượng: HEAD `aaaa11112222`\n".into()),
        changed: vec![],
    }
}

fn req(file: &Path, entry: &str, fields: &[(&str, &str)], wt: Option<&str>) -> BranchUpdate {
    BranchUpdate {
        file: file.to_path_buf(),
        entry: entry.into(),
        fields: fields.iter().map(|(k, v)| kv(k, v)).collect(),
        worktree: wt.map(String::from),
    }
}

const T: Duration = Duration::from_secs(5);

fn save_receipt(store: &Store, task: &str, head: &str) {
    store
        .save_audit_receipt(&agmag::workflow::receipt::AuditReceipt {
            task_id: task.into(),
            head_sha: head.into(),
            base_sha: "base".into(),
            config_hash: "cbf29ce484222325".into(),
            guard_ok: true,
            gate_exit: 0,
            finished_ms: 1,
        })
        .unwrap();
}

#[test]
fn ready_requires_store_receipt_even_when_verdict_check_is_disabled() {
    for (workflow, receipt_head, ancestor, changed, accepted) in [
        (false, None, true, false, true),
        (true, None, true, false, false),
        (true, Some("deadbeef0000ffff"), false, false, true),
        (true, Some("bbbb11112222"), true, false, true),
        (true, Some("bbbb11112222"), false, false, false),
        (true, Some("bbbb11112222"), true, true, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("BRANCHES.md");
        std::fs::write(&file, "# Branches\n").unwrap();
        let store = Store::open_in_memory().unwrap();
        if workflow {
            store
                .insert_task_run(&agmag::store::TaskRun {
                    task_id: "x".into(),
                    repo_cwd: "/a".into(), // Exercise the default branch-entry lookup too.
                    ..Default::default()
                })
                .unwrap();
        }
        if let Some(head) = receipt_head {
            save_receipt(&store, "x", head);
        }
        // A worker-writable export cannot stand in for the store receipt.
        std::fs::create_dir_all(dir.path().join(".agents/.runtime/audit")).unwrap();
        std::fs::write(
            dir.path().join(".agents/.runtime/audit/x.json"),
            r#"{"head_sha":"deadbeef0000ffff","guard_ok":true,"gate_exit":0}"#,
        )
        .unwrap();
        let git = FakeGit {
            receipt_ancestor: ancestor,
            changed: if changed {
                vec!["src/lib.rs".into()]
            } else {
                vec![]
            },
            ..fake(true)
        };
        let mut cfg = Config::builtin();
        cfg.branches.require_verdict = false;
        let result = agmag::branches::update(
            &cfg,
            &store,
            &git,
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        );
        if accepted {
            result.unwrap();
        } else {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("gate"), "{error}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Branches\n");
        }
    }
}

fn update(
    store: &Store,
    git: &dyn Git,
    caller_terminal: Option<&str>,
    req: &BranchUpdate,
    timeout: Duration,
    now_ms: i64,
) -> anyhow::Result<UpdateOutcome> {
    agmag::branches::update(
        &Config::builtin(),
        store,
        git,
        caller_terminal,
        req,
        timeout,
        now_ms,
    )
}

#[test]
fn ready_requires_successful_gate_and_requires_guard_only_when_enabled() {
    for (guard_enabled, guard_ok, gate_exit, accepted) in [
        (true, false, 0, false),
        (false, false, 0, true),
        (true, true, 1, false),
        (false, true, 1, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("BRANCHES.md");
        std::fs::write(&file, "# Branches\n").unwrap();
        let store = Store::open_in_memory().unwrap();
        store
            .insert_task_run(&agmag::store::TaskRun {
                task_id: "x".into(),
                branch_entry: Some("a/x".into()),
                ..Default::default()
            })
            .unwrap();
        save_receipt(&store, "x", "deadbeef0000ffff");
        let mut receipt = store.audit_receipt("x").unwrap().unwrap();
        receipt.guard_ok = guard_ok;
        receipt.gate_exit = gate_exit;
        store.save_audit_receipt(&receipt).unwrap();
        let mut cfg = Config::builtin();
        cfg.workflow.block_lint_bypass = guard_enabled;
        let result = agmag::branches::update(
            &cfg,
            &store,
            &fake(true),
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        );
        if accepted {
            result.unwrap();
        } else {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("gate"), "{error}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Branches\n");
        }
    }
}

fn require_lane_receipt() -> Config {
    let mut cfg = Config::builtin();
    cfg.branches.require_lane_receipt = true;
    cfg
}

fn lane_receipt(head: &str) -> LaneReceipt {
    LaneReceipt {
        entry: "a/x".into(),
        task_id: None,
        worktree: "/wt".into(),
        head_sha: head.into(),
        base_sha: "base".into(),
        gate_cmd: "cargo test".into(),
        config_hash: "cbf29ce484222325".into(),
        guard_ok: true,
        gate_exit: 0,
        finished_ms: 1,
    }
}

fn try_lane_ready(cfg: &Config, store: &Store, git: &FakeGit) -> anyhow::Result<UpdateOutcome> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: wip\n";
    std::fs::write(&file, before).unwrap();
    let result = agmag::branches::update(
        cfg,
        store,
        git,
        None,
        &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
        T,
        1,
    );
    if result.is_err() {
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }
    result
}

fn assert_lane_receipt_refused(result: anyhow::Result<UpdateOutcome>) {
    let error = result.unwrap_err().to_string();
    assert!(error.contains("lane receipt"), "{error}");
    assert!(error.contains("agm gate run --entry a/x"), "{error}");
}

#[test]
fn lane_receipt_required_blocks_ready_without_receipt() {
    let store = Store::open_in_memory().unwrap();
    let cfg = require_lane_receipt();
    assert_lane_receipt_refused(try_lane_ready(&cfg, &store, &fake(true)));

    let mut other = lane_receipt("deadbeef0000ffff");
    other.entry = "a/other".into();
    store.save_lane_receipt(&other).unwrap();
    assert_lane_receipt_refused(try_lane_ready(&cfg, &store, &fake(true)));
}

#[test]
fn lane_receipt_at_head_allows_ready() {
    let store = Store::open_in_memory().unwrap();
    let git = FakeGit {
        receipt_ancestor: false,
        ..fake(true)
    };
    store
        .save_lane_receipt(&lane_receipt("deadbeef0000ffff"))
        .unwrap();
    try_lane_ready(&require_lane_receipt(), &store, &git).unwrap();
}

#[test]
fn lane_receipt_covers_agents_only_commits() {
    let store = Store::open_in_memory().unwrap();
    store
        .save_lane_receipt(&lane_receipt("bbbb11112222"))
        .unwrap();
    try_lane_ready(&require_lane_receipt(), &store, &fake(true)).unwrap();
}

#[test]
fn stale_lane_receipt_blocks_ready() {
    let store = Store::open_in_memory().unwrap();
    store
        .save_lane_receipt(&lane_receipt("bbbb11112222"))
        .unwrap();
    for git in [
        FakeGit {
            changed: vec!["src/lib.rs".into()],
            ..fake(true)
        },
        FakeGit {
            receipt_ancestor: false,
            ..fake(true)
        },
    ] {
        assert_lane_receipt_refused(try_lane_ready(&require_lane_receipt(), &store, &git));
    }
}

#[test]
fn failing_lane_receipt_blocks_ready() {
    let store = Store::open_in_memory().unwrap();
    let receipt = LaneReceipt {
        gate_exit: 1,
        ..lane_receipt("deadbeef0000ffff")
    };
    store.save_lane_receipt(&receipt).unwrap();
    assert_lane_receipt_refused(try_lane_ready(&require_lane_receipt(), &store, &fake(true)));
}

#[test]
fn lane_receipt_requires_guard_only_when_enabled() {
    let store = Store::open_in_memory().unwrap();
    let receipt = LaneReceipt {
        guard_ok: false,
        ..lane_receipt("deadbeef0000ffff")
    };
    store.save_lane_receipt(&receipt).unwrap();
    let mut cfg = require_lane_receipt();
    assert_lane_receipt_refused(try_lane_ready(&cfg, &store, &fake(true)));
    cfg.workflow.block_lint_bypass = false;
    try_lane_ready(&cfg, &store, &fake(true)).unwrap();
}

#[test]
fn workflow_rule_wins_over_lane_receipt() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x".into(),
            branch_entry: Some("a/x".into()),
            ..Default::default()
        })
        .unwrap();
    let cfg = require_lane_receipt();
    let git = FakeGit {
        receipt_ancestor: false,
        ..fake(true)
    };
    save_receipt(&store, "x", "deadbeef0000ffff");
    try_lane_ready(&cfg, &store, &git).unwrap();

    save_receipt(&store, "x", "bbbb11112222");
    store
        .save_lane_receipt(&lane_receipt("deadbeef0000ffff"))
        .unwrap();
    let error = try_lane_ready(&cfg, &store, &git).unwrap_err().to_string();
    assert!(error.contains("audit receipt"), "{error}");
}

#[test]
fn cancelled_workflow_does_not_exempt_lane_receipt() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x".into(),
            branch_entry: Some("a/x".into()),
            state: "cancelled".into(),
            ..Default::default()
        })
        .unwrap();
    save_receipt(&store, "x", "deadbeef0000ffff");
    let cfg = require_lane_receipt();
    assert_lane_receipt_refused(try_lane_ready(&cfg, &store, &fake(true)));
    store
        .save_lane_receipt(&lane_receipt("deadbeef0000ffff"))
        .unwrap();
    try_lane_ready(&cfg, &store, &fake(true)).unwrap();
}

#[test]
fn lane_receipt_not_required_by_default() {
    let store = Store::open_in_memory().unwrap();
    try_lane_ready(&Config::builtin(), &store, &fake(true)).unwrap();
}

#[test]
fn disabling_verdict_keeps_old_review_checks_but_skips_new_checks() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x".into(),
            branch_entry: Some("a/x".into()),
            review_ref: Some(".agents/reviews/other-1.md@aaaa11112222".into()),
            ..Default::default()
        })
        .unwrap();
    let mut cfg = Config::builtin();
    cfg.branches.require_verdict = false;
    save_receipt(&store, "x", "deadbeef0000ffff");
    for (text, changed, accepted) in [
        ("sha: aaaa11112222", vec![], true),
        ("verdict: FAIL\nsha: aaaa11112222", vec![], true),
        (
            "verdict: PASS\nsha: aaaa11112222\n- Blocker\nclass: unknown",
            vec![],
            true,
        ),
        ("verdict: PASS\nsha: bbbb11112222", vec![], false),
        (
            "verdict: PASS\nsha: aaaa11112222",
            vec!["src/lib.rs".into()],
            false,
        ),
    ] {
        std::fs::write(&file, "# Branches\n").unwrap();
        let g = FakeGit {
            review_text: Some(text.into()),
            changed,
            ..fake(true)
        };
        let result = agmag::branches::update(
            &cfg,
            &store,
            &g,
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        );
        assert_eq!(result.is_ok(), accepted, "{text}: {result:?}");
    }
}

#[test]
fn update_writes_entry_and_logs_action() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(
        &file,
        "# Branches
",
    )
    .unwrap();
    let store = Store::open_in_memory().unwrap();
    let out = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("status", "wip")], None),
        T,
        1,
    )
    .unwrap();
    assert!(out.created);
    assert_eq!(out.fields, vec![kv("status", "wip")]);
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("### a/x\n- status: wip")
    );
    assert!(acquire_lock(&lock_path(&file), Duration::ZERO).is_ok());
    assert_eq!(
        get(&file, "a/x").unwrap().unwrap(),
        vec![kv("status", "wip")]
    );
}

#[test]
fn update_rejects_wrong_file_name_and_logs_failure() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("OTHER.md");
    let store = Store::open_in_memory().unwrap();
    let e = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("status", "wip")], None),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("BRANCHES.md"));
    assert!(!file.exists());
}

#[test]
fn ready_requires_head_worktree_clean_and_matching_sha() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: wip\n";
    std::fs::write(&file, before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let wt = Some("/wt");
    let bad: Vec<(BranchUpdate, FakeGit)> = vec![
        (
            req(&file, "a/x", &[("status", "ready"), ("head", "abc")], wt),
            fake(true),
        ),
        (
            req(
                &file,
                "a/x",
                &[("status", "ready"), ("head", "deadbeef0000")],
                None,
            ),
            fake(true),
        ),
        (
            req(
                &file,
                "a/x",
                &[("status", "ready"), ("head", "deadbeef0000")],
                wt,
            ),
            fake(false),
        ),
        (
            req(
                &file,
                "a/x",
                &[("status", "ready"), ("head", "cafebabe0000")],
                wt,
            ),
            fake(true),
        ),
        (req(&file, "a/x", &[("status", "ready")], wt), fake(true)),
    ];
    for (r, g) in &bad {
        assert!(update(&store, g, None, r, T, 1).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(acquire_lock(&lock_path(&file), Duration::ZERO).is_ok());
    }
    let ok = req(
        &file,
        "a/x",
        &[
            ("status", "ready"),
            ("head", "deadbeef0000"),
            ("review", REVIEW),
        ],
        wt,
    );
    update(&store, &fake(true), None, &ok, T, 1).unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- status: ready")
    );
}

#[test]
fn worker_terminal_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    store
        .upsert_terminal(&TerminalRow {
            address: "t9".into(),
            role: Some("worker".into()),
            ..Default::default()
        })
        .unwrap();
    let e = update(
        &store,
        &fake(true),
        Some("t9"),
        &req(&file, "a/x", &[("status", "wip")], None),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("thợ"));
    assert!(!file.exists());
}

#[test]
fn lock_times_out_while_held_and_acquires_after_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let holder = acquire_lock(&path, T).unwrap();
    let error = acquire_lock(&path, Duration::from_millis(300)).unwrap_err();
    assert!(error.to_string().contains("đang bị khóa"), "{error}");
    drop(holder);
    acquire_lock(&path, Duration::from_secs(2)).unwrap();
}

#[test]
fn old_lock_mtime_never_lets_a_second_writer_in() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/holder\n- status: wip\n";
    std::fs::write(&file, before).unwrap();
    let path = lock_path(&file);
    let holder = acquire_lock(&path, T).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(7200))
        .unwrap();
    let timeout = Duration::from_millis(300);
    assert!(
        acquire_lock(&path, timeout)
            .unwrap_err()
            .to_string()
            .contains("đang bị khóa")
    );
    let store = Store::open_in_memory().unwrap();
    let error = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/writer", &[("status", "wip")], None),
        timeout,
        1,
    )
    .unwrap_err();
    assert!(error.to_string().contains("đang bị khóa"), "{error}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    drop(holder);
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/writer", &[("status", "wip")], None),
        timeout,
        2,
    )
    .unwrap();
}

#[test]
fn same_process_threads_exclude_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder_path = path.clone();
    let holder = std::thread::spawn(move || {
        let lock = acquire_lock(&holder_path, T).unwrap();
        held_tx.send(()).unwrap();
        release_rx.recv_timeout(T).unwrap();
        drop(lock);
    });
    held_rx.recv_timeout(T).unwrap();
    let waiter = std::thread::spawn(move || {
        let error = acquire_lock(&path, Duration::from_millis(300)).unwrap_err();
        assert!(error.to_string().contains("đang bị khóa"), "{error}");
        release_tx.send(()).unwrap();
        acquire_lock(&path, Duration::from_secs(2)).unwrap();
    });
    waiter.join().unwrap();
    holder.join().unwrap();
}

#[test]
fn killed_child_releases_lock_immediately() {
    use std::io::BufRead;
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lock_child_helper", "--nocapture"])
        .env("AGM_LOCK_CHILD", &path)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            if line.unwrap().contains("LOCKED") {
                tx.send(()).unwrap();
                break;
            }
        }
    });
    let ready = rx.recv_timeout(T);
    let blocked = ready.is_ok() && acquire_lock(&path, Duration::ZERO).is_err();
    child.kill().unwrap();
    child.wait().unwrap();
    reader.join().unwrap();
    ready.unwrap();
    assert!(blocked);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(7200))
        .unwrap();
    let start = std::time::Instant::now();
    acquire_lock(&path, Duration::from_secs(2)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn lock_child_helper() {
    use std::io::Write;
    let Some(path) = std::env::var_os("AGM_LOCK_CHILD") else {
        return;
    };
    let _lock = acquire_lock(Path::new(&path), T).unwrap();
    println!("LOCKED");
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn lock_file_survives_release_and_is_reused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let path = lock_path(&file);
    assert_eq!(
        path,
        dir.path().join(".agents/.runtime/locks/branches.lock")
    );
    assert_eq!(
        lock_path(Path::new("BRANCHES.md")),
        Path::new(".").join(".agents/.runtime/locks/branches.lock")
    );
    drop(acquire_lock(&path, T).unwrap());
    assert!(path.is_file());
    std::fs::write(&path, "keep these bytes").unwrap();
    let lock = acquire_lock(&path, Duration::ZERO).unwrap();
    drop(lock);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep these bytes");
    assert!(path.is_file());
}

#[test]
fn legacy_lock_dir_is_ignored_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "# Branches\n").unwrap();
    let legacy = dir.path().join(".agents/.runtime/locks/branches");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("owner"), "old token").unwrap();
    let store = Store::open_in_memory().unwrap();
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("status", "wip")], None),
        T,
        1,
    )
    .unwrap();
    assert!(get(&file, "a/x").unwrap().is_some());
    assert_eq!(
        std::fs::read_to_string(legacy.join("owner")).unwrap(),
        "old token"
    );
}

#[test]
fn missing_lock_dir_is_recreated_while_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let holder = acquire_lock(&path, T).unwrap();
    let (waiting_tx, waiting_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    let waiter_path = path.clone();
    let waiter = std::thread::spawn(move || {
        let calls = std::cell::Cell::new(0);
        acquire_lock_with(&waiter_path, Duration::from_secs(3), &|p| {
            if calls.replace(calls.get() + 1) == 0 {
                waiting_tx.send(()).unwrap();
                resume_rx.recv_timeout(T).unwrap();
            }
            std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(p)
        })
        .unwrap()
    });
    waiting_rx.recv_timeout(T).unwrap();
    drop(holder);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    resume_tx.send(()).unwrap();
    drop(waiter.join().unwrap());
    assert!(path.is_file());
}

#[test]
fn lock_path_that_is_a_directory_fails_fast() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    std::fs::create_dir_all(&path).unwrap();
    let start = std::time::Instant::now();
    let error = acquire_lock(&path, T).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
}

#[test]
fn open_contention_is_retried_then_acquires() {
    for kind in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::NotFound,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = lock_path(&dir.path().join("BRANCHES.md"));
        let calls = std::cell::Cell::new(0);
        let _lock = acquire_lock_with(&path, T, &|p| {
            if calls.replace(calls.get() + 1) == 0 {
                return Err(std::io::Error::new(kind, "transient open error"));
            }
            std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(p)
        })
        .unwrap();
        assert_eq!(calls.get(), 2);
    }
}

#[test]
fn open_contention_times_out_with_path_and_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let error = acquire_lock_with(&path, Duration::ZERO, &|_| {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "open denied",
        ))
    })
    .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("đang bị khóa") && message.contains("open denied"),
        "{message}"
    );
    assert!(message.contains(&path.display().to_string()), "{message}");
}

#[test]
fn other_open_errors_fail_without_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let calls = std::cell::Cell::new(0);
    let start = std::time::Instant::now();
    let error = acquire_lock_with(&path, T, &|_| {
        calls.set(calls.get() + 1);
        Err(std::io::Error::other("broken opener"))
    })
    .unwrap_err();
    assert_eq!(calls.get(), 1);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
}

#[cfg(windows)]
#[test]
fn held_lock_file_cannot_be_deleted_or_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    let lock = acquire_lock(&path, T).unwrap();
    assert!(std::fs::remove_file(&path).is_err());
    let moved = path.with_extension("moved");
    assert!(std::fs::rename(&path, &moved).is_err());
    drop(lock);
    std::fs::rename(&path, &moved).unwrap();
    std::fs::remove_file(&moved).unwrap();
}

#[cfg(unix)]
#[test]
fn stale_inode_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = lock_path(&dir.path().join("BRANCHES.md"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let open = |p: &Path| {
        std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(p)
    };
    let old = std::cell::RefCell::new(Some(open(&path).unwrap()));
    std::fs::remove_file(&path).unwrap();
    drop(open(&path).unwrap());
    let calls = std::cell::Cell::new(0);
    let lock = acquire_lock_with(&path, T, &|p| {
        calls.set(calls.get() + 1);
        match old.borrow_mut().take() {
            Some(file) => Ok(file),
            None => open(p),
        }
    })
    .unwrap();
    assert!(calls.get() >= 2);
    assert!(
        acquire_lock(&path, Duration::from_millis(300))
            .unwrap_err()
            .to_string()
            .contains("đang bị khóa")
    );
    drop(lock);
    calls.set(0);
    let _lock = acquire_lock_with(&path, T, &|p| {
        calls.set(calls.get() + 1);
        open(p)
    })
    .unwrap();
    assert_eq!(calls.get(), 1);
}

#[test]
fn concurrent_updates_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(
        &file,
        "# Branches
",
    )
    .unwrap();
    let db = dir.path().join("agm.db");
    // mỗi thread một Store riêng, nhưng mở tuần tự: khởi tạo schema đồng thời là chuyện của store, không phải của khóa nhánh
    let stores: Vec<Store> = (0..8).map(|_| Store::open(&db).unwrap()).collect();
    let handles: Vec<_> = stores
        .into_iter()
        .enumerate()
        .map(|(i, store)| {
            let i = i as i64;
            let file = file.clone();
            std::thread::spawn(move || {
                update(
                    &store,
                    &fake(true),
                    None,
                    &req(&file, &format!("l/s{i}"), &[("status", "wip")], None),
                    Duration::from_secs(20),
                    i,
                )
                .unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    for i in 0..8 {
        assert!(
            read_entry(&text, &format!("l/s{i}")).unwrap().is_some(),
            "thiếu s{i}"
        );
    }
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty());
}

// ---- Follow-up A: khóa và git, ghi tệp, BOM ----

struct LockSpyGit {
    file: PathBuf,
    head: String,
}

impl Git for LockSpyGit {
    fn file_at_head(&self, _: &str, path: &str) -> anyhow::Result<Option<String>> {
        assert!(
            acquire_lock(&lock_path(&self.file), Duration::ZERO).is_ok(),
            "git file_at_head chạy khi đang giữ khóa"
        );
        Ok((path == REVIEW_PATH).then(|| "verdict: PASS\nHEAD aaaa11112222".to_string()))
    }
    fn changed_outside_agents(&self, _: &str, _: &str) -> anyhow::Result<Vec<String>> {
        assert!(
            acquire_lock(&lock_path(&self.file), Duration::ZERO).is_ok(),
            "git changed_outside_agents chạy khi đang giữ khóa"
        );
        Ok(vec![])
    }
    fn head(&self, _: &str) -> anyhow::Result<String> {
        assert!(
            acquire_lock(&lock_path(&self.file), Duration::ZERO).is_ok(),
            "git head chạy khi đang giữ khóa"
        );
        Ok(self.head.clone())
    }
    fn is_clean(&self, _: &str) -> anyhow::Result<bool> {
        assert!(
            acquire_lock(&lock_path(&self.file), Duration::ZERO).is_ok(),
            "git is_clean chạy khi đang giữ khóa"
        );
        Ok(true)
    }
    fn touched_since(&self, _: &str, _: &str, _: &str) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
}

struct FailGit;

impl Git for FailGit {
    fn head(&self, _: &str) -> anyhow::Result<String> {
        anyhow::bail!("git hỏng")
    }
    fn is_clean(&self, _: &str) -> anyhow::Result<bool> {
        anyhow::bail!("git hỏng")
    }
    fn touched_since(&self, _: &str, _: &str, _: &str) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
}

#[test]
fn git_calls_happen_outside_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "### a/x\n- status: wip\n").unwrap();
    let store = Store::open_in_memory().unwrap();
    let git = LockSpyGit {
        file: file.clone(),
        head: "deadbeef0000ffff".into(),
    };
    update(
        &store,
        &git,
        None,
        &req(
            &file,
            "a/x",
            &[
                ("status", "ready"),
                ("head", "deadbeef0000"),
                ("review", REVIEW),
            ],
            Some("/wt"),
        ),
        T,
        1,
    )
    .unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- status: ready")
    );
}

#[test]
fn git_error_before_lock_writes_nothing_and_leaves_no_lock() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: wip\n";
    std::fs::write(&file, before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let e = update(
        &store,
        &FailGit,
        None,
        &req(
            &file,
            "a/x",
            &[("status", "ready"), ("head", "deadbeef0000")],
            Some("/wt"),
        ),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("git hỏng"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    assert!(!dir.path().join(".agents").exists());
}

#[test]
fn head_change_on_ready_entry_runs_the_guard() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: ready\n- head: cafebabe0000\n- review: .agents/reviews/x-1.md@aaaa11112222\n";
    std::fs::write(&file, before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let e = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("head", "deadbeef0000")], None),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("worktree"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    // worktree bẩn cũng bị chặn
    assert!(
        update(
            &store,
            &fake(false),
            None,
            &req(&file, "a/x", &[("head", "deadbeef0000")], Some("/wt")),
            T,
            1
        )
        .is_err()
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("head", "deadbeef0000")], Some("/wt")),
        T,
        1,
    )
    .unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- head: deadbeef0000")
    );
}

#[test]
fn head_change_on_non_ready_entry_needs_no_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "### a/x\n- status: wip\n").unwrap();
    let store = Store::open_in_memory().unwrap();
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("head", "abc")], None),
        T,
        1,
    )
    .unwrap();
}

fn tmp_leftovers(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .count()
}

#[test]
fn write_atomic_tmp_names_are_unique_per_call() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "before").unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let names = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let file = file.clone();
            let barrier = barrier.clone();
            let names = names.clone();
            std::thread::spawn(move || {
                let text = format!("writer {i}");
                let first = std::cell::Cell::new(true);
                write_atomic_with(&file, &text, &|from, to| {
                    if first.replace(false) {
                        names.lock().unwrap().insert(from.to_path_buf());
                        // All temp files must coexist before any rename can remove one.
                        barrier.wait();
                    }
                    std::fs::rename(from, to)
                })
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap().unwrap();
    }
    assert_eq!(names.lock().unwrap().len(), 8);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!((0..8).any(|i| text == format!("writer {i}")), "{text}");
    assert_eq!(tmp_leftovers(dir.path()), 0);
}

#[test]
fn write_retries_permission_denied_then_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "cũ").unwrap();
    let calls = std::cell::Cell::new(0);
    write_atomic_with(&file, "mới", &|a, b| {
        calls.set(calls.get() + 1);
        if calls.get() <= 2 {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        std::fs::rename(a, b)
    })
    .unwrap();
    assert_eq!(calls.get(), 3);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mới");
    assert_eq!(tmp_leftovers(dir.path()), 0);
}

#[test]
fn write_gives_up_with_path_and_removes_tmp() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "cũ").unwrap();
    let e = write_atomic_with(&file, "mới", &|_, _| {
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    })
    .unwrap_err();
    assert!(e.to_string().contains("BRANCHES.md"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "cũ");
    assert_eq!(tmp_leftovers(dir.path()), 0);
}

#[test]
fn write_tmp_failure_names_tmp_path() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("không-có-thư-mục").join("BRANCHES.md");
    let e = write_atomic_with(&file, "x", &|a, b| std::fs::rename(a, b)).unwrap_err();
    assert!(e.to_string().contains("tệp tạm"), "{e}");
    assert!(e.to_string().contains(".tmp-"), "{e}");
}

#[test]
fn bom_is_ignored_for_matching_and_preserved_in_output() {
    let t = "\u{feff}### a/x\n- status: wip\n";
    assert_eq!(
        read_entry(t, "a/x").unwrap().unwrap(),
        vec![kv("status", "wip")]
    );
    let (out, created) = upsert_entry(t, "a/x", &[kv("status", "blocked")]).unwrap();
    assert!(!created);
    assert_eq!(out, "\u{feff}### a/x\n- status: blocked\n");
    let (out, created) = upsert_entry("\u{feff}# Sổ\n", "a/x", &[kv("status", "wip")]).unwrap();
    assert!(created);
    assert_eq!(out, "\u{feff}# Sổ\n\n### a/x\n- status: wip\n");
}

#[test]
fn heading_with_trailing_comment_matches_entry() {
    let t = "### a/x   # chú thích\n- status: wip\n\n### a/xy\n- status: ready\n";
    assert_eq!(
        read_entry(t, "a/x").unwrap().unwrap(),
        vec![kv("status", "wip")]
    );
    let (out, created) = upsert_entry(t, "a/x", &[kv("status", "blocked")]).unwrap();
    assert!(!created);
    assert!(out.starts_with("### a/x   # chú thích\n- status: blocked\n"));
}

#[test]
fn write_retries_sharing_and_lock_violations() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "cũ").unwrap();
    let calls = std::cell::Cell::new(0);
    write_atomic_with(&file, "mới", &|a, b| {
        calls.set(calls.get() + 1);
        match calls.get() {
            1 => Err(std::io::Error::from_raw_os_error(32)),
            2 => Err(std::io::Error::from_raw_os_error(33)),
            _ => std::fs::rename(a, b),
        }
    })
    .unwrap();
    assert_eq!(calls.get(), 3);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mới");
    assert_eq!(tmp_leftovers(dir.path()), 0);
}

#[test]
fn ready_without_head_update_checks_head_from_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: wip\n- head: deadbeef0000\n- review: .agents/reviews/x-1.md@aaaa11112222\n";
    std::fs::write(&file, before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let r = req(&file, "a/x", &[("status", "ready")], Some("/wt"));
    let other = FakeGit {
        head: "cafebabe0000ffff".into(),
        ..fake(true)
    };
    assert!(update(&store, &other, None, &r, T, 1).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    update(&store, &fake(true), None, &r, T, 1).unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- status: ready")
    );
}

// ---- Guard ready đòi bằng chứng review ----

fn ready_with(review: Option<&str>) -> Vec<(&str, &str)> {
    let mut f = vec![("status", "ready"), ("head", "deadbeef0000")];
    if let Some(r) = review {
        f.push(("review", r));
    }
    f
}

#[test]
fn ready_rejects_non_pass_or_missing_verdict_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    for verdict in [
        "verdict: FAIL",
        "**Verdict:** **FAIL**",
        "verdict: CHƯA ĐẠT",
        "verdict: CONFLICT",
        "no verdict",
        "verdict: PASSING",
        "verdict: FAIL\nverdict: PASS",
    ] {
        std::fs::write(&file, "# Branches\n").unwrap();
        let g = FakeGit {
            review_text: Some(format!("{verdict}\nsha: aaaa11112222\n")),
            ..fake(true)
        };
        let error = update(
            &store,
            &g,
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains(REVIEW_PATH),
            "{verdict}: {error}"
        );
        assert!(error.to_string().contains("verdict: PASS"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Branches\n");
    }
}

#[test]
fn ready_accepts_pass_verdict_grammar_and_non_blocker_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    for verdict in [
        "verdict: PASS",
        "verdict: ĐẠT",
        "**Verdict:** PASS",
        "**Verdict:** **PASS**",
        "kết luận: ĐẠT",
        "  - **VeRdIcT**: **pAsS**",
        "* verdict: đạt",
        "verdict: PASS\nverdict: FAIL",
    ] {
        std::fs::write(&file, "# Branches\n").unwrap();
        let g = FakeGit {
            review_text: Some(format!(
                "{verdict}\nsha: aaaa11112222\n## Blockers: none\n- Blockerless\nclass: `security`\n"
            )),
            ..fake(true)
        };
        update(
            &store,
            &g,
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        )
        .unwrap_or_else(|error| panic!("{verdict}: {error}"));
    }
}

#[test]
fn ready_rejects_pass_with_blocker_or_unknown_class() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    for finding in [
        "- Blocker: data loss\nclass: security",
        "* **Blocker**: data loss",
        "1. [Blocker] data loss",
        "2. Blocker: data loss",
        "## Blocker: data loss",
        "###### BLOCKER",
        "class: unknown",
        "- **Class:** `unknown`",
        "class: spec_extra",
        "class: spec/foo",
    ] {
        std::fs::write(&file, "# Branches\n").unwrap();
        let g = FakeGit {
            review_text: Some(format!("verdict: PASS\nsha: aaaa11112222\n{finding}\n")),
            ..fake(true)
        };
        let error = update(
            &store,
            &g,
            None,
            &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
            T,
            1,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains(REVIEW_PATH),
            "{finding}: {error}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Branches\n");
    }
}

#[test]
fn ready_requires_workflow_pass_review_reference_to_match() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    let mut run = agmag::store::TaskRun {
        task_id: "x".into(),
        branch_entry: Some("a/x".into()),
        review_ref: Some(".agents/reviews/other-1.md@aaaa11112222".into()),
        ..Default::default()
    };
    store.insert_task_run(&run).unwrap();
    save_receipt(&store, "x", "deadbeef0000ffff");
    for reference in [
        ".agents/reviews/other-1.md@aaaa11112222",
        ".agents/reviews/x-1.md@bbbb11112222",
        REVIEW,
    ] {
        run.review_ref = Some(reference.into());
        assert!(store.cas_task_run(&run, &run.state).unwrap());
        std::fs::write(&file, "# Branches\n").unwrap();
        let result = update(
            &store,
            &fake(true),
            None,
            &req(
                &file,
                "a/x",
                &ready_with(Some(&format!("{REVIEW} reviewer note"))),
                Some("/wt"),
            ),
            T,
            1,
        );
        if reference == REVIEW {
            result.unwrap();
        } else {
            let error = result.unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("review khác bản ghi PASS của workflow"),
                "{error}"
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Branches\n");
        }
    }
}

#[test]
fn ready_requires_committed_review_of_the_same_code() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = "### a/x\n- status: wip\n";
    std::fs::write(&file, before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let wt = Some("/wt");
    let not_committed = FakeGit {
        review_text: None,
        ..fake(true)
    };
    let other_sha = FakeGit {
        review_text: Some("HEAD `bbbb2222` ĐẠT".into()),
        ..fake(true)
    };
    let code_after_review = FakeGit {
        changed: vec!["src/lib.rs".into()],
        ..fake(true)
    };
    let cases: Vec<(Option<&str>, FakeGit, &str)> = vec![
        (None, fake(true), "review"),
        (Some("opencode, 0 blocker"), fake(true), "@"),
        (Some(".agents/reviews/x-1.md@abc"), fake(true), "SHA"),
        (
            Some("src/x-1.md@aaaa11112222"),
            fake(true),
            ".agents/reviews/",
        ),
        (
            Some(".agents/reviews/../../x.md@aaaa11112222"),
            fake(true),
            ".agents/reviews/",
        ),
        (Some(REVIEW), not_committed, "chưa commit"),
        (Some(REVIEW), other_sha, "aaaa111"),
        (Some(REVIEW), code_after_review, "src/lib.rs"),
    ];
    for (review, g, want) in &cases {
        let e = update(
            &store,
            g,
            None,
            &req(&file, "a/x", &ready_with(*review), wt),
            T,
            1,
        )
        .unwrap_err();
        assert!(e.to_string().contains(want), "{review:?}: {e}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(acquire_lock(&lock_path(&file), Duration::ZERO).is_ok());
    }
    // Có ghi chú sau bằng chứng vẫn hợp lệ.
    let noted = format!("{REVIEW} opencode-go/deepseek-v4-pro, 0 blocker");
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &ready_with(Some(&noted)), wt),
        T,
        1,
    )
    .unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- status: ready")
    );
}

#[test]
fn ready_uses_review_already_recorded_in_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(
        &file,
        format!("### a/x\n- status: wip\n- review: {REVIEW}\n"),
    )
    .unwrap();
    let store = Store::open_in_memory().unwrap();
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &ready_with(None), Some("/wt")),
        T,
        1,
    )
    .unwrap();
}

#[test]
fn changing_review_on_a_ready_entry_runs_the_guard() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let before = format!("### a/x\n- status: ready\n- head: deadbeef0000\n- review: {REVIEW}\n");
    std::fs::write(&file, &before).unwrap();
    let store = Store::open_in_memory().unwrap();
    let e = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("review", "đã review miệng")], Some("/wt")),
        T,
        1,
    )
    .unwrap_err();
    assert!(e.to_string().contains("@"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn review_on_non_ready_entry_is_free_text() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "### a/x\n- status: wip\n").unwrap();
    let store = Store::open_in_memory().unwrap();
    update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &[("review", "đang chờ reviewer")], None),
        T,
        1,
    )
    .unwrap();
}

// ---- Guard ready: cross-check workflow-run PASS

#[test]
fn ready_ignores_cancelled_workflow_run_for_review_cross_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x".into(),
            branch_entry: Some("a/x".into()),
            review_ref: Some(".agents/reviews/other-1.md@aaaa11112222".into()),
            state: "cancelled".into(),
            ..Default::default()
        })
        .unwrap();
    std::fs::write(&file, "# Branches\n").unwrap();
    let result = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
        T,
        1,
    );
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn ready_uses_latest_workflow_run_for_review_cross_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x-old".into(),
            branch_entry: Some("a/x".into()),
            review_ref: Some(".agents/reviews/old-1.md@aaaa11112222".into()),
            state: "reviewing".into(),
            created_ms: 100,
            ..Default::default()
        })
        .unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x-new".into(),
            branch_entry: Some("a/x".into()),
            review_ref: Some(REVIEW.into()),
            state: "reviewing".into(),
            created_ms: 200,
            ..Default::default()
        })
        .unwrap();
    save_receipt(&store, "x-new", "deadbeef0000ffff");
    std::fs::write(&file, "# Branches\n").unwrap();
    let result = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
        T,
        1,
    );
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn ready_uses_latest_runs_receipt_without_falling_back_to_older_review() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "# Branches\n").unwrap();
    let store = Store::open_in_memory().unwrap();
    for (task_id, created_ms, state, review_ref) in [
        ("a-new", 200, "reviewing", None),
        (
            "z-old",
            100,
            "reviewing",
            Some(".agents/reviews/old-1.md@aaaa11112222"),
        ),
        ("cancelled", 300, "cancelled", None),
    ] {
        store
            .insert_task_run(&agmag::store::TaskRun {
                task_id: task_id.into(),
                branch_entry: Some("a/x".into()),
                created_ms,
                state: state.into(),
                review_ref: review_ref.map(String::from),
                ..Default::default()
            })
            .unwrap();
    }
    let request = req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt"));
    let git = fake(true);
    save_receipt(&store, "z-old", "deadbeef0000ffff");
    let error = update(&store, &git, None, &request, T, 1)
        .unwrap_err()
        .to_string();
    assert!(error.contains("a-new") && error.contains("gate"), "{error}");
    save_receipt(&store, "a-new", "deadbeef0000ffff");
    update(&store, &git, None, &request, T, 2).unwrap();
}

#[test]
fn ready_rejects_when_latest_workflow_run_mismatches_review() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    let store = Store::open_in_memory().unwrap();
    store
        .insert_task_run(&agmag::store::TaskRun {
            task_id: "x".into(),
            branch_entry: Some("a/x".into()),
            review_ref: Some(".agents/reviews/other-1.md@aaaa11112222".into()),
            state: "reviewing".into(),
            created_ms: 200,
            ..Default::default()
        })
        .unwrap();
    save_receipt(&store, "x", "deadbeef0000ffff");
    std::fs::write(&file, "# Branches\n").unwrap();
    let error = update(
        &store,
        &fake(true),
        None,
        &req(&file, "a/x", &ready_with(Some(REVIEW)), Some("/wt")),
        T,
        1,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("review khác bản ghi PASS của workflow"),
        "{error}"
    );
}
