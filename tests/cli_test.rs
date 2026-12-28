use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use tempfile::TempDir;

/// Dựng thư mục giả lập ~/.agmag, ~/.codex/sessions, ~/.claude/projects từ fixture mini.
fn sandbox(codex_model: Option<&str>) -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let codex_dir = tmp.path().join("codex/2026/11/18");
    let claude_dir = tmp.path().join("claude/proj");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::create_dir_all(&claude_dir).unwrap();
    fs::create_dir_all(tmp.path().join("home")).unwrap();
    fs::create_dir_all(tmp.path().join("agy")).unwrap();
    let mut codex = fs::read_to_string("tests/fixtures/codex/mini.jsonl").unwrap();
    if let Some(model) = codex_model {
        codex = codex.replace(r#""model":"gpt-6.1-sol""#, &format!(r#""model":"{model}""#));
    }
    fs::write(codex_dir.join("rollout-a.jsonl"), codex).unwrap();
    // Ghi lại nội dung thay vì fs::copy: trên Windows fs::copy giữ mtime cũ của
    // fixture, khiến phiên rơi khỏi cửa sổ quét SCAN_DAYS sau 7 ngày.
    fs::write(
        claude_dir.join("s-1.jsonl"),
        fs::read("tests/fixtures/claude/mini.jsonl").unwrap(),
    )
    .unwrap();
    tmp
}

fn agm(tmp: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(args)
        .env("AGM_HOME", tmp.join("home"))
        .env("AGM_CODEX_DIR", tmp.join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.join("claude"))
        .env("AGM_OPENCODE_DB", tmp.join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.join("agy"))
        .env_remove("AGM_RUN_ID")
        .output()
        .unwrap()
}

fn json(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn cli_ls_json() {
    let tmp = sandbox(None);
    let v = json(&agm(tmp.path(), &["ls", "--json", "--days", "36500"]));
    assert_eq!(v.as_array().unwrap().len(), 2);
}

#[test]
fn version_flag_reports_release_version() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["--version"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "agm 0.13.0");
}

#[test]
fn release_version_is_consistent_across_version_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let version = "0.13.0";
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        manifest.contains(&format!("version = \"{version}\"")),
        "Cargo.toml package version must be {version}"
    );
    let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let agmag = lock
        .split("[[package]]")
        .find(|entry| entry.contains("name = \"agmag\""))
        .expect("agmag entry in Cargo.lock");
    assert!(
        agmag.contains(&format!("version = \"{version}\"")),
        "Cargo.lock agmag entry must be {version}"
    );
    let changelog = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    let heading = format!("## [{version}] - 2026-12-28");
    assert!(
        changelog.lines().any(|line| line == heading),
        "CHANGELOG.md must have the heading {heading}"
    );
}

#[test]
fn release_docs_cover_quota_toggle() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in [
        "CHANGELOG.md",
        "README.md",
        "README_vi.md",
        "docs/AGM-0.4.0-GUIDE.md",
    ] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in [
            "0.13.0",
            "disabled_quota_providers",
            "agm quota disable",
            "agm quota enable",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let default_toml = fs::read_to_string(root.join("assets/providers.default.toml")).unwrap();
    assert!(default_toml.contains("# disabled_quota_providers ="));
}

#[test]
fn release_docs_cover_workflow_and_rotation_fixes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["CHANGELOG.md", "README.md", "README_vi.md"] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in [
            "0.10.3",
            "[policy].spawn_wait_max_min",
            "agm workflow resume <ID> --extra-round",
            "gate_sha",
            "gate_scope: .agents/-only diff",
            "retire_manual",
            "waiting_idle",
            "schema v12",
            "review_cap_extra",
            "[workflow].regate_after_docs",
            "deprecated",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let guide = fs::read_to_string(root.join("docs/AGM-0.4.0-GUIDE.md")).unwrap();
    for token in [
        "superpowers/agm-release-history.md",
        "resume <ID> [--extra-round]",
        "gate_sha",
    ] {
        assert!(
            guide.contains(token),
            "docs/AGM-0.4.0-GUIDE.md must document {token}"
        );
    }
}

#[test]
fn release_docs_cover_wave3() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["README.md", "README_vi.md"] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in ["block_on_stale_quota", "agm ratchet report", "--gates"] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
}

#[test]
fn release_docs_cover_lane_receipts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["README.md", "README_vi.md"] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in ["agm gate run", "require_lane_receipt"] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
}

#[test]
fn release_docs_cover_daemon_bg_and_stop() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in ["CHANGELOG.md", "README.md", "README_vi.md"] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in [
            "0.11.2",
            "agm mcp --skills",
            "max_brief_skills",
            "Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them.",
            "agm daemon --bg",
            "agm daemon status",
            "agm daemon stop",
            "daemon.lock",
            "daemon.pid",
            "daemon.stop",
            "daemon.log",
            "gate_summary",
            "git reset -q --hard",
            "cargo install --path .",
            "Ctrl+C",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let guide = fs::read_to_string(root.join("docs/AGM-0.4.0-GUIDE.md")).unwrap();
    for token in [
        "agm mcp",
        "--skills",
        "max_brief_skills",
        "agm daemon --bg",
        "agm daemon status",
        "agm daemon stop",
        "daemon.json",
        "cargo install --locked --path .",
    ] {
        assert!(
            guide.contains(token),
            "docs/AGM-0.4.0-GUIDE.md must document {token}"
        );
    }
}

#[test]
fn release_docs_cover_restart_and_provider_deadline() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The CHANGELOG carries the claims in its 0.11.3 section; the READMEs have no per-release sections.
    for (name, start, next) in [
        ("CHANGELOG.md", Some("## [0.11.3]"), "\n## ["),
        ("README.md", None, ""),
        ("README_vi.md", None, ""),
    ] {
        let full = fs::read_to_string(root.join(name)).unwrap();
        let doc = match start {
            Some(start) => {
                let at = full
                    .find(start)
                    .unwrap_or_else(|| panic!("{name} must have a section {start}"));
                let rest = &full[at + start.len()..];
                &rest[..rest.find(next).unwrap_or(rest.len())]
            }
            None => full.as_str(),
        };
        for token in [
            "daemon.json",
            "agm daemon restart",
            "--interval 0",
            "agm daemon stop",
            "cargo install --path .",
            "os error 5",
            "provider_wait_max_min",
            "schema v14",
            "provider blocked for more than",
            "tracked path under a symlink at",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let guide = fs::read_to_string(root.join("docs/AGM-0.4.0-GUIDE.md")).unwrap();
    for token in [
        "daemon.json",
        "agm daemon restart",
        "agm daemon stop",
        "provider_wait_max_min",
        "superpowers/agm-release-history.md",
    ] {
        assert!(
            guide.contains(token),
            "docs/AGM-0.4.0-GUIDE.md must document {token}"
        );
    }
}

#[test]
fn release_docs_cover_no_window_and_quota_retire() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The CHANGELOG carries the 0.11.4 details in its 0.11.4 section.
    let full = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    let start = "## [0.11.4]";
    let at = full
        .find(start)
        .unwrap_or_else(|| panic!("CHANGELOG.md must have a section {start}"));
    let rest = &full[at + start.len()..];
    let doc = &rest[..rest.find("\n## [").unwrap_or(rest.len())];
    for token in [
        "0.11.4",
        "CREATE_NO_WINDOW",
        "quota_retire_days",
        "agm quota forget",
        "agm budget rm",
        "not recognised",
    ] {
        assert!(doc.contains(token), "CHANGELOG.md must document {token}");
    }
    let guide = fs::read_to_string(root.join("docs/AGM-0.4.0-GUIDE.md")).unwrap();
    for token in [
        "CREATE_NO_WINDOW",
        "quota_retire_days",
        "agm quota forget",
        "agm budget rm",
    ] {
        assert!(
            guide.contains(token),
            "docs/AGM-0.4.0-GUIDE.md must document {token}"
        );
    }
    let history = fs::read_to_string(root.join("docs/superpowers/agm-release-history.md")).unwrap();
    for token in [
        "0.11.4",
        "CREATE_NO_WINDOW",
        "quota_retire_days",
        "agm quota forget",
        "retired_budget",
        "agy_bucket",
    ] {
        assert!(
            history.contains(token),
            "docs/superpowers/agm-release-history.md must document {token}"
        );
    }
}

#[test]
fn release_docs_cover_file_lock_and_upgrade_safety() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (name, never_delete) in [
        ("README.md", "Never delete the lock file"),
        ("README_vi.md", "Không bao giờ xóa tệp khóa"),
    ] {
        let doc = fs::read_to_string(root.join(name)).unwrap();
        for token in [
            ".agents/.runtime/locks/branches.lock",
            never_delete,
            "/mnt/*",
            "daemon",
            "TUI",
            "board",
            "agm mcp",
            "cargo install",
            "BranchesFileLock.tla",
            "WorkflowLifecycle.tla",
            "ManagedRotation.tla",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let guide = fs::read_to_string(root.join("docs/AGM-0.4.0-GUIDE.md")).unwrap();
    for token in [
        "branches.lock",
        "/mnt/*",
        "daemon",
        "agm tui",
        "agm board",
        "agm mcp",
        "cargo install",
    ] {
        assert!(
            guide.contains(token),
            "docs/AGM-0.4.0-GUIDE.md must document {token}"
        );
    }
}

#[test]
fn release_docs_cover_phase4_features() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    for name in ["README.md", "README_vi.md"] {
        let doc = read(name);
        for token in [
            "gate_shell",
            "regate_after_docs",
            "update_branches",
            "auto_resume",
            "builtin",
            "--gate-shell",
            "--branch-entry",
            "prompts",
            "FTS5",
            "builtin-0.8.0",
        ] {
            assert!(doc.contains(token), "{name} must document {token}");
        }
    }
    let guide = read("docs/AGM-0.4.0-GUIDE.md");
    assert!(guide.contains("id=\"11-agm-080-phase-4\""));
    assert!(guide.contains("superpowers/specs/2026-11-30-agm-phase4-design.md"));
    assert!(guide.contains("superpowers/agm-release-history.md"));
    let spec = read("AGM-UPGRADE-SPEC.md");
    assert!(spec.contains("agm 0.8.0"));
    assert!(spec.contains("2026-11-30-agm-phase4-design.md"));
}

#[test]
fn cost_json_unknown_model_null_usd() {
    let tmp = sandbox(Some("mystery-1"));
    let v = json(&agm(
        tmp.path(),
        &["cost", "--by", "model", "--json", "--days", "36500"],
    ));
    let row = v
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "mystery-1")
        .expect("mystery-1 row");
    assert!(row["cost_usd"].is_null());
    assert!(row["usage"]["output"].as_u64().unwrap() > 0);
}

#[test]
#[cfg(unix)]
fn cli_absent_default_log_roots_do_not_mark_coverage() -> anyhow::Result<()> {
    let tmp = sandbox(None);
    let root = tmp.path();
    fs::write(
        root.join("home/providers.toml"),
        "[accounts.win]\nenv='windows'\ntools=['codex','claude','agy']\n",
    )?;
    let scan = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["scan", "--json"])
        .env("HOME", root)
        .env("AGM_HOME", root.join("home"))
        .env_remove("AGM_CODEX_DIR")
        .env_remove("AGM_CLAUDE_DIR")
        .env_remove("AGM_AGY_DIR")
        .env_remove("AGM_RUN_ID")
        .output()?;
    assert_eq!(json(&scan)["skipped"], 3);
    let store = agmag::store::Store::open(&root.join("home/agm.db"))?;
    for provider in ["codex", "claude", "agy"] {
        assert!(store.covered_since(provider)?.is_none());
    }
    Ok(())
}

