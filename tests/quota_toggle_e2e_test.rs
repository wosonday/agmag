//! A6 end-to-end acceptance simulation for `[policy].disabled_quota_providers`.
//!
//! Mirrors the real machine setup (`opencode_quota_poll_min = 0`, `quota_retire_days = 8`,
//! `accounts.wsl` on `Ubuntu-D`) inside a temporary `AGM_HOME` with fake binaries, a live daemon,
//! and shared `QuotaPolicyReloader` instances representing open TUI and Board views.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use agmag::board::{self, state::BoardState, theme::ThemeName};
use agmag::config::QuotaPolicyReloader;
use agmag::dashboard::{self, Section, render_view};
use agmag::model::{QuotaSnapshot, QuotaWindow};
use agmag::project::RootCache;
use agmag::store::Store;
use serde_json::Value;

const DAY_MS: i64 = 86_400_000;

fn compile_fake(dir: &Path, name: &str, src: &str) -> PathBuf {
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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn run_agm(home: &Path, dirs: &EnvDirs, args: &[&str], extra: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agm"));
    cmd.args(args)
        .env("AGM_HOME", home)
        .env("AGM_CODEX_DIR", &dirs.codex_dir)
        .env("AGM_CLAUDE_DIR", &dirs.claude_dir)
        .env("AGM_OPENCODE_DB", &dirs.opencode_db)
        .env("AGM_AGY_DIR", &dirs.agy_dir)
        .env("AGM_HC_BIN", &dirs.hc_bin)
        .env("AGM_WSL_BIN", &dirs.wsl_bin)
        .env("AGM_OPENCODE_BIN", &dirs.opencode_bin)
        .env("AGM_CODEX_BIN", &dirs.codex_bin)
        .env("AGM_AGY_BIN", &dirs.agy_bin)
        .env("FAKE_CALL_LOG", &dirs.call_log)
        .env_remove("AGM_RUN_ID")
        .env_remove("HC_TERMINAL_ID");
    for (k, v) in extra {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

struct EnvDirs {
    codex_dir: PathBuf,
    claude_dir: PathBuf,
    opencode_db: PathBuf,
    agy_dir: PathBuf,
    hc_bin: PathBuf,
    wsl_bin: PathBuf,
    opencode_bin: PathBuf,
    codex_bin: PathBuf,
    agy_bin: PathBuf,
    call_log: PathBuf,
}

fn read_calls(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

struct DaemonGuard(std::process::Child);

impl DaemonGuard {
    fn wait_exit(mut self) {
        let _ = self.0.wait();
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn spawn_daemon(home: &Path, dirs: &EnvDirs) -> DaemonGuard {
    DaemonGuard(
        Command::new(env!("CARGO_BIN_EXE_agm"))
            .args(["daemon", "--interval", "1"])
            .env("AGM_HOME", home)
            .env("AGM_CODEX_DIR", &dirs.codex_dir)
            .env("AGM_CLAUDE_DIR", &dirs.claude_dir)
            .env("AGM_OPENCODE_DB", &dirs.opencode_db)
            .env("AGM_AGY_DIR", &dirs.agy_dir)
            .env("AGM_HC_BIN", &dirs.hc_bin)
            .env("AGM_WSL_BIN", &dirs.wsl_bin)
            .env("AGM_OPENCODE_BIN", &dirs.opencode_bin)
            .env("AGM_CODEX_BIN", &dirs.codex_bin)
            .env("AGM_AGY_BIN", &dirs.agy_bin)
            .env("FAKE_CALL_LOG", &dirs.call_log)
            .env_remove("AGM_RUN_ID")
            .env_remove("HC_TERMINAL_ID")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    )
}

#[test]
fn a6_full_lifecycle_simulation_with_daemon_tui_board_and_restart() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let bins = tmp.path().join("bins");
    let wsl_agy_dir = tmp.path().join("wsl-agy");
    let wsl_codex_dir = tmp.path().join("wsl-codex");
    for d in [&home, &bins, &wsl_agy_dir, &wsl_codex_dir] {
        fs::create_dir_all(d)?;
    }

    let dirs = EnvDirs {
        codex_dir: tmp.path().join("codex"),
        claude_dir: tmp.path().join("claude"),
        opencode_db: tmp.path().join("opencode.db"),
        agy_dir: tmp.path().join("agy"),
        call_log: tmp.path().join("calls.log"),
        hc_bin: compile_fake(
            &bins,
            "a6-hc",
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
        ),
        wsl_bin: compile_fake(
            &bins,
            "a6-wsl",
            r##"
use std::{env, fs::OpenOptions, io::{self, BufRead, Write}};
fn main() -> io::Result<()> {
    let cmd = env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "wsl|{cmd}")?;
    }
    if cmd.contains("agy --print /usage") {
        println!("{}", r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.9,"reset_time":"2026-12-29T12:00:00Z"}]}]}}}"#);
    } else if cmd.contains("codex app-server --stdio") {
        let mut lines = io::stdin().lock().lines();
        let _ = lines.next().transpose()?;
        println!("{}", r#"{"id":1,"result":{}}"#);
        io::stdout().flush()?;
        let _ = lines.next().transpose()?;
        println!("{}", r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":14,"windowDurationMins":300,"resetsAt":1895005000},"secondary":{"usedPercent":9,"windowDurationMins":10080,"resetsAt":1895600000}}}}"#);
        io::stdout().flush()?;
    }
    Ok(())
}
"##,
        ),
        opencode_bin: compile_fake(
            &bins,
            "a6-opencode",
            r##"
use std::{env, fs::OpenOptions, io::{self, Write}};
fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "opencode|{args}")?;
    }
    println!(r#"{{"data":{{"go":{{"rolling":{{"percent":18,"limited":false,"resetsAt":1895156077000}},"weekly":{{"percent":30,"limited":false,"resetsAt":1895392000000}},"monthly":{{"percent":15,"limited":false,"resetsAt":1897728748000}}}}}}}}"#);
    Ok(())
}
"##,
        ),
        codex_bin: compile_fake(
            &bins,
            "a6-codex",
            r##"
use std::{env, fs::OpenOptions, io::{self, BufRead, Write}};
fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "codex|{args}")?;
    }
    let mut lines = io::stdin().lock().lines();
    let _ = lines.next().transpose()?;
    println!("{}", r#"{"id":1,"result":{}}"#);
    io::stdout().flush()?;
    let _ = lines.next().transpose()?;
    println!("{}", r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":21,"windowDurationMins":300,"resetsAt":1895005000}}}}"#);
    io::stdout().flush()?;
    Ok(())
}
"##,
        ),
        agy_bin: compile_fake(
            &bins,
            "a6-agy",
            r##"
use std::{env, fs::OpenOptions, io::{self, Write}};
fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Ok(log) = env::var("FAKE_CALL_LOG") {
        let mut f = OpenOptions::new().create(true).append(true).open(log)?;
        writeln!(f, "agy|{args}")?;
    }
    println!("{}", r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.8,"reset_time":"2026-12-29T12:00:00Z"}]}]}}}"#);
    Ok(())
}
"##,
        ),
    };
    for d in [&dirs.codex_dir, &dirs.claude_dir, &dirs.agy_dir] {
        fs::create_dir_all(d)?;
    }

    // Machine-like config: opencode_quota_poll_min = 0, quota_retire_days = 8.
    let cfg_path = home.join("providers.toml");
    fs::write(
        &cfg_path,
        format!(
            r#"
# A6 simulation config
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]
agy_dir = {:?}
codex_dir = {:?}

[policy]
quota_retire_days = 8
opencode_quota_poll_min = 0
codex_quota_poll_min = 1
agy_quota_poll_min = 0
"#,
            wsl_agy_dir.to_string_lossy(),
            wsl_codex_dir.to_string_lossy(),
        ),
    )?;

    // Seed initial quota rows across all providers + a retired row (>8d) for opencode-go.
    let store = Store::open(&home.join("agm.db"))?;
    let t0 = now_ms();
    let resets = t0 / 1_000 + 3_600;
    for (prov, mins, age) in [
        ("opencode-go", 300, 60_000),
        ("opencode-go", 43200, 10 * DAY_MS),
        ("codex@wsl", 300, 60_000),
        ("codex", 300, 60_000),
        ("agy-gemini@wsl", 300, 60_000),
    ] {
        store.insert_quota(&QuotaSnapshot {
            provider: prov.into(),
            ts_ms: t0 - age,
            windows: vec![QuotaWindow {
                window_minutes: mins,
                used_percent: 25.0,
                resets_at_s: resets,
            }],
        })?;
    }
    store.set_setting("quota_limited:opencode-go:300", "1")?;

    // Open live TUI reloader, Board reloader, and live daemon.
    let mut tui_reloader = QuotaPolicyReloader::load(cfg_path.clone())?;
    let mut board_reloader = QuotaPolicyReloader::load(cfg_path.clone())?;
    let mut board_cache = RootCache::new();
    let mut board_state = BoardState::new(None, ThemeName::default());
    let daemon = spawn_daemon(&home, &dirs);

    // Wait for first daemon tick to poll codex + codex@wsl (opencode-go is poll_min=0).
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let calls = read_calls(&dirs.call_log);
        if calls.iter().any(|c| c.starts_with("codex|"))
            && calls.iter().any(|c| c.contains("codex app-server"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    // Run both disable commands while daemon, TUI, and Board stay open.
    for prov in ["opencode-go", "codex@wsl"] {
        let out = run_agm(&home, &dirs, &["quota", "disable", prov, "--json"], &[]);
        assert!(out.status.success(), "{prov}: {out:?}");
        let v: Value = serde_json::from_slice(&out.stdout)?;
        assert_eq!(v["disabled"], true);
        assert_eq!(v["changed"], true);
        assert_eq!(v["refresh"], "skipped");
    }

    // TUI and Board reloaders pick up changes immediately on next frame.
    assert!(tui_reloader.refresh());
    assert!(board_reloader.refresh());
    let snap = dashboard::snapshot(&store, tui_reloader.config(), now_ms())?;
    let rendered = render_view(&snap, 100, &[Section::Quota], None);
    let plain: String = {
        let mut out = String::with_capacity(rendered.len());
        let mut chars = rendered.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                for ch in chars.by_ref() {
                    if ch == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    assert!(!plain.contains("opencode-go"), "{plain}");
    assert!(!plain.contains("codex@wsl"), "{plain}");
    assert!(plain.contains("codex"), "{plain}");
    assert!(plain.contains("agy-gemini@wsl"), "{plain}");
    let _board = board::load_data(
        &store,
        board_reloader.config(),
        &mut board_cache,
        &mut board_state,
        now_ms(),
    )?;

    // Manual refresh (`quota --refresh` and `quota --account wsl --refresh`) skips disabled sources.
    let _ = fs::remove_file(&dirs.call_log);
    let out_wsl_ref = run_agm(
        &home,
        &dirs,
        &["quota", "--account", "wsl", "--refresh", "--json"],
        &[],
    );
    assert!(out_wsl_ref.status.success(), "{out_wsl_ref:?}");
    let wsl_rows: Value = serde_json::from_slice(&out_wsl_ref.stdout)?;
    assert!(
        wsl_rows
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["provider"] == "agy-gemini@wsl"),
        "{wsl_rows}"
    );
    let calls_ref = read_calls(&dirs.call_log);
    assert!(calls_ref.iter().any(|c| c.contains("agy --print /usage")));
    assert!(calls_ref.iter().all(|c| !c.contains("codex app-server")));
    assert!(calls_ref.iter().all(|c| !c.starts_with("opencode|")));

    // Stop and restart daemon with the SAME home; disabled list persists across restart.
    assert!(
        run_agm(&home, &dirs, &["daemon", "stop", "--timeout", "10"], &[])
            .status
            .success()
    );
    daemon.wait_exit();
    let _ = fs::remove_file(&dirs.call_log);
    let daemon2 = spawn_daemon(&home, &dirs);
    let deadline2 = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline2 {
        if read_calls(&dirs.call_log)
            .iter()
            .any(|c| c.starts_with("codex|"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let after_restart = read_calls(&dirs.call_log);
    assert!(after_restart.iter().any(|c| c.starts_with("codex|")));
    assert!(
        after_restart
            .iter()
            .all(|c| !c.contains("codex app-server") && !c.starts_with("opencode|")),
        "disabled providers must stay suppressed after restart: {after_restart:?}"
    );

    // SQLite history and limited flag are still intact.
    let limited_flag = store.setting("quota_limited:opencode-go:300")?;
    assert_eq!(limited_flag.as_deref(), Some("1"));

    // Enable each provider one by one: targeted one-shot refresh only.
    let _ = fs::remove_file(&dirs.call_log);
    let en_wsl = run_agm(
        &home,
        &dirs,
        &["quota", "enable", "codex@wsl", "--json"],
        &[],
    );
    assert!(en_wsl.status.success(), "{en_wsl:?}");
    let en_wsl_v: Value = serde_json::from_slice(&en_wsl.stdout)?;
    assert_eq!(en_wsl_v["refresh"], "ok");
    let calls_en_wsl = read_calls(&dirs.call_log);
    assert_eq!(
        calls_en_wsl
            .iter()
            .filter(|c| c.contains("codex app-server"))
            .count(),
        1
    );
    assert!(calls_en_wsl.iter().all(|c| !c.starts_with("opencode|")));

    let _ = fs::remove_file(&dirs.call_log);
    let en_go = run_agm(&home, &dirs, &["quota", "enable", "opencode-go"], &[]);
    assert!(en_go.status.success(), "{en_go:?}");
    let en_go_out = String::from_utf8_lossy(&en_go.stdout);
    assert!(
        en_go_out.contains("enabled quota provider opencode-go (refreshed)"),
        "{en_go_out}"
    );
    assert!(
        en_go_out.contains("automatic polling is off"),
        "{en_go_out}"
    );
    let calls_en_go = read_calls(&dirs.call_log);
    assert_eq!(
        calls_en_go
            .iter()
            .filter(|c| c.starts_with("opencode|"))
            .count(),
        1
    );

    // TUI reloader shows all providers again, while retired opencode-go 43200m stays retired.
    assert!(tui_reloader.refresh());
    let snap_final = dashboard::snapshot(&store, tui_reloader.config(), now_ms())?;
    assert!(snap_final.quota.iter().any(|r| r.provider == "opencode-go"));
    assert!(snap_final.quota.iter().any(|r| r.provider == "codex@wsl"));
    assert!(
        snap_final
            .quota
            .iter()
            .all(|r| !(r.provider == "opencode-go"
                && r.window_minutes == 43200
                && r.observed_ms == t0 - 10 * DAY_MS)),
        "retired row must still obey quota_retire_days = 8 after re-enable"
    );

    // Comments in providers.toml survived every toggle.
    let final_toml = fs::read_to_string(&cfg_path)?;
    assert!(
        final_toml.contains("# A6 simulation config"),
        "{final_toml}"
    );

    assert!(
        run_agm(&home, &dirs, &["daemon", "stop", "--timeout", "10"], &[])
            .status
            .success()
    );
    daemon2.wait_exit();
    Ok(())
}