#[test]
fn cli_invalid_local_roots_do_not_block_wsl_or_mark_coverage() -> anyhow::Result<()> {
    let tmp = sandbox(None);
    let root = tmp.path();
    fs::write(
        root.join("home/providers.toml"),
        r#"
[accounts.win]
env="windows"
tools=["codex","claude","agy","opencode"]
codex_dir=""
agy_dir="  "
[accounts.wsl]
env="wsl"
distro="Ubuntu-D"
codex_dir="/codex"
tools=["codex"]
"#,
    )?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agm"));
    cmd.args(["scan", "--json"])
        .env("AGM_HOME", root.join("home"))
        .env("AGM_CLAUDE_DIR", "")
        .env("AGM_OPENCODE_DB", "")
        .env("AGM_WSL_ROOT", root)
        .env("AGM_WSL_BIN", root.join("missing-wsl"))
        .env_remove("AGM_RUN_ID");
    let scan = cmd.output()?;
    let stats = json(&scan);
    assert_eq!(stats["skipped"], 4);
    assert_eq!(stats["files"], 1);
    let store = agmag::store::Store::open(&root.join("home/agm.db"))?;
    for provider in ["codex", "claude", "agy", "opencode"] {
        assert!(store.covered_since(provider)?.is_none());
        assert!(String::from_utf8_lossy(&scan.stderr).contains(provider));
    }
    assert!(store.covered_since("codex@wsl")?.is_some());
    fs::write(
        root.join("home/providers.toml"),
        "[accounts.win]\nenv='windows'\ntools=['codex','claude','agy']\ncodex_dir='missing'\nagy_dir='missing'\n",
    )?;
    let missing = cmd
        .current_dir(root)
        .env("AGM_CLAUDE_DIR", root.join("missing"))
        .output()?;
    assert_eq!(json(&missing)["skipped"], 3);
    for provider in ["codex", "claude", "agy"] {
        assert!(store.covered_since(provider)?.is_none());
    }
    Ok(())
}

#[test]
fn cli_wsl_outage_keeps_local_scan_and_recovers_without_false_coverage() -> anyhow::Result<()> {
    let tmp = sandbox(None);
    let root = tmp.path();
    let cfg = root.join("home/providers.toml");
    let accounts = r#"
[accounts.win]
env="windows"
tools=["codex"]
[accounts.wsl]
env="wsl"
distro="Ubuntu-D"
tools=["agy","codex"]
"#;
    fs::write(&cfg, accounts)?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_agm"))
            .args(args)
            .env("AGM_HOME", root.join("home"))
            .env("AGM_CODEX_DIR", root.join("codex"))
            .env("AGM_WSL_BIN", root.join("missing-wsl"))
            .env("AGM_WSL_ROOT", root.join("linux"))
            .env_remove("AGM_RUN_ID")
            .output()
    };
    let scan = run(&["scan", "--json"])?;
    let stats = json(&scan);
    assert_eq!(stats["files"], 1);
    assert_eq!(stats["skipped"], 2);
    assert!(String::from_utf8_lossy(&scan.stderr).contains("codex@wsl"));
    let store = agmag::store::Store::open(&root.join("home/agm.db"))?;
    assert!(store.covered_since("codex")?.is_some());
    assert!(store.covered_since("codex@wsl")?.is_none());
    assert!(store.covered_since("agy@wsl")?.is_none());

    let sessions = root.join("linux/home/test/.codex/sessions");
    fs::create_dir_all(&sessions)?;
    fs::create_dir_all(root.join("linux/home/test/.gemini/antigravity-cli/brain"))?;
    fs::write(
        sessions.join("rollout-recovered.jsonl"),
        fs::read("tests/fixtures/codex/mini.jsonl")?,
    )?;
    fs::write(&cfg, format!("{accounts}home=\"/home/test\"\n"))?;
    let recovered = json(&run(&["scan", "--json"])?);
    assert_eq!(recovered["skipped"], 0);
    assert!(store.covered_since("codex@wsl")?.is_some());
    assert!(store.covered_since("agy@wsl")?.is_some());
    Ok(())
}

#[test]
fn cli_explicit_wsl_log_path_skips_home_probe() -> anyhow::Result<()> {
    let tmp = sandbox(None);
    let root = tmp.path();
    fs::write(
        root.join("home/providers.toml"),
        r#"
[accounts.win]
env="windows"
tools=["claude"]
[accounts.wsl]
env="wsl"
distro="Ubuntu-D"
codex_dir="/codex"
tools=["codex"]
"#,
    )?;
    let out = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["ls", "--json", "--days", "36500"])
        .env("AGM_HOME", root.join("home"))
        .env("AGM_CLAUDE_DIR", root.join("empty"))
        .env("AGM_WSL_ROOT", root)
        .env("AGM_WSL_BIN", root.join("missing-wsl"))
        .env_remove("AGM_RUN_ID")
        .output()?;
    let rows = json(&out);
    assert_eq!(rows.as_array().map(Vec::len), Some(1));
    assert_eq!(rows[0]["account"], "wsl");
    Ok(())
}

#[test]
fn cli_account_reports_filter_sources_and_keep_totals() -> anyhow::Result<()> {
    use agmag::store::{Store, TerminalRow};
    let tmp = sandbox(None);
    let root = tmp.path();
    let wsl = root.join("linux/home/test/.codex/sessions");
    fs::create_dir_all(&wsl)?;
    fs::write(
        wsl.join("rollout-b.jsonl"),
        fs::read("tests/fixtures/codex/mini.jsonl")?,
    )?;
    fs::write(
        root.join("home/providers.toml"),
        r#"
[accounts.win]
env="windows"
tools=["codex"]
[accounts.wsl]
env="wsl"
distro="Ubuntu-D"
home="/home/test"
tools=["codex"]
"#,
    )?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_agm"))
            .args(args)
            .env("AGM_HOME", root.join("home"))
            .env("AGM_CODEX_DIR", root.join("codex"))
            .env("AGM_WSL_ROOT", root.join("linux"))
            .env_remove("AGM_RUN_ID")
            .output()
            .unwrap()
    };
    let cost = json(&run(&["cost", "--by", "account", "--days", "36500"]));
    let all = json(&run(&["cost", "--by", "model", "--days", "36500"]));
    assert_eq!(cost[0]["key"], "win");
    assert_eq!(cost[1]["key"], "wsl");
    assert_eq!(cost[0]["usage"], cost[1]["usage"]);
    assert_eq!(
        cost[0]["usage"]["output"].as_u64().unwrap() * 2,
        all[0]["usage"]["output"]
    );
    assert_eq!(
        cost[0]["value_usd"].as_f64().unwrap() * 2.,
        all[0]["value_usd"]
    );
    let ls = json(&run(&["ls", "--days", "36500"]));
    let store = Store::open(&root.join("home/agm.db"))?;
    assert_eq!(ls.as_array().unwrap().len(), 2);
    for (id, name, provider) in [("t1", "win", "codex"), ("t2", "wsl", "codex@wsl")] {
        assert!(ls.as_array().unwrap().iter().any(|s| s["account"] == name));
        seed_cli_quota(&store, provider, 300, 0);
        let mut t = TerminalRow {
            address: id.into(),
            state: "live".into(),
            ..Default::default()
        };
        if name == "wsl" {
            t.labels.insert("agm.account".into(), name.into());
        }
        store.upsert_terminal(&t)?;
    }
    let ps = json(&run(&["ps"]));
    for (name, provider) in [("win", "codex"), ("wsl", "codex@wsl")] {
        assert!(ps.as_array().unwrap().iter().any(|t| t["account"] == name));
        let rows = json(&run(&["quota", "--account", name]));
        assert!(!rows.as_array().unwrap().is_empty());
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .all(|q| q["provider"] == provider)
        );
    }
    assert!(!run(&["quota", "--account", "ghost"]).status.success());
    assert!(
        !run(&["quota", "--account", "win", "forget", "codex@wsl"])
            .status
            .success()
    );
    assert!(quota_count(&store, "codex@wsl") > 0);
    // A local-only query must not probe an unavailable distro or scan its log root.
    fs::rename(&wsl, root.join("offline"))?;
    let local = run(&["quota", "--account", "win"]);
    assert!(local.status.success());
    assert!(!String::from_utf8_lossy(&local.stderr).contains("codex@wsl"));
    Ok(())
}

#[test]
fn cli_quota_json() {
    let tmp = sandbox(None);
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[policy]\nquota_retire_days = 0\n",
    )
    .unwrap();
    let v = json(&agm(tmp.path(), &["quota", "--json"]));
    let row = v
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["used_percent"] == 22.0)
        .expect("22% used row");
    // JSON keeps `used_percent` (as logged) and adds `left_percent` (what the TUI/table show).
    let left = row["left_percent"].as_f64().expect("left_percent");
    assert!(
        left == 78.0 || (left == 100.0 && row["reset_passed"] == true),
        "left_percent = {left}"
    );
    // Fixture quan sát 2026-11-18, đồng hồ thật ≥ 2026-11-20 → dữ liệu cũ phải được đánh dấu.
    assert_eq!(row["stale"], true, "quota fixture 2 ngày tuổi phải stale");
    let age = row["observed_age_s"].as_i64().expect("observed_age_s");
    assert!(age > 3_600, "observed_age_s = {age}");
}

const DAY_MS: i64 = 86_400_000;

fn seed_cli_quota(store: &agmag::store::Store, provider: &str, window_minutes: u32, age_ms: i64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    store
        .insert_quota(&agmag::model::QuotaSnapshot {
            provider: provider.into(),
            ts_ms: now - age_ms,
            windows: vec![agmag::model::QuotaWindow {
                window_minutes,
                used_percent: 20.0,
                resets_at_s: now / 1_000 + 3_600,
            }],
        })
        .unwrap();
}

fn quota_count(store: &agmag::store::Store, provider: &str) -> i64 {
    store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM quota WHERE provider = ?1",
            [provider],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn forget_removes_rows_and_limited_flags() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    seed_cli_quota(&store, "agy-argon", 10080, 0);
    seed_cli_quota(&store, "agy-argon-next", 10080, 0);
    let removed = [
        "quota_limited:agy-argon:10080",
        "quota_limited:agy-argon:300",
        "quota_retired_warned:provider:agy-argon:10080",
    ];
    let kept = [
        "quota_limited:agy-argon-next:10080",
        "quota_retired_warned:provider:agy-argon-next:10080",
    ];
    for key in removed.into_iter().chain(kept) {
        store.set_setting(key, "1").unwrap();
    }

    let out = agm_env(tmp.path(), &["quota", "forget", "agy-argon"], &[]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "forgot quota provider agy-argon (2 rows)"
    );
    assert_eq!(quota_count(&store, "agy-argon"), 0);
    assert_eq!(quota_count(&store, "agy-argon-next"), 1);
    for key in removed {
        assert!(store.setting(key).unwrap().is_none(), "{key}");
    }
    for key in kept {
        assert_eq!(store.setting(key).unwrap().as_deref(), Some("1"), "{key}");
    }
}

#[test]
fn forget_rolls_back_if_flag_cleanup_fails() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    store
        .set_setting("quota_limited:agy-argon:10080", "1")
        .unwrap();
    store
        .conn()
        .execute_batch(
            "CREATE TRIGGER reject_quota_flag_cleanup BEFORE DELETE ON settings
             WHEN OLD.key = 'quota_limited:agy-argon:10080'
             BEGIN SELECT RAISE(ABORT, 'quota flag cleanup failed'); END;",
        )
        .unwrap();

    let out = agm_env(tmp.path(), &["quota", "forget", "agy-argon"], &[]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("quota flag cleanup failed"));
    assert_eq!(quota_count(&store, "agy-argon"), 1);
}

#[test]
fn quota_forget_json_reports_removed_row_count() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    let out = agm_env(tmp.path(), &["quota", "forget", "agy-argon", "--json"], &[]);
    assert_eq!(
        json(&out),
        serde_json::json!({"provider": "agy-argon", "rows": 1})
    );
}

#[test]
fn forget_refused_while_budget_exists() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    store
        .set_budget(&agmag::store::BudgetRow {
            scope: "provider:agy-argon:10080".into(),
            unit: "percent".into(),
            soft: 80.0,
            hard: 95.0,
            action: "block".into(),
        })
        .unwrap();

    let out = agm_env(tmp.path(), &["quota", "forget", "agy-argon"], &[]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(
            "provider agy-argon still has budgets: provider:agy-argon:10080; remove them with agm budget rm <scope> first"
        )
    );
    assert_eq!(quota_count(&store, "agy-argon"), 1);
}

#[test]
fn forget_unknown_provider_fails() {
    let tmp = sandbox(None);
    let out = agm_env(tmp.path(), &["quota", "forget", "nope"], &[]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no quota data for provider nope"));
}

#[test]
fn quota_forget_refused_in_headless_run() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    let out = agm_env(
        tmp.path(),
        &["quota", "forget", "agy-argon"],
        &[("AGM_RUN_ID", "run:1")],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("may not use 'quota forget'"));
    assert_eq!(quota_count(&store, "agy-argon"), 1);
}

#[test]
fn quota_forget_refused_for_worker_terminal() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    let out = agm_env(
        tmp.path(),
        &["quota", "forget", "agy-argon"],
        &[("HC_TERMINAL_ID", "t5")],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("worker terminals may not run agm quota forget")
    );
    assert_eq!(quota_count(&store, "agy-argon"), 1);
}

#[test]
fn quota_list_allowed_in_headless_run() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "agy-argon", 10080, 16 * DAY_MS);
    seed_cli_quota(&store, "agy-argon", 300, 0);
    let out = agm_env(tmp.path(), &["quota"], &[("AGM_RUN_ID", "run:1")]);
    let rows = json(&out);
    let argon: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["provider"] == "agy-argon")
        .collect();
    assert_eq!(argon.len(), 1);
    assert_eq!(argon[0]["window_minutes"], 300);
}

#[test]
fn cli_bad_config_exits_1() {
    let tmp = sandbox(None);
    fs::write(tmp.path().join("home/providers.toml"), "billing = 3\n[[[").unwrap();
    let out = agm(tmp.path(), &["ls", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("providers.toml"));
}

#[test]
fn cli_log_json_returns_turns() {
    let tmp = sandbox(None);
    let v = json(&agm(tmp.path(), &["log", "s-1", "--json"]));
    assert_eq!(
        v.as_array().unwrap().last().unwrap()["summary"],
        "chào bạn lần nữa"
    );
}

#[test]
fn cli_log_grep_json() {
    let tmp = sandbox(None);
    let sent = agm_env(
        tmp.path(),
        &[
            "send",
            "user",
            "--type",
            "BÁO CÁO",
            "--task",
            "abc",
            "hello",
            "world",
        ],
        &[],
    );
    assert!(
        sent.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&sent.stderr)
    );
    let v = json(&agm(tmp.path(), &["log", "--grep", "hello", "--json"]));
    let hits = v.as_array().unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["source"], "message");
    assert_eq!(hits[0]["text"], "hello world");
}

#[test]
fn cli_log_rejects_session_with_filters_and_requires_one() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["log", "s-1", "--grep", "x"]);
    assert_eq!(out.status.code(), Some(1));

    let out = agm(tmp.path(), &["log"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage"));

    // Session-only form is unchanged from 0.5.0.
    let v = json(&agm(tmp.path(), &["log", "s-1", "--json"]));
    assert!(!v.as_array().unwrap().is_empty());
}

#[test]
fn cli_log_search_does_not_scan() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["log", "--grep", "x", "--json"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    let sessions: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sessions, 0, "log search must not scan log files");
}

fn agm_env(tmp: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agm"));
    c.args(args)
        .env("AGM_HOME", tmp.join("home"))
        .env("AGM_CODEX_DIR", tmp.join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.join("claude"))
        .env("AGM_OPENCODE_DB", tmp.join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.join("agy"))
        .env("AGM_HC_BIN", tmp.join("khong-co-hc"))
        .env_remove("HC_TERMINAL_ID")
        .env_remove("AGM_RUN_ID");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

#[test]
fn cli_send_to_user_and_inbox_json() {
    let tmp = sandbox(None);
    let out = agm_env(
        tmp.path(),
        &[
            "send", "user", "--type", "HỎI", "--task", "a", "đổi", "đặc", "tả?",
        ],
        &[("HC_TERMINAL_ID", "t5")],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&agm_env(tmp.path(), &["inbox", "--json"], &[]));
    assert_eq!(v[0]["text"], "[QUESTION] [ID a] đổi đặc tả?");
    assert_eq!(v[0]["terminal"], "t5");
}

#[test]
fn cli_send_accepts_english_and_stores_it() {
    for kind in ["REPORT", "BÁO CÁO"] {
        let tmp = sandbox(None);
        let out = agm_env(
            tmp.path(),
            &["send", "user", "--type", kind, "hello"],
            &[("HC_TERMINAL_ID", "t5")],
        );
        assert!(
            out.status.success(),
            "{kind}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let inbox = json(&agm_env(tmp.path(), &["inbox", "--json"], &[]));
        assert_eq!(inbox[0]["kind"], "REPORT");
        assert_eq!(inbox[0]["text"], "[REPORT] hello");
        assert_eq!(inbox[0]["terminal"], "t5");
    }

    let tmp = sandbox(None);
    let out = agm_env(
        tmp.path(),
        &["send", "user", "--type", "NOPE", "hello"],
        &[("HC_TERMINAL_ID", "t5")],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("ASSIGN, REPORT, ERROR, QUESTION, BLOCKED, PASS, FAIL"),
        "{err}"
    );
}

#[test]
fn cli_budget_set_ls_rm() {
    let tmp = sandbox(None);
    assert!(
        agm_env(
            tmp.path(),
            &["budget", "set", "task:a", "--soft", "100", "--hard", "200"],
            &[]
        )
        .status
        .success()
    );
    assert!(
        agm_env(
            tmp.path(),
            &[
                "budget",
                "set",
                "provider:codex:10080",
                "--soft",
                "80",
                "--hard",
                "95"
            ],
            &[]
        )
        .status
        .success()
    );
    let v = json(&agm_env(tmp.path(), &["budget", "ls", "--json"], &[]));
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|r| r["scope"] == "task:a" && r["unit"] == "tokens")
    );
    assert!(
        rows.iter()
            .any(|r| r["scope"] == "provider:codex:10080" && r["unit"] == "percent")
    );
    assert!(
        !agm_env(
            tmp.path(),
            &["budget", "set", "bừa", "--soft", "1", "--hard", "2"],
            &[]
        )
        .status
        .success()
    );
    assert!(
        agm_env(tmp.path(), &["budget", "rm", "task:a"], &[])
            .status
            .success()
    );
}

#[test]
fn cli_budget_block_provider_only() {
    let tmp = sandbox(None);
    let out = agm_env(
        tmp.path(),
        &[
            "budget",
            "set",
            "provider:codex:10080",
            "--soft",
            "80",
            "--hard",
            "95",
            "--action",
            "block",
        ],
        &[],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&agm_env(tmp.path(), &["budget", "ls", "--json"], &[]));
    assert!(
        v.as_array()
            .unwrap()
            .iter()
            .any(|r| r["scope"] == "provider:codex:10080" && r["action"] == "block"),
        "{v}"
    );
    let out = agm_env(
        tmp.path(),
        &[
            "budget", "set", "task:a", "--soft", "1", "--hard", "2", "--action", "block",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn cli_policy_toggle() {
    let tmp = sandbox(None);
    assert!(
        agm_env(tmp.path(), &["policy", "off"], &[])
            .status
            .success()
    );
    let v = json(&agm_env(tmp.path(), &["policy", "status", "--json"], &[]));
    assert_eq!(v["enabled"], false);
    assert!(agm_env(tmp.path(), &["policy", "on"], &[]).status.success());
    assert_eq!(
        json(&agm_env(tmp.path(), &["policy", "status", "--json"], &[]))["enabled"],
        true
    );
}

#[test]
fn cli_replay_then_agent_cannot_kill_codex() {
    let tmp = sandbox(None);
    let events = tmp.path().join("events.jsonl");
    fs::write(
        &events,
        r#"{"channel":null,"seq":1,"terminals":[{"address":"t1q","argv":["codex"],"cwd":"D:\w","created_ms":1,"labels":{},"state":"live","reported":true,"status":{"app":"codex","state":"idle"}}]}
{"jsonrpc":"2.0","method":"event","params":{"type":"status","terminal":"t1q","seq":2,"data":{"reported":true,"status":{"app":"codex","kind":"permission","state":"blocked"}}}}
"#,
    )
    .unwrap();
    assert!(
        agm_env(
            tmp.path(),
            &["daemon", "--replay", events.to_str().unwrap()],
            &[]
        )
        .status
        .success()
    );
    let terms = json(&agm_env(tmp.path(), &["ps", "--json"], &[]));
    assert_eq!(terms[0]["app"], "codex");
    // Lệnh từ một agent (có HC_TERMINAL_ID, không TTY) → bị từ chối, không gọi hc.
    let out = agm_env(tmp.path(), &["kill", "t1q"], &[("HC_TERMINAL_ID", "t9")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("chỉ người dùng"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let inbox = json(&agm_env(tmp.path(), &["inbox", "--json"], &[]));
    assert!(
        inbox
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["source"] == "request")
    );
    assert!(
        inbox
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["source"] == "blocked" && i["kind"] == "permission")
    );
}

#[test]
fn cli_hook_statusline_never_fails() {
    use std::io::Write;
    let tmp = sandbox(None);
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["hook", "statusline"])
        .env("AGM_HOME", tmp.path().join("home"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"not json").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(!out.stdout.is_empty());
}

#[test]
fn cli_tui_with_piped_stdin_cannot_kill_codex() {
    use std::io::Write;
    let tmp = sandbox(None);
    let events = tmp.path().join("ev.jsonl");
    fs::write(&events, "{\"channel\":null,\"seq\":1,\"terminals\":[{\"address\":\"t1q\",\"argv\":[\"codex\"],\"created_ms\":1,\"labels\":{},\"state\":\"live\",\"reported\":true,\"status\":{\"app\":\"codex\",\"state\":\"idle\"}}]}\n").unwrap();
    assert!(
        agm_env(
            tmp.path(),
            &["daemon", "--replay", events.to_str().unwrap()],
            &[]
        )
        .status
        .success()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["tui", "--refresh", "60"])
        .env("AGM_HOME", tmp.path().join("home"))
        .env("AGM_CODEX_DIR", tmp.path().join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.path().join("claude"))
        .env("AGM_OPENCODE_DB", tmp.path().join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.path().join("agy"))
        .env("AGM_HC_BIN", tmp.path().join("khong-co-hc"))
        .env_remove("AGM_RUN_ID")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"p off\nk t1q\ny\nq\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    // Không lệnh nào được thực hiện: policy vẫn bật.
    assert_eq!(
        json(&agm_env(tmp.path(), &["policy", "status", "--json"], &[]))["enabled"],
        true
    );
}

#[test]
fn cli_emergency_commands_work_with_broken_config() {
    let tmp = sandbox(None);
    fs::write(tmp.path().join("home/providers.toml"), "[[[").unwrap();
    assert!(
        agm_env(tmp.path(), &["policy", "off"], &[])
            .status
            .success()
    );
    assert!(
        agm_env(tmp.path(), &["inbox", "--json"], &[])
            .status
            .success()
    );
}

#[test]
fn cli_done_dismisses_inbox_item() {
    let tmp = sandbox(None);
    assert!(
        agm_env(
            tmp.path(),
            &["send", "user", "--type", "BÁO CÁO", "xong"],
            &[("HC_TERMINAL_ID", "t5")]
        )
        .status
        .success()
    );
    let id = json(&agm_env(tmp.path(), &["inbox", "--json"], &[]))[0]["id"]
        .as_i64()
        .unwrap();
    assert!(
        agm_env(tmp.path(), &["done", &id.to_string()], &[])
            .status
            .success()
    );
    assert!(
        json(&agm_env(tmp.path(), &["inbox", "--json"], &[]))
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn cli_rotate_refuses_unknown_app_and_budget_rejects_nan() {
    let tmp = sandbox(None);
    let events = tmp.path().join("ev.jsonl");
    fs::write(&events, "{\"channel\":null,\"seq\":1,\"terminals\":[{\"address\":\"t7\",\"argv\":[],\"created_ms\":1,\"labels\":{\"agm.task\":\"a\",\"agm.role\":\"worker\"},\"state\":\"live\"}]}\n").unwrap();
    assert!(
        agm_env(
            tmp.path(),
            &["daemon", "--replay", events.to_str().unwrap()],
            &[]
        )
        .status
        .success()
    );
    assert_eq!(
        agm_env(tmp.path(), &["rotate", "t7"], &[]).status.code(),
        Some(1)
    );
    assert!(
        !agm_env(
            tmp.path(),
            &["budget", "set", "task:a", "--soft", "NaN", "--hard", "5"],
            &[]
        )
        .status
        .success()
    );
    assert!(
        !agm_env(
            tmp.path(),
            &["budget", "set", "task:a", "--soft", "-1", "--hard", "5"],
            &[]
        )
        .status
        .success()
    );
}

#[test]
fn cli_agy_scan_ls_and_cost() {
    let tmp = sandbox(None);
    let agy_logs = tmp.path().join("agy/brain/conv-cli/.system_generated/logs");
    fs::create_dir_all(&agy_logs).unwrap();
    fs::write(
        agy_logs.join("transcript.jsonl"),
        concat!(
            "{\"step_index\":0,\"type\":\"USER_INPUT\",\"created_at\":\"2026-11-18T13:09:38Z\",\"content\":\"<USER_REQUEST>\\nhi\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":1,\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"2026-11-18T13:09:40Z\",\"model\":\"gemini-4-hydrogen-high\",\"input_tokens\":500,\"cache_read_tokens\":200,\"output_tokens\":40,\"content\":\"ok\"}\n"
        ),
    )
    .unwrap();

    let scan = json(&agm(tmp.path(), &["scan", "--days", "36500", "--json"]));
    assert!(scan["events"].as_u64().unwrap() >= 4);

    let sessions = json(&agm(tmp.path(), &["ls", "--days", "36500", "--json"]));
    assert!(
        sessions
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["source"] == "agy" && r["session_id"] == "conv-cli")
    );

    let cost = json(&agm(
        tmp.path(),
        &["cost", "--by", "source", "--days", "36500", "--json"],
    ));
    let agy_row = cost
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "agy")
        .expect("agy cost row");
    assert_eq!(agy_row["usage"]["input_uncached"], 500);
    assert_eq!(agy_row["usage"]["cache_read"], 200);
    assert_eq!(agy_row["usage"]["output"], 40);
}

#[test]
fn cli_cost_summary_window_month_and_scan_since() {
    let tmp = sandbox(None);
    let scan = json(&agm(
        tmp.path(),
        &["scan", "--since", "2020-01-01", "--json"],
    ));
    assert!(scan["files"].as_u64().unwrap() >= 2);

    // Chèn thêm bản ghi usage cách đây 10 ngày để kiểm chứng `cost --by month` (mặc định không cần --window)
    // không bị cắt về 24h (`days = 1`).
    let now_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let old_ts = now_epoch - 10 * 86_400_000;
    {
        let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
        let sid = store
            .session_id_for_path(agmag::model::Source::Claude, "claude://old-in-4m")
            .unwrap();
        store
            .upsert_usage(
                sid,
                &agmag::model::UsageRecord {
                    dedupe_key: "u-10d".into(),
                    ts_ms: old_ts,
                    model: Some("claude-opus-4-7".into()),
                    usage: agmag::model::Usage {
                        output: 777,
                        ..Default::default()
                    },
                },
            )
            .unwrap();
    }

    let sum = json(&agm(tmp.path(), &["cost", "--summary", "--json"]));
    assert_eq!(sum["recent_months"].as_array().unwrap().len(), 4);
    assert_eq!(sum["incomplete_coverage"], false);

    let by_m_default = json(&agm(tmp.path(), &["cost", "--by", "month", "--json"]));
    let total_out: u64 = by_m_default
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["usage"]["output"].as_u64().unwrap_or(0))
        .sum();
    assert!(
        total_out >= 777,
        "cost --by month phai bao gom usage cu hon 1 ngay"
    );

    let by_m = json(&agm(
        tmp.path(),
        &["cost", "--window", "4months", "--by", "month", "--json"],
    ));
    assert!(by_m.as_array().is_some());
}

#[test]
fn cli_manage_rotate_and_cleanup() {
    let tmp = sandbox(None);
    let work = tmp.path().join("work");
    fs::create_dir_all(&work).unwrap();
    let claude_home = tmp.path().join("claude_home");
    fs::create_dir_all(claude_home.join(".claude")).unwrap();
    fs::write(
        claude_home.join(".claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"\"agm\" hook statusline"}}"#,
    )
    .unwrap();

    let events = tmp.path().join("ev.jsonl");
    let ev = serde_json::json!({
        "channel": null,
        "seq": 1,
        "terminals": [{
            "address": "t11",
            "argv": ["claude", "--model", "opus"],
            "cwd": work.to_string_lossy(),
            "created_ms": 1,
            "labels": {},
            "state": "live",
            "reported": true,
            "status": {"app": "claude-code", "state": "done"}
        }]
    });
    fs::write(&events, format!("{ev}\n")).unwrap();
    assert!(
        agm_env(
            tmp.path(),
            &["daemon", "--replay", events.to_str().unwrap()],
            &[]
        )
        .status
        .success()
    );

    // Chạy qua pipe (không TTY / như agent) phải bị từ chối khi bật `agm manage`.
    let claude_home_str = claude_home.to_string_lossy().to_string();
    let m_out = agm_env(
        tmp.path(),
        &["manage", "t11", "--", "claude", "--model", "opus"],
        &[("AGM_CLAUDE_HOME", &claude_home_str)],
    );
    assert!(
        !m_out.status.success(),
        "agm manage không TTY phải bị từ chối fail-closed"
    );
    let m_err = String::from_utf8_lossy(&m_out.stderr);
    assert!(
        m_err.contains("chỉ người dùng"),
        "phải bị từ chối vì không phải người dùng, stderr: {m_err}"
    );

    // Khi người dùng xác nhận trong phiên tương tác (giả lập qua Store + Caller::User { confirmed: true }),
    // `rotate` và `cleanup --json` hoạt động bình thường.
    {
        let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
        let spec = agmag::launch::parse_launch_spec(
            "claude-code",
            &["claude".into(), "--model".into(), "opus".into()],
            &work.to_string_lossy(),
        )
        .unwrap();
        agmag::actions::set_managed_launch(
            &store,
            &agmag::actions::Caller::User { confirmed: true },
            "t11",
            &spec,
            10,
        )
        .unwrap();
    }

    let r_out = agm_env(tmp.path(), &["rotate", "t11"], &[]);
    assert!(
        r_out.status.success(),
        "{}",
        String::from_utf8_lossy(&r_out.stderr)
    );

    let c_out = agm_env(tmp.path(), &["cleanup", "--json"], &[]);
    assert_eq!(json(&c_out).as_array().unwrap().len(), 0);
}

#[test]
fn cli_cleanup_help_documents_mandatory_confirmation_even_with_yes() {
    let tmp = sandbox(None);
    let out = agm_env(tmp.path(), &["cleanup", "--help"], &[]);
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("cleanup still requires one typed confirmation")
    );
}

#[test]
fn cli_cleanup_yes_without_human_confirmation_does_not_touch_terminals() {
    let tmp = sandbox(None);
    {
        let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
        for address in ["t1", "t2"] {
            store
                .upsert_terminal(&agmag::store::TerminalRow {
                    address: address.into(),
                    app: Some("codex".into()),
                    state: "live".into(),
                    created_ms: 1,
                    ..Default::default()
                })
                .unwrap();
        }
        let sid = store
            .session_id_for_path(agmag::model::Source::Codex, "codex://successor")
            .unwrap();
        store.link_terminal("t2", sid, "rotation").unwrap();
        store
            .set_terminal_handoff_state("t1", "handed_off")
            .unwrap();
        store.conn().execute(
            "INSERT INTO rotations (old_terminal,new_terminal,app,state,updated_ms) VALUES ('t1','t2','codex','done',1)", []
        ).unwrap();
    }
    let out = agm_env(tmp.path(), &["cleanup", "--all", "--yes"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Cancelled."));
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    assert_eq!(store.terminal("t1").unwrap().unwrap().state, "live");
    assert_eq!(
        store
            .conn()
            .query_row("SELECT COUNT(*) FROM actions WHERE kind='kill'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
}

fn write_skill(root: &Path, dir: &str, description: &str) {
    let d = root.join(dir);
    fs::create_dir_all(&d).unwrap();
    fs::write(
        d.join("SKILL.md"),
        format!("---\nname: {dir}\ndescription: {description}\n---\n\nbody of {dir}\n"),
    )
    .unwrap();
}

fn skills_sandbox() -> TempDir {
    let tmp = sandbox(None);
    let root = tmp.path().join("skills");
    write_skill(&root, "a-skill", "A skill");
    write_skill(&root, "b-skill", "B skill");
    let paths = root.display().to_string().replace('\\', "/");
    fs::write(
        tmp.path().join("home/providers.toml"),
        format!("[skills]\npaths = [\"{paths}\"]\nbuiltin = false\n"),
    )
    .unwrap();
    tmp
}

#[test]
fn cli_skills_ls_json() {
    let tmp = skills_sandbox();
    let out = agm_env(tmp.path(), &["skills", "ls", "--json"], &[]);
    let v = json(&out);
    let skills = v["skills"].as_array().expect("skills array");
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0]["name"], "a-skill");
    assert_eq!(skills[0]["description"], "A skill");
    let skill_md = skills[0]["skill_md"].as_str().expect("skill_md");
    let skill_md = Path::new(skill_md);
    assert!(skill_md.is_absolute(), "{}", skill_md.display());
    assert!(skill_md.is_file(), "{}", skill_md.display());
    assert!(!skills[0]["dir"].as_str().unwrap().is_empty());
    assert_eq!(skills[0]["uri"], "skill://a-skill/SKILL.md");
    assert!(v["shadowed"].is_array());
    assert!(v["warnings"].is_array());
}

#[test]
fn cli_skills_ls_human() {
    let tmp = skills_sandbox();
    let out = agm_env(tmp.path(), &["skills", "ls"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("a-skill"), "{stdout}");
    assert!(!stdout.trim_start().starts_with('{'), "{stdout}");
}

#[test]
fn cli_skills_resolve_prints_paths_in_order() {
    let tmp = skills_sandbox();
    let out = agm_env(tmp.path(), &["skills", "resolve", "b-skill,a-skill"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{stdout}");
    for (line, name) in lines.iter().zip(["b-skill", "a-skill"]) {
        let normalized = line.replace('\\', "/");
        assert!(normalized.ends_with(&format!("/{name}/SKILL.md")), "{line}");
        assert!(Path::new(line).is_file(), "{line}");
    }
}

#[test]
fn cli_skills_resolve_unknown_fails() {
    let tmp = skills_sandbox();
    let out = agm_env(tmp.path(), &["skills", "resolve", "a-skill,nope,nada"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("nope") && stderr.contains("nada"),
        "{stderr}"
    );
}

#[test]
fn cli_skills_resolve_materializes_builtins() {
    // No providers.toml: the built-in config serves the embedded `agm-*` skills.
    let tmp = sandbox(None);
    let out = agm_env(
        tmp.path(),
        &["skills", "resolve", "agm-worker-protocol"],
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let path = Path::new(stdout.trim());
    assert!(path.is_file(), "{}", path.display());
    let root = tmp
        .path()
        .join("home/skills")
        .join(format!("builtin-{}", env!("CARGO_PKG_VERSION")));
    assert!(path.starts_with(&root), "{}", path.display());

    let v = json(&agm_env(tmp.path(), &["skills", "ls", "--json"], &[]));
    let worker = v["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|skill| skill["name"] == "agm-worker-protocol")
        .expect("built-in skill listed");
    assert_eq!(worker["builtin"], true);
}

#[test]
fn cli_help_is_english_for_every_command() {
    let tmp = sandbox(None);
    let commands: &[&[&str]] = &[
        &[],
        &["scan"],
        &["ls"],
        &["cost"],
        &["quota"],
        &["log"],
        &["daemon"],
        &["ps"],
        &["send"],
        &["inbox"],
        &["done"],
        &["reply"],
        &["spawn"],
        &["kill"],
        &["interrupt"],
        &["rotate"],
        &["manage"],
        &["cleanup"],
        &["budget"],
        &["budget", "set"],
        &["budget", "ls"],
        &["budget", "rm"],
        &["policy"],
        &["link"],
        &["ask"],
        &["hook"],
        &["hook", "statusline"],
        &["hook", "install"],
        &["sys"],
        &["tui"],
        &["skills"],
        &["skills", "ls"],
        &["skills", "resolve"],
        &["workflow"],
        &["workflow", "submit"],
        &["workflow", "ls"],
        &["workflow", "show"],
        &["workflow", "resume"],
        &["workflow", "cancel"],
        &["gate"],
        &["gate", "run"],
    ];
    for command in commands {
        let mut args = command.to_vec();
        args.push("--help");
        let out = agm_env(tmp.path(), &args, &[]);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let help = String::from_utf8(out.stdout).unwrap();
        if *command == ["workflow", "submit"] {
            assert!(help.contains("--gate-shell"), "{help}");
            assert!(help.contains("--branch-entry"), "{help}");
        }
        if help.contains("--json") {
            assert!(help.contains("Print JSON"), "{args:?}: {help}");
        }
        // Message codes are existing protocol values, not prose to translate.
        let mut prose = help.clone();
        for code in ["CHƯA ĐẠT", "BÁO CÁO", "LỖI", "HỎI", "CHẶN", "ĐẠT", "GIAO"] {
            prose = prose.replace(code, "");
        }
        assert!(prose.is_ascii(), "{args:?}: untranslated help: {help}");
    }
}

#[test]
fn cli_stop_help_preserves_user_confirmation_warning() {
    let tmp = sandbox(None);
    for command in ["kill", "interrupt"] {
        let out = agm_env(tmp.path(), &[command, "--help"], &[]);
        assert!(out.status.success());
        let help = String::from_utf8(out.stdout).unwrap();
        assert!(
            help.contains("Codex/Claude and unknown apps still require a user to type y"),
            "{help}"
        );
    }
}

#[test]
fn cli_send_help_explains_existing_message_codes() {
    let tmp = sandbox(None);
    let out = agm_env(tmp.path(), &["send", "--help"], &[]);
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    assert!(
        help.contains("ASSIGN, REPORT, ERROR, QUESTION, BLOCKED, PASS, FAIL"),
        "{help}"
    );
}

#[test]
fn cli_done_bulk_and_legacy_cases() {
    let tmp = sandbox(None);
    // no args -> usage error
    let out = agm_env(tmp.path(), &["done"], &[]);
    assert!(!out.status.success());

    // single nonexistent -> exit != 0
    let out = agm_env(tmp.path(), &["done", "999999"], &[]);
    assert!(!out.status.success());

    // create inbox items directly for deterministic kinds/ids
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    let a = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)
        .unwrap()
        .unwrap();
    let b = store
        .open_inbox(Some("t1"), "message", Some("HỎI"), "q1", 2)
        .unwrap()
        .unwrap();
    let c = store
        .open_inbox(Some("t2"), "message", Some("BÁO CÁO"), "r2", 3)
        .unwrap()
        .unwrap();
    drop(store);

    // legacy single JSON format
    let out = agm_env(tmp.path(), &["done", &a.to_string(), "--json"], &[]);
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(v, serde_json::json!({"done": a}));

    // bulk dismiss remaining by range
    let range = format!("{b}-{c}");
    let out = agm_env(tmp.path(), &["done", &range, "--json"], &[]);
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(v["done"], serde_json::json!([b, c]));
    assert_eq!(v["skipped"], serde_json::json!([]));
}

#[test]
fn cli_done_range_and_filters_never_close_blocked_items() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    let r1 = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r1", 1)
        .unwrap()
        .unwrap();
    let blk = store
        .open_inbox(Some("t9"), "blocked", Some("permission"), "approve?", 2)
        .unwrap()
        .unwrap();
    let r2 = store
        .open_inbox(Some("t1"), "message", Some("BÁO CÁO"), "r2", 3)
        .unwrap()
        .unwrap();
    drop(store);
    let open_ids = |tmp: &std::path::Path| -> Vec<i64> {
        let s = agmag::store::Store::open(&tmp.join("home/agm.db")).unwrap();
        s.inbox(true).unwrap().iter().map(|i| i.id).collect()
    };

    // A range spanning the blocked item closes the others and reports it as skipped.
    let out = agm_env(tmp.path(), &["done", &format!("{r1}-{r2}"), "--json"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(v["done"], serde_json::json!([r1, r2]));
    assert_eq!(v["skipped"][0]["id"], serde_json::json!(blk));
    assert_eq!(open_ids(tmp.path()), vec![blk]);

    // A filter that matches it (terminal) still skips it.
    let out = agm_env(tmp.path(), &["done", "--terminal", "t9", "--json"], &[]);
    assert!(out.status.success());
    assert_eq!(json(&out)["done"], serde_json::json!([]));
    assert_eq!(open_ids(tmp.path()), vec![blk]);

    // Only an explicit --source blocked closes it.
    let out = agm_env(tmp.path(), &["done", "--source", "blocked", "--json"], &[]);
    assert!(out.status.success());
    assert_eq!(json(&out)["done"], serde_json::json!([blk]));
    assert!(open_ids(tmp.path()).is_empty());
}

#[test]
fn branch_set_then_get_roundtrip() {
    let tmp = sandbox(None);
    let file = tmp.path().join("BRANCHES.md");
    let f = file.to_str().unwrap();
    std::fs::write(
        &file,
        "# Branches
",
    )
    .unwrap();
    let out = agm(
        tmp.path(),
        &[
            "branch",
            "set",
            "a/x",
            "status=wip",
            "summary=Thêm cảnh báo",
            "--file",
            f,
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = agm(tmp.path(), &["--json", "branch", "get", "a/x", "--file", f]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["entry"], "a/x");
    let fields = v["fields"].as_array().unwrap();
    assert!(fields.contains(&serde_json::json!(["summary", "Thêm cảnh báo"])));
}

#[test]
fn branch_set_rejects_missing_equals() {
    let tmp = sandbox(None);
    let file = tmp.path().join("BRANCHES.md");
    let out = agm(
        tmp.path(),
        &[
            "branch",
            "set",
            "a/x",
            "status",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("khóa=giá-trị"));
}

#[test]
fn branch_get_missing_entry_fails() {
    let tmp = sandbox(None);
    let file = tmp.path().join("BRANCHES.md");
    let out = agm(
        tmp.path(),
        &["branch", "get", "a/nope", "--file", file.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("không có mục a/nope"));
}

#[test]
fn cli_mcp_help_mentions_role() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["mcp", "--help"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("--role"), "{text}");
}

#[test]
fn agm_mcp_answers_initialize_over_stdio() {
    use std::io::Write;
    use std::process::Stdio;
    let tmp = sandbox(None);
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm"))
        .arg("mcp")
        .env("AGM_HOME", tmp.path().join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18"}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    }
    // Watchdog: một lỗi hồi quy không được treo cả bộ test.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("agm mcp không thoát sau 20 s khi stdin đã đóng");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    for l in lines {
        serde_json::from_str::<Value>(l).unwrap();
    }
}

#[test]
fn approval_add_and_revoke_stay_tty_only_and_revoke_says_thu_hoi() {
    let tmp = sandbox(None);
    let out = agm(
        tmp.path(),
        &["approval", "revoke", "lane-a", "task-a", "spawn_worker"],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("TTY"), "{err}");
    assert!(err.contains("thu hồi"), "{err}");
    assert!(!err.contains("được tạo"), "{err}");
    let out = agm(
        tmp.path(),
        &["approval", "add", "lane-a", "task-a", "spawn_worker"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("TTY"));
}

#[test]
fn approval_check_hard_prohibited_exits_6_with_json() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["approval", "check", "push", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(6),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v,
        serde_json::json!({
            "decision": "hard_prohibited",
            "action": "push",
            "lane": null,
            "task": null,
            "source": "hard",
        })
    );
}

#[test]
fn approval_check_requires_human_exits_5_with_json() {
    let tmp = sandbox(None);
    let out = agm(
        tmp.path(),
        &[
            "approval",
            "check",
            "spawn_worker",
            "--lane",
            "lane-a",
            "--task",
            "task-a",
            "--json",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(5),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v,
        serde_json::json!({
            "decision": "requires_human",
            "action": "spawn_worker",
            "lane": "lane-a",
            "task": "task-a",
            "source": "none",
        })
    );
}

#[test]
fn approval_check_global_whitelist_exits_0() {
    let tmp = sandbox(None);
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[policy]\ndelegated_actions = [\"continue_review\"]\n",
    )
    .unwrap();
    let out = agm(
        tmp.path(),
        &["approval", "check", "  continue_review  ", "--json"],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "allowed");
    assert_eq!(v["action"], "continue_review");
    assert_eq!(v["source"], "global");
}

#[test]
fn approval_check_active_grant_exits_0_and_writes_nothing() {
    let tmp = sandbox(None);
    assert!(agm(tmp.path(), &["policy", "status"]).status.success());
    let actions_before = approval_action_count(tmp.path());
    let id = {
        let store =
            agmag::store::Store::open(&tmp.path().join("home/agm.db")).expect("open agm.db");
        store
            .add_approval_grant(&agmag::store::ApprovalGrant {
                lane: Some("lane-a".into()),
                task: Some("task-a".into()),
                action: "spawn_worker".into(),
                approved_by: "user".into(),
                approved_ms: 1,
                expires_ms: None,
                reason: "test".into(),
                ..Default::default()
            })
            .unwrap()
    };
    let out = agm(
        tmp.path(),
        &[
            "approval",
            "check",
            "spawn_worker",
            "--lane",
            "lane-a",
            "--task",
            "task-a",
            "--json",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "allowed");
    assert_eq!(v["source"], format!("grant:{id}"));
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    assert_eq!(store.approval_grants(false, 0).unwrap().len(), 1);
    assert_eq!(approval_action_count(tmp.path()), actions_before);
}

fn approval_action_count(tmp: &Path) -> i64 {
    let store = agmag::store::Store::open(&tmp.join("home/agm.db")).unwrap();
    store
        .conn()
        .query_row("SELECT COUNT(*) FROM actions", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn approval_check_refusals_write_no_action_log() {
    let tmp = sandbox(None);
    let before = approval_action_count(tmp.path());
    let out = agm(tmp.path(), &["approval", "check", "PUSH", "--json"]);
    assert_eq!(out.status.code(), Some(6));
    let out = agm(tmp.path(), &["approval", "check", "spawn_worker", "--json"]);
    assert_eq!(out.status.code(), Some(5));
    assert_eq!(approval_action_count(tmp.path()), before);
}

#[test]
fn approval_check_empty_action_fails() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["approval", "check", "  ", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("action"));
}

#[test]
fn approval_emit_failure_exits_1_not_swallowed() {
    let tmp = sandbox(None);
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[policy]\ndelegated_actions = [\"continue_review\"]\n",
    )
    .unwrap();
    // stdout là handle chỉ-đọc: ghi JSON phải trả Err thay vì panic, và lỗi đó không được nuốt.
    #[cfg(windows)]
    let handle = {
        let readonly = tmp.path().join("home/stdout-readonly.txt");
        fs::write(&readonly, b"x").unwrap();
        fs::File::open(&readonly).unwrap()
    };
    // Closing the reader leaves a valid stdout descriptor that fails writes with EPIPE.
    #[cfg(unix)]
    let handle = {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        writer
    };
    let status = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["approval", "check", "continue_review", "--json"])
        .env("AGM_HOME", tmp.path().join("home"))
        .env("AGM_CODEX_DIR", tmp.path().join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.path().join("claude"))
        .env("AGM_OPENCODE_DB", tmp.path().join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.path().join("agy"))
        .env_remove("AGM_RUN_ID")
        .stdout(Stdio::from(handle))
        .spawn()
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}

#[test]
fn approval_add_from_non_tty_is_refused_before_input_checks() {
    let tmp = sandbox(None);
    let out = agm(
        tmp.path(),
        &[
            "approval",
            "add",
            "lane-a",
            "task-a",
            "spawn_worker",
            "--expires-ms",
            "60000",
            "--json",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    // Không phải người (stdin/stdout không là TTY) → lỗi người gọi, chưa tới kiểm `--expires-ms`
    // (luật epoch ms được test ở actions_test::validate_expires_ms).
    assert!(err.contains("TTY"), "{err}");
    assert!(!err.contains("epoch"), "{err}");
}

#[test]
fn approval_check_mixed_case_hard_prohibited_exits_6() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["approval", "check", " PuSh\n", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(6),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "hard_prohibited");
    assert_eq!(v["action"], "push");
    assert_eq!(v["source"], "hard");
}

#[test]
fn approval_check_normalizes_action_lane_and_task() {
    let tmp = sandbox(None);
    assert!(agm(tmp.path(), &["policy", "status"]).status.success());
    {
        let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
        store
            .add_approval_grant(&agmag::store::ApprovalGrant {
                lane: Some("lane-a".into()),
                task: Some("task-a".into()),
                action: "spawn_worker".into(),
                approved_by: "user".into(),
                approved_ms: 1,
                expires_ms: None,
                reason: "test".into(),
                ..Default::default()
            })
            .unwrap();
    }
    let out = agm(
        tmp.path(),
        &[
            "approval",
            "check",
            " SPAWN_WORKER ",
            "--lane",
            " lane-a ",
            "--task",
            " task-a ",
            "--json",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "allowed");
    assert_eq!(v["action"], "spawn_worker");
    assert_eq!(v["lane"], "lane-a");
    assert_eq!(v["task"], "task-a");
}

/// Real git repo with one commit, for `workflow submit` (needs a HEAD to resolve).
fn workflow_repo(tmp: &Path) -> String {
    let repo = tmp.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@example.invalid"]);
    git(&["config", "user.name", "t"]);
    fs::write(repo.join("a.txt"), "1").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "init"]);
    repo.to_string_lossy().into_owned()
}

#[test]
fn gate_run_refused_in_headless_run() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let entry = "repo/lane";
    let out = agm_env(
        tmp.path(),
        &[
            "gate",
            "run",
            "--worktree",
            &repo,
            "--base",
            "HEAD",
            "--gates",
            "git --version",
            "--entry",
            entry,
        ],
        &[("AGM_RUN_ID", "run:1")],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("may not use 'gate run'"));
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    assert!(store.lane_receipt(entry).unwrap().is_none());
}

fn lane_gate_cli(tmp: &Path, repo: &str, base: &str, env: &[(&str, &str)]) -> Output {
    agm_env(
        tmp,
        &[
            "gate",
            "run",
            "--worktree",
            repo,
            "--base",
            base,
            "--gates",
            "git config --local agm.test-gate ran",
            "--entry",
            "repo/lane",
        ],
        env,
    )
}

fn register_gate_terminal(store: &agmag::store::Store, role: &str) {
    store
        .upsert_terminal(&agmag::store::TerminalRow {
            address: "t5".into(),
            role: Some(role.into()),
            state: "live".into(),
            created_ms: 1,
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn stop_when_not_running_exits_0() {
    let tmp = tempfile::tempdir().unwrap();
    let out = agm_env(tmp.path(), &["daemon", "stop"], &[]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "not running");
    assert!(!tmp.path().join("home").exists());
}

#[test]
fn daemon_stop_refused_for_worker_terminal() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");

    let out = agm_env(tmp.path(), &["daemon", "stop"], &[("HC_TERMINAL_ID", "t5")]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("worker terminals may not run agm daemon stop")
    );
    assert!(!tmp.path().join("home/daemon.stop").exists());
}

#[test]
fn interval_zero_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        vec!["daemon", "--interval", "0"],
        vec!["daemon", "--bg", "--interval", "0"],
        vec!["daemon", "restart", "--interval", "0"],
    ] {
        let out = agm_env(tmp.path(), &args, &[]);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("--interval must be >= 1"),
            "{out:?}"
        );
    }
    assert!(!tmp.path().join("home").exists());
}

#[test]
fn daemon_restart_refused_for_worker_terminal() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");
    let out = agm_env(
        tmp.path(),
        &["daemon", "restart"],
        &[("HC_TERMINAL_ID", "t5")],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("worker terminals may not run agm daemon restart"),
        "{out:?}"
    );
    assert!(!tmp.path().join("home/daemon.stop").exists());
    assert!(!tmp.path().join("home/daemon.log").exists());
}

#[test]
fn daemon_restart_refused_in_headless_run() {
    let tmp = tempfile::tempdir().unwrap();
    let out = agm_env(
        tmp.path(),
        &["daemon", "restart"],
        &[("AGM_RUN_ID", "run:999")],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("headless run"),
        "{out:?}"
    );
    assert!(!tmp.path().join("home").exists());
}

#[test]
fn daemon_bg_refused_for_worker_terminal() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");

    let out = agm_env(tmp.path(), &["daemon", "--bg"], &[("HC_TERMINAL_ID", "t5")]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("worker terminals may not run agm daemon --bg")
    );
    assert!(!tmp.path().join("home/daemon.log").exists());
}

#[test]
fn daemon_status_allowed_for_worker_terminal() {
    let tmp = sandbox(None);
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");

    let out = agm_env(
        tmp.path(),
        &["daemon", "status"],
        &[("HC_TERMINAL_ID", "t5")],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        json(&out),
        serde_json::json!({"running": false, "stale_pid": null})
    );
}

#[test]
fn daemon_mutations_refused_for_headless_runs() {
    let tmp = tempfile::tempdir().unwrap();
    for arg in ["--bg", "stop"] {
        let out = agm_env(tmp.path(), &["daemon", arg], &[("AGM_RUN_ID", "run:999")]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("headless run"),
            "{out:?}"
        );
    }
    assert!(!tmp.path().join("home").exists());
}

#[test]
fn gate_run_refused_for_worker_terminal() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "worker");

    let out = lane_gate_cli(tmp.path(), &repo, "HEAD", &[("HC_TERMINAL_ID", "t5")]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("worker terminals may not run agm gate run; report to BOT-CEO with agm send")
    );
    assert_eq!(gate_call_marker(&repo).status.code(), Some(1));
    assert!(store.lane_receipt("repo/lane").unwrap().is_none());
}

#[test]
fn gate_run_allowed_for_non_worker_terminal() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    register_gate_terminal(&store, "reviewer");

    let out = lane_gate_cli(tmp.path(), &repo, "HEAD", &[("HC_TERMINAL_ID", "t5")]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(gate_call_marker(&repo).status.success());
    assert_eq!(
        store.lane_receipt("repo/lane").unwrap().unwrap().gate_exit,
        0
    );
    let actor: String = store
        .conn()
        .query_row(
            "SELECT actor FROM actions WHERE kind = 'lane_gate'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(actor, "t5");
}

fn gate_call_marker(repo: &str) -> Output {
    Command::new("git")
        .args(["-C", repo, "config", "--local", "--get", "agm.test-gate"])
        .output()
        .unwrap()
}

#[test]
fn base_not_ancestor_is_refused() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let descendant = Command::new("git")
        .args([
            "-C",
            &repo,
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "descendant",
        ])
        .output()
        .unwrap();
    assert!(descendant.status.success(), "{descendant:?}");
    let base = String::from_utf8(descendant.stdout).unwrap();

    let out = lane_gate_cli(tmp.path(), &repo, base.trim(), &[]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("--base must be an ancestor of HEAD"));
    assert_eq!(gate_call_marker(&repo).status.code(), Some(1));
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    assert!(store.lane_receipt("repo/lane").unwrap().is_none());
}

#[test]
fn base_equal_head_is_allowed() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let out = lane_gate_cli(tmp.path(), &repo, "HEAD", &[]);
    let report = json(&out);
    assert_eq!(report["base_sha"], report["head_sha"]);
    assert_eq!(report["receipt_saved"], true);
}

#[test]
fn gate_run_cli_exit_codes() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let run = |base, gates, entry| {
        agm_env(
            tmp.path(),
            &[
                "gate",
                "run",
                "--worktree",
                &repo,
                "--base",
                base,
                "--gates",
                gates,
                "--entry",
                entry,
            ],
            &[],
        )
    };
    let entry = "repo/lane";
    let pass = run("HEAD", "git --version", entry);
    assert_eq!(pass.status.code(), Some(0), "{pass:?}");
    let report = json(&pass);
    assert_eq!(report["ok"], true);
    assert_eq!(report["receipt_saved"], true);
    assert!(report["output"].as_str().unwrap().contains("git version"));

    let fail = run("HEAD", "exit 1", entry);
    assert_eq!(fail.status.code(), Some(1), "{fail:?}");
    let report: Value = serde_json::from_slice(&fail.stdout).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(report["gate_exit"], 1);
    assert_eq!(report["receipt_saved"], true);

    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    let failed_receipt = store.lane_receipt(entry).unwrap().unwrap();
    for (base, gates, entry, message) in [
        ("HEAD", "git --version", "invalid", "invalid entry"),
        ("HEAD", "", entry, "--gates"),
        ("HEAD", " ; ; ", entry, "--gates"),
        ("missing-base", "git --version", entry, "--base"),
    ] {
        let out = run(base, gates, entry);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(message));
        assert!(out.stdout.is_empty());
    }

    fs::write(Path::new(&repo).join("a.txt"), "dirty").unwrap();
    let dirty = run("HEAD", "git --version", entry);
    assert_eq!(dirty.status.code(), Some(2), "{dirty:?}");
    assert!(String::from_utf8_lossy(&dirty.stderr).contains("worktree is dirty"));
    assert!(dirty.stdout.is_empty());
    assert_eq!(store.lane_receipt(entry).unwrap(), Some(failed_receipt));
}

#[test]
fn cli_workflow_submit_ls_show_cancel() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[workflow]\ndefault_gate = 'git --version'\n",
    )
    .unwrap();
    let submit = json(&agm_env(
        tmp.path(),
        &[
            "workflow",
            "submit",
            "abc",
            "--repo",
            &repo,
            "--gate",
            "git --version",
            "--json",
        ],
        &[],
    ));
    assert_eq!(submit["task_id"], "abc");
    assert_eq!(submit["state"], "queued");

    let rows = json(&agm_env(tmp.path(), &["workflow", "ls", "--json"], &[]));
    assert_eq!(rows.as_array().unwrap().len(), 1);

    let shown = json(&agm_env(
        tmp.path(),
        &["workflow", "show", "abc", "--json"],
        &[],
    ));
    assert_eq!(shown["gate_cmd"], "git --version");

    let out = agm_env(tmp.path(), &["workflow", "cancel", "abc"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let rows = json(&agm_env(tmp.path(), &["workflow", "ls", "--json"], &[]));
    assert!(rows.as_array().unwrap().is_empty());
    let rows = json(&agm_env(
        tmp.path(),
        &["workflow", "ls", "--all", "--json"],
        &[],
    ));
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["state"], "cancelled");
}

#[test]
fn cli_workflow_resume_help_lists_extra_round() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["workflow", "resume", "--help"]);
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(help.contains("--extra-round"), "{help}");
}

#[test]
fn cli_workflow_resume_rejects_queued() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[workflow]\ndefault_gate = 'git --version'\n",
    )
    .unwrap();
    let submitted = agm_env(
        tmp.path(),
        &[
            "workflow",
            "submit",
            "abc",
            "--repo",
            &repo,
            "--gate",
            "git --version",
            "--json",
        ],
        &[],
    );
    assert!(
        submitted.status.success(),
        "{}",
        String::from_utf8_lossy(&submitted.stderr)
    );
    let out = agm_env(tmp.path(), &["workflow", "resume", "abc"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("abc"), "{err}");
}

#[test]
fn cli_workflow_submit_from_non_tty_rejects_unlisted_gate() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    let out = agm_env(
        tmp.path(),
        &[
            "workflow",
            "submit",
            "abc",
            "--repo",
            &repo,
            "--gate",
            "echo custom",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("gate command not allow-listed for agent callers: echo custom"),
        "{err}"
    );
    let rows = json(&agm_env(
        tmp.path(),
        &["workflow", "ls", "--all", "--json"],
        &[],
    ));
    assert!(rows.as_array().unwrap().is_empty());
}

#[test]
fn cli_workflow_submit_rejects_prose_gate() {
    let tmp = sandbox(None);
    let repo = workflow_repo(tmp.path());
    fs::write(
        tmp.path().join("home/providers.toml"),
        "[workflow]\ngate_allow = ['Run the checks']\n",
    )
    .unwrap();
    let out = agm_env(
        tmp.path(),
        &[
            "workflow",
            "submit",
            "abc",
            "--repo",
            &repo,
            "--gate",
            "Run the checks",
            "--json",
        ],
        &[],
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("gate command not found: Run the checks"),
        "{err}"
    );
    let rows = json(&agm_env(
        tmp.path(),
        &["workflow", "ls", "--all", "--json"],
        &[],
    ));
    assert!(rows.as_array().unwrap().is_empty());
}

#[test]
fn cli_sys_check_human_output_without_json() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["sys", "--check", "--samples", "1"]);
    let code = out.status.code().expect("exit code");
    assert!(
        code == 0 || code == 7,
        "unexpected exit {code}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("ok") || stdout.starts_with("busy:"),
        "expected human verdict, got: {stdout}"
    );
}

#[test]
fn cli_sys_unavailable_wsl_is_separate_from_host_pressure() {
    let tmp = sandbox(None);
    let home = tmp.path().join("home");
    fs::write(
        home.join("providers.toml"),
        "[accounts.wsl]\nenv='wsl'\ndistro='Offline'\n",
    )
    .unwrap();
    for json in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_agm"));
        if json {
            cmd.arg("--json");
        }
        let out = cmd
            .args(["sys", "--check", "--samples", "1"])
            .env("AGM_HOME", &home)
            .env("AGM_WSL_BIN", tmp.path().join("missing-wsl"))
            .output()
            .unwrap();
        assert!(matches!(out.status.code(), Some(0 | 7)));
        if json {
            let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(payload["wsl"][0]["account"], "wsl");
            assert_eq!(payload["wsl"][0]["distro"], "Offline");
            assert!(!payload["wsl"][0]["warnings"].as_array().unwrap().is_empty());
            assert_eq!(
                payload["busy"].as_array().unwrap().is_empty(),
                out.status.success()
            );
        } else {
            assert!(String::from_utf8_lossy(&out.stdout).contains("WSL wsl (Offline): warn"));
        }
    }
}

#[test]
fn cli_sys_check_json_shape() {
    let tmp = sandbox(None);
    let out = agm(tmp.path(), &["sys", "--check", "--json", "--samples", "1"]);
    let code = out.status.code().expect("exit code");
    assert!(
        code == 0 || code == 7,
        "unexpected exit {code}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let expected = if code == 7 { "busy" } else { "ok" };
    assert_eq!(v["status"], expected);
    assert_eq!(!v["busy"].as_array().unwrap().is_empty(), code == 7);
    assert!(v["warnings"].is_array());
    assert!(v["ram_pct"].is_null() || v["ram_pct"].is_f64());
    assert!(v["cpu_avg_pct"].is_null() || v["cpu_avg_pct"].is_f64());
    assert_eq!(v["cpu_samples"], 1);
}

#[test]
fn ratchet_report_cli_json_and_exit_codes() {
    let tmp = sandbox(None);
    let reviews = tmp.path().join("reviews");
    fs::create_dir_all(&reviews).unwrap();
    fs::write(reviews.join("a-1.md"), "class: spec\n").unwrap();
    let dir = reviews.to_str().unwrap();

    // Piped stdout means JSON by default.
    let out = agm(tmp.path(), &["ratchet", "report", dir]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["reviews_scanned"], 1);
    assert_eq!(v["threshold"], 2);
    assert_eq!(v["classes"][0]["class"], "spec");

    let missing = tmp.path().join("no-such-reviews");
    let out = agm(
        tmp.path(),
        &["ratchet", "report", missing.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2));
    let err: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(err["error"].as_str().unwrap().contains("no-such-reviews"));

    let out = agm(tmp.path(), &["ratchet", "report", dir, "--threshold", "0"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn ratchet_counts_every_review_class() {
    use agmag::branches::REVIEW_CLASSES;

    let tmp = sandbox(None);
    let reviews = tmp.path().join("reviews");
    fs::create_dir_all(&reviews).unwrap();
    let body: String = REVIEW_CLASSES
        .iter()
        .map(|tag| format!("class: {tag}\n"))
        .collect();
    fs::write(reviews.join("a-1.md"), body).unwrap();

    let out = agm(
        tmp.path(),
        &["ratchet", "report", reviews.to_str().unwrap()],
    );
    let report = json(&out);
    assert_eq!(report["reviews_scanned"], 1);
    let classes = report["classes"].as_array().unwrap();
    assert_eq!(classes.len(), REVIEW_CLASSES.len());
    for tag in REVIEW_CLASSES {
        assert!(
            classes
                .iter()
                .any(|entry| entry["class"] == *tag && entry["count"] == 1),
            "expected one count for {tag}: {report}"
        );
    }
}

#[test]
fn ratchet_report_runs_without_agm_home() {
    let tmp = sandbox(None);
    let reviews = tmp.path().join("reviews");
    fs::create_dir_all(&reviews).unwrap();
    fs::write(reviews.join("a-1.md"), "class: spec\n").unwrap();
    let missing_home = tmp.path().join("home-that-does-not-exist");
    let out = agm_env(
        tmp.path(),
        &["ratchet", "report", reviews.to_str().unwrap()],
        &[("AGM_HOME", missing_home.to_str().unwrap())],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["reviews_scanned"], 1);
}

fn compile_fake_bin(dir: &Path, name: &str, src: &str) -> std::path::PathBuf {
    let source = dir.join(format!("{name}.rs"));
    let bin = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    fs::write(&source, src).unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg(&source)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "rustc failed for {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    bin
}

fn build_quota_toggle_fake_bins(
    dir: &Path,
) -> (
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let log_file = dir.join("fake-calls.log");
    let wsl_bin = compile_fake_bin(
        dir,
        "fake-wsl-toggle",
        r##"
use std::{env, fs::OpenOptions, io::{self, BufRead, Write}, process};
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.join(" ");
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "wsl|{cmd}")?;
    }
    if cmd.contains("agy --print /usage") {
        println!("{}", r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.85,"reset_time":"2026-12-29T12:00:00Z"}]}]}}}"#);
        return Ok(());
    }
    if cmd.contains("codex app-server --stdio") {
        if env::var("FAKE_WSL_CODEX_FAIL").as_deref() == Ok("1") {
            eprintln!("wsl codex network error");
            process::exit(1);
        }
        let mut lines = io::stdin().lock().lines();
        let _ = lines.next().transpose()?;
        println!("{}", r#"{"id":1,"result":{}}"#);
        io::stdout().flush()?;
        let _ = lines.next().transpose()?;
        println!("{}", r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":11,"windowDurationMins":300,"resetsAt":1895005000},"secondary":{"usedPercent":7,"windowDurationMins":10080,"resetsAt":1895600000}}}}"#);
        io::stdout().flush()?;
        return Ok(());
    }
    // Scan/home helper invocations (e.g. printf HOME) return an empty Linux path cleanly.
    if cmd.contains("HOME") {
        println!("/home/fake");
    }
    Ok(())
}
"##,
    );
    let opencode_bin = compile_fake_bin(
        dir,
        "fake-opencode-toggle",
        r##"
use std::{env, fs::OpenOptions, io::{self, Write}, process};
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "opencode|{}", args.join(" "))?;
    }
    if env::var("FAKE_OPENCODE_FAIL").as_deref() == Ok("1") {
        eprintln!("opencode network error");
        process::exit(1);
    }
    if env::var("FAKE_OPENCODE_EMPTY").as_deref() == Ok("1") {
        println!(r#"{{"data":null}}"#);
        return Ok(());
    }
    println!(r#"{{"data":{{"go":{{"rolling":{{"percent":12,"limited":false,"resetsAt":1895156077000}},"weekly":{{"percent":25,"limited":false,"resetsAt":1895392000000}},"monthly":{{"percent":10,"limited":false,"resetsAt":1897728748000}}}}}}}}"#);
    Ok(())
}
"##,
    );
    let codex_bin = compile_fake_bin(
        dir,
        "fake-codex-toggle",
        r##"
use std::{env, fs::OpenOptions, io::{self, BufRead, Write}};
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "codex|{}", args.join(" "))?;
    }
    let mut lines = io::stdin().lock().lines();
    let _ = lines.next().transpose()?;
    println!("{}", r#"{"id":1,"result":{}}"#);
    io::stdout().flush()?;
    let _ = lines.next().transpose()?;
    println!("{}", r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":33,"windowDurationMins":300,"resetsAt":1895005000}}}}"#);
    io::stdout().flush()?;
    Ok(())
}
"##,
    );
    let agy_bin = compile_fake_bin(
        dir,
        "fake-agy-toggle",
        r##"
use std::{env, fs::OpenOptions, io::{self, Write}};
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "agy|{}", args.join(" "))?;
    }
    println!("{}", r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.9,"reset_time":"2026-12-29T12:00:00Z"}]}]}}}"#);
    Ok(())
}
"##,
    );
    (log_file, wsl_bin, opencode_bin, codex_bin, agy_bin)
}

#[test]
fn quota_disable_enable_cli_permissions_flags_and_targeted_refresh() {
    let tmp = sandbox(None);
    let bins_dir = tmp.path().join("bins");
    fs::create_dir_all(&bins_dir).unwrap();
    let (log_file, wsl_bin, opencode_bin, codex_bin, agy_bin) =
        build_quota_toggle_fake_bins(&bins_dir);

    let wsl_codex_dir = tmp.path().join("wsl-codex");
    let wsl_agy_dir = tmp.path().join("wsl-agy");
    fs::create_dir_all(&wsl_codex_dir).unwrap();
    fs::create_dir_all(&wsl_agy_dir).unwrap();
    let cfg_path = tmp.path().join("home/providers.toml");
    fs::write(
        &cfg_path,
        format!(
            r#"
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]
agy_dir = {:?}
codex_dir = {:?}

[policy]
quota_retire_days = 8
opencode_quota_poll_min = 0
codex_quota_poll_min = 15
"#,
            wsl_agy_dir.to_string_lossy(),
            wsl_codex_dir.to_string_lossy(),
        ),
    )
    .unwrap();

    // Seed quota rows (including retired row for opencode-go to check retired footer suppression).
    let store = agmag::store::Store::open(&tmp.path().join("home/agm.db")).unwrap();
    seed_cli_quota(&store, "opencode-go", 300, 60_000);
    seed_cli_quota(&store, "opencode-go", 43200, 12 * DAY_MS);
    seed_cli_quota(&store, "codex@wsl", 300, 60_000);
    seed_cli_quota(&store, "codex", 300, 60_000);
    seed_cli_quota(&store, "agy-gemini@wsl", 300, 60_000);

    let base_env: Vec<(&str, String)> = vec![
        ("FAKE_CALL_LOG", log_file.to_string_lossy().into_owned()),
        ("AGM_WSL_BIN", wsl_bin.to_string_lossy().into_owned()),
        (
            "AGM_OPENCODE_BIN",
            opencode_bin.to_string_lossy().into_owned(),
        ),
        ("AGM_CODEX_BIN", codex_bin.to_string_lossy().into_owned()),
        ("AGM_AGY_BIN", agy_bin.to_string_lossy().into_owned()),
    ];
    let run_cli = |args: &[&str], extra: &[(&str, &str)]| -> Output {
        let mut envs: Vec<(&str, &str)> = base_env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        envs.extend_from_slice(extra);
        agm_env(tmp.path(), args, &envs)
    };
    let read_calls = || -> Vec<String> {
        fs::read_to_string(&log_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    };
    let clear_calls = || {
        let _ = fs::remove_file(&log_file);
    };

    // 1. Worker terminal and headless runs are refused.
    register_gate_terminal(&store, "worker");
    for sub in ["disable", "enable"] {
        let out = run_cli(&["quota", sub, "opencode-go"], &[("HC_TERMINAL_ID", "t5")]);
        assert_eq!(out.status.code(), Some(1), "{sub} worker: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("worker terminals may not run"),
            "{sub}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = run_cli(&["quota", sub, "opencode-go"], &[("AGM_RUN_ID", "run:1")]);
        assert_eq!(out.status.code(), Some(1), "{sub} headless: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(&format!("may not use 'quota {sub}'")),
            "{sub}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 2. Ambiguous flag combinations with --refresh or --account are rejected.
    for bad_args in [
        &["quota", "--refresh", "disable", "opencode-go"][..],
        &["quota", "disable", "opencode-go", "--refresh"][..],
        &["quota", "--account", "wsl", "enable", "codex@wsl"][..],
        &["quota", "enable", "codex@wsl", "--account", "wsl"][..],
    ] {
        let out = run_cli(bad_args, &[]);
        assert!(!out.status.success(), "must reject {bad_args:?}");
    }

    // 3. Invalid provider names fail without touching config or calling any fake bin.
    let cfg_before = fs::read(&cfg_path).unwrap();
    for bad in [
        "codex-wsl",
        "opencode",
        "claude",
        "agy-gemini@wsl",
        "codex@nope",
    ] {
        let out = run_cli(&["quota", "disable", bad], &[]);
        assert_eq!(out.status.code(), Some(1), "{bad}");
    }
    assert_eq!(fs::read(&cfg_path).unwrap(), cfg_before);
    assert!(read_calls().is_empty());

    // 4. Disable opencode-go and codex@wsl; repeat is idempotent (no rewrite, no calls).
    let out = run_cli(&["quota", "disable", "opencode-go", "--json"], &[]);
    assert_eq!(
        json(&out),
        serde_json::json!({
            "provider": "opencode-go",
            "disabled": true,
            "changed": true,
            "refresh": "skipped"
        })
    );
    let after_first = fs::read(&cfg_path).unwrap();
    let out_repeat = run_cli(&["quota", "disable", "opencode-go", "--json"], &[]);
    assert_eq!(
        json(&out_repeat),
        serde_json::json!({
            "provider": "opencode-go",
            "disabled": true,
            "changed": false,
            "refresh": "skipped"
        })
    );
    assert_eq!(fs::read(&cfg_path).unwrap(), after_first);

    let out = run_cli(&["quota", "disable", "codex@wsl"], &[]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("disabled quota provider codex@wsl"));
    assert!(read_calls().is_empty());

    // 5. CLI text, JSON, and retired footer all hide disabled providers; rows stay in SQLite.
    let list_json = json(&run_cli(&["quota", "--json"], &[]));
    let listed_providers: Vec<&str> = list_json
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["provider"].as_str().unwrap())
        .collect();
    assert!(!listed_providers.contains(&"opencode-go"));
    assert!(!listed_providers.contains(&"codex@wsl"));
    assert!(listed_providers.contains(&"codex"));
    assert!(listed_providers.contains(&"agy-gemini@wsl"));
    let list_text = run_cli(&["quota"], &[]);
    let text_stdout = String::from_utf8_lossy(&list_text.stdout);
    assert!(!text_stdout.contains("opencode-go"), "{text_stdout}");
    assert!(!text_stdout.contains("codex@wsl"), "{text_stdout}");
    assert!(!text_stdout.contains("hidden (no data"), "{text_stdout}");
    assert_eq!(quota_count(&store, "opencode-go"), 2);
    assert_eq!(quota_count(&store, "codex@wsl"), 1);

    // 6. `quota --account wsl --refresh` calls Agy WSL, NOT Codex WSL, NOT win Codex/Go.
    clear_calls();
    let out = run_cli(&["quota", "--account", "wsl", "--refresh", "--json"], &[]);
    assert!(out.status.success(), "{out:?}");
    let calls = read_calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("wsl|") && c.contains("agy --print /usage")),
        "must still refresh agy@wsl: {calls:?}"
    );
    assert!(
        calls.iter().all(|c| !c.contains("codex app-server")),
        "must not poll disabled codex@wsl: {calls:?}"
    );
    assert!(
        calls.iter().all(|c| !c.starts_with("codex|")
            && !c.starts_with("opencode|")
            && !c.starts_with("agy|")),
        "account=wsl refresh must not touch local tools: {calls:?}"
    );

    // 7. `quota enable codex@wsl` runs one-shot refresh ONLY for codex@wsl; repeat is no-op.
    clear_calls();
    let out = run_cli(&["quota", "enable", "codex@wsl", "--json"], &[]);
    let v = json(&out);
    assert_eq!(v["provider"], "codex@wsl");
    assert_eq!(v["disabled"], false);
    assert_eq!(v["changed"], true);
    assert_eq!(v["refresh"], "ok");
    let calls = read_calls();
    let wsl_codex_calls = calls
        .iter()
        .filter(|c| c.starts_with("wsl|") && c.contains("codex app-server"))
        .count();
    assert_eq!(wsl_codex_calls, 1, "{calls:?}");
    assert!(
        calls.iter().all(|c| !c.starts_with("codex|")
            && !c.starts_with("opencode|")
            && !c.contains("agy --print")),
        "enabling codex@wsl must not call win codex, opencode-go, or agy: {calls:?}"
    );

    clear_calls();
    let out_repeat = run_cli(&["quota", "enable", "codex@wsl", "--json"], &[]);
    assert_eq!(
        json(&out_repeat),
        serde_json::json!({
            "provider": "codex@wsl",
            "disabled": false,
            "changed": false,
            "refresh": "skipped"
        })
    );
    assert!(read_calls().is_empty());

    // 8. Enable opencode-go when fetch FAILS: exits 1, stdout is pure JSON, state saved, old row kept.
    clear_calls();
    let old_ts: i64 = store
        .conn()
        .query_row(
            "SELECT MAX(ts_ms) FROM quota WHERE provider = 'opencode-go'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let out_fail = run_cli(
        &["quota", "enable", "opencode-go", "--json"],
        &[("FAKE_OPENCODE_FAIL", "1")],
    );
    assert_eq!(out_fail.status.code(), Some(1), "{out_fail:?}");
    let fail_json: Value = serde_json::from_slice(&out_fail.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout must be pure JSON ({e}): {:?}",
            String::from_utf8_lossy(&out_fail.stdout)
        )
    });
    assert_eq!(fail_json["provider"], "opencode-go");
    assert_eq!(fail_json["disabled"], false);
    assert_eq!(fail_json["changed"], true);
    assert_eq!(fail_json["refresh"], "failed");
    assert!(
        String::from_utf8_lossy(&out_fail.stderr).contains("state saved"),
        "stderr must indicate enabled state was saved: {}",
        String::from_utf8_lossy(&out_fail.stderr)
    );
    // Config kept enabled, old SQLite row age preserved (no fake 100% row, no forget).
    let cfg_now = agmag::config::Config::load(&cfg_path).unwrap();
    assert!(!cfg_now.policy.quota_disabled("opencode-go"));
    let ts_after_fail: i64 = store
        .conn()
        .query_row(
            "SELECT MAX(ts_ms) FROM quota WHERE provider = 'opencode-go'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ts_after_fail, old_ts);
    assert_eq!(quota_count(&store, "opencode-go"), 2);

    // 9. Disable & re-enable opencode-go with poll_min=0: runs one-shot refresh and prints auto-poll-off note.
    assert!(
        run_cli(&["quota", "disable", "opencode-go"], &[])
            .status
            .success()
    );
    clear_calls();
    let out_zero = run_cli(&["quota", "enable", "opencode-go"], &[]);
    assert!(out_zero.status.success(), "{out_zero:?}");
    let zero_text = String::from_utf8_lossy(&out_zero.stdout);
    assert!(
        zero_text.contains("enabled quota provider opencode-go (refreshed)"),
        "{zero_text}"
    );
    assert!(
        zero_text.contains("automatic polling is off"),
        "{zero_text}"
    );
    assert_eq!(
        read_calls()
            .iter()
            .filter(|c| c.starts_with("opencode|"))
            .count(),
        1
    );

    // 10. Empty valid response (`{"data":null}`) reports clearly that no data was returned yet.
    assert!(
        run_cli(&["quota", "disable", "opencode-go"], &[])
            .status
            .success()
    );
    let out_empty = run_cli(
        &["quota", "enable", "opencode-go"],
        &[("FAKE_OPENCODE_EMPTY", "1")],
    );
    assert!(out_empty.status.success(), "{out_empty:?}");
    assert!(
        String::from_utf8_lossy(&out_empty.stdout).contains("no quota data returned yet"),
        "{}",
        String::from_utf8_lossy(&out_empty.stdout)
    );
}

#[test]
fn daemon_and_cli_shared_home_respect_hot_toggled_disabled_providers() {
    let tmp = sandbox(None);
    let bins_dir = tmp.path().join("bins");
    fs::create_dir_all(&bins_dir).unwrap();
    let (log_file, wsl_bin, opencode_bin, codex_bin, agy_bin) =
        build_quota_toggle_fake_bins(&bins_dir);
    let hc_bin = compile_fake_bin(
        &bins_dir,
        "fake-hc-daemon",
        r#"
use std::{env, thread, time::Duration};
fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "events") {
        thread::sleep(Duration::from_secs(30));
    } else if args.iter().any(|a| a == "ls") {
        println!("[]");
    }
}
"#,
    );

    let wsl_codex_dir = tmp.path().join("wsl-codex");
    let wsl_agy_dir = tmp.path().join("wsl-agy");
    fs::create_dir_all(&wsl_codex_dir).unwrap();
    fs::create_dir_all(&wsl_agy_dir).unwrap();
    let cfg_path = tmp.path().join("home/providers.toml");
    fs::write(
        &cfg_path,
        format!(
            r#"
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]
agy_dir = {:?}
codex_dir = {:?}

[policy]
agy_quota_poll_min = 0
codex_quota_poll_min = 1
opencode_quota_poll_min = 1
disabled_quota_providers = ["codex@wsl", "opencode-go"]
"#,
            wsl_agy_dir.to_string_lossy(),
            wsl_codex_dir.to_string_lossy(),
        ),
    )
    .unwrap();

    let mut daemon = Command::new(env!("CARGO_BIN_EXE_agm"))
        .args(["daemon", "--interval", "1"])
        .env("AGM_HOME", tmp.path().join("home"))
        .env("AGM_CODEX_DIR", tmp.path().join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.path().join("claude"))
        .env("AGM_OPENCODE_DB", tmp.path().join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.path().join("agy"))
        .env("AGM_HC_BIN", &hc_bin)
        .env("AGM_WSL_BIN", &wsl_bin)
        .env("AGM_OPENCODE_BIN", &opencode_bin)
        .env("AGM_CODEX_BIN", &codex_bin)
        .env("AGM_AGY_BIN", &agy_bin)
        .env("FAKE_CALL_LOG", &log_file)
        .env_remove("AGM_RUN_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // Wait until daemon runs its first poll tick for local codex.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut saw_win_codex = false;
    while std::time::Instant::now() < deadline {
        let log = fs::read_to_string(&log_file).unwrap_or_default();
        if log.lines().any(|l| l.starts_with("codex|")) {
            saw_win_codex = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(saw_win_codex, "daemon should poll local codex");

    // Disabled providers must NOT have been polled by daemon.
    let log_before = fs::read_to_string(&log_file).unwrap_or_default();
    assert!(
        log_before
            .lines()
            .all(|l| !l.contains("codex app-server") && !l.starts_with("opencode|")),
        "daemon must not poll disabled codex@wsl or opencode-go: {log_before}"
    );

    // Manually edit TOML to enable opencode-go: daemon hot-reloads on next tick and polls opencode-go.
    let updated = fs::read_to_string(&cfg_path)
        .unwrap()
        .replace(r#"["codex@wsl", "opencode-go"]"#, r#"["codex@wsl"]"#);
    fs::write(&cfg_path, updated).unwrap();
    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut saw_opencode = false;
    while std::time::Instant::now() < deadline2 {
        let log = fs::read_to_string(&log_file).unwrap_or_default();
        if log.lines().any(|l| l.starts_with("opencode|")) {
            saw_opencode = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        saw_opencode,
        "daemon must hot-reload enabled opencode-go and poll it"
    );
    let log_after = fs::read_to_string(&log_file).unwrap_or_default();
    assert!(
        log_after.lines().all(|l| !l.contains("codex app-server")),
        "codex@wsl must stay disabled: {log_after}"
    );

    // Stop daemon cleanly.
    let stop_out = agm(tmp.path(), &["daemon", "stop", "--timeout", "10"]);
    assert!(
        stop_out.status.success(),
        "daemon stop failed: {}",
        String::from_utf8_lossy(&stop_out.stderr)
    );
    let _ = daemon.wait();
}
