//! Multi-account (Windows + WSL) quota parsing, recording, polling, and fake `AGM_WSL_BIN` tests.

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agmag::agy_quota::{
    self, AgyQuotaPoller, bucket_text, bucket_text_for_account, record_usage,
    record_usage_for_account,
};
use agmag::codex_quota::{self, CodexQuotaPoller, FETCH_TIMEOUT};
use agmag::config::{AccountCfg, AccountEnv};
use agmag::report;
use agmag::store::Store;

const NOW_MS: i64 = 1_795_000_000_000;

const AGY_WIN_USAGE: &str = r#"{"status":"SUCCESS","command":{"data":{"groups":[
 {"name":"Gemini Models","buckets":[
  {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.2,"reset_time":"2026-11-25T03:24:56Z"},
  {"id":"gemini-5h","window":"5h","remaining_fraction":0.3,"reset_time":"2026-11-19T14:13:05Z"}]},
 {"name":"Claude and GPT models","buckets":[
  {"id":"3p-weekly","window":"weekly","remaining_fraction":0.1,"reset_time":"2026-11-25T23:48:14Z"}]}]}}}"#;

const AGY_WSL_USAGE: &str = r#"{"status":"SUCCESS","command":{"data":{"groups":[
 {"name":"Gemini Models","buckets":[
  {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.95,"reset_time":"2026-12-19T02:06:16Z"},
  {"id":"gemini-5h","window":"5h","remaining_fraction":0.90,"reset_time":"2026-12-12T07:06:16Z"}]},
 {"name":"Claude and GPT models","buckets":[
  {"id":"3p-weekly","window":"weekly","remaining_fraction":1.0,"reset_time":"2026-12-19T02:06:16Z"}]}]}}}"#;

const CODEX_WSL_USAGE: &str = r#"{
  "rateLimits": {
    "primary": { "usedPercent": 12.5, "windowDurationMins": 300, "resetsAt": 1795005000 },
    "secondary": { "usedPercent": 4.0, "windowDurationMins": 10080, "resetsAt": 1795600000 }
  }
}"#;

fn wsl_account(distro: Option<&str>) -> AccountCfg {
    AccountCfg {
        env: AccountEnv::Wsl,
        distro: distro.map(str::to_owned),
        home: Some("/home/tester".into()),
        agy_dir: None,
        codex_dir: None,
        tools: vec!["agy".into(), "codex".into()],
        label: Some("wsl".into()),
        note: None,
    }
}

// Re-enter only this case with a private environment instead of mutating global state.
fn run_with_fake_wsl(test: &str, source_code: &str) -> anyhow::Result<bool> {
    if std::env::var_os("AGM_WSL_QUOTA_FIXTURE").is_some() {
        return Ok(false);
    }
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let name = "fake-wsl";
    let source = dir.join(format!("{name}.rs"));
    let bin = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&source, source_code)?;
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg(&source)
        .arg("-o")
        .arg(&bin)
        .output()?;
    assert!(
        output.status.success(),
        "rustc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result = Command::new(std::env::current_exe()?)
        .args(["--exact", test])
        .env("AGM_WSL_QUOTA_FIXTURE", "1")
        .env("AGM_WSL_BIN", bin)
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    Ok(true)
}

#[test]
fn agy_usage_for_wsl_records_suffixed_providers_without_touching_win() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    record_usage(&store, AGY_WIN_USAGE, NOW_MS)?;
    record_usage_for_account(&store, AGY_WSL_USAGE, NOW_MS, "wsl")?;

    let rows = report::quota(&store, NOW_MS / 1000)?;
    let find = |provider: &str, mins: u32| -> f64 {
        rows.iter()
            .find(|r| r.provider == provider && r.window_minutes == mins)
            .unwrap_or_else(|| panic!("missing {provider} {mins} in {rows:?}"))
            .used_percent
    };
    assert!((find("agy-gemini", 10080) - 80.0).abs() < 0.01);
    assert!((find("agy-gemini", 300) - 70.0).abs() < 0.01);
    assert!((find("agy-3p", 10080) - 90.0).abs() < 0.01);
    assert!((find("agy-gemini@wsl", 10080) - 5.0).abs() < 0.01);
    assert!((find("agy-gemini@wsl", 300) - 10.0).abs() < 0.01);
    assert!((find("agy-3p@wsl", 10080) - 0.0).abs() < 0.01);
    Ok(())
}

#[test]
fn agy_unknown_bucket_inbox_and_setting_are_account_scoped() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let usage = r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[
      {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.5,"reset_time":"2026-12-19T02:06:16Z"},
      {"id":"mystery-weekly","window":"weekly","remaining_fraction":0.5,"reset_time":"2026-12-19T02:06:16Z"}]}]}}}"#;

    record_usage(&store, usage, NOW_MS)?;
    record_usage_for_account(&store, usage, NOW_MS, "wsl")?;
    // Second WSL poll must not open a duplicate inbox item.
    record_usage_for_account(&store, usage, NOW_MS + 1000, "wsl")?;

    assert_eq!(
        store.setting("agy_bucket_seen:mystery-weekly")?.as_deref(),
        Some("1")
    );
    assert_eq!(
        store
            .setting("agy_bucket_seen:wsl:mystery-weekly")?
            .as_deref(),
        Some("1")
    );

    let items = store.inbox(true)?;
    assert_eq!(
        items.len(),
        2,
        "expected one inbox item per account: {items:?}"
    );
    let texts: Vec<&str> = items.iter().map(|i| i.text.as_str()).collect();
    assert!(texts.contains(&bucket_text("mystery-weekly", "weekly").as_str()));
    assert!(texts.contains(&bucket_text_for_account("mystery-weekly", "weekly", "wsl").as_str()));
    Ok(())
}

#[test]
fn codex_usage_for_wsl_records_codex_at_wsl_without_touching_win() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    codex_quota::record_usage_for_account(&store, CODEX_WSL_USAGE, NOW_MS, "wsl")?;

    let rows = report::quota(&store, NOW_MS / 1000)?;
    assert_eq!(rows.len(), 2, "expected 5h and 7d rows: {rows:?}");
    assert!(
        rows.iter().all(|r| r.provider == "codex@wsl"),
        "WSL codex quota must never write to win provider 'codex': {rows:?}"
    );
    let win_count: i64 = store.conn().query_row(
        "SELECT COUNT(*) FROM quota WHERE provider = 'codex'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(win_count, 0);
    Ok(())
}

#[test]
fn account_pollers_record_wsl_providers_and_isolate_failures() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut agy_poller = AgyQuotaPoller::new_for_account(
        15,
        "wsl".into(),
        Arc::new(|| Ok(AGY_WSL_USAGE.to_string())),
    );
    let mut codex_poller = CodexQuotaPoller::new_for_account(
        15,
        "wsl".into(),
        Arc::new(|| Ok(CODEX_WSL_USAGE.to_string())),
    );
    let mut failing_poller = CodexQuotaPoller::new_for_account(
        15,
        "broken".into(),
        Arc::new(|| anyhow::bail!("simulated wsl failure")),
    );

    for _ in 0..200 {
        agy_poller.tick(&store, NOW_MS)?;
        codex_poller.tick(&store, NOW_MS)?;
        failing_poller.tick(&store, NOW_MS)?;
        let rows = report::quota(&store, NOW_MS / 1000)?;
        let has_agy = rows.iter().any(|r| r.provider == "agy-gemini@wsl");
        let has_codex = rows.iter().any(|r| r.provider == "codex@wsl");
        if has_agy && has_codex {
            assert!(rows.iter().all(|r| !r.provider.ends_with("@broken")));
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("pollers did not finish within timeout");
}

#[test]
fn fetch_usage_for_wsl_uses_fake_wsl_bin_and_ignores_stderr() -> anyhow::Result<()> {
    if run_with_fake_wsl(
        "fetch_usage_for_wsl_uses_fake_wsl_bin_and_ignores_stderr",
        r##"
use std::{env, io::{self, BufRead, Write}};
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    assert_eq!(args.get(0).map(String::as_str), Some("-d"));
    assert_eq!(args.get(1).map(String::as_str), Some("Ubuntu-D"));
    assert_eq!(args.get(2).map(String::as_str), Some("--cd"));
    assert_eq!(args.get(3).map(String::as_str), Some("/tmp"));
    assert_eq!(args.get(4).map(String::as_str), Some("--"));
    assert_eq!(args.get(5).map(String::as_str), Some("bash"));
    assert_eq!(args.get(6).map(String::as_str), Some("-lc"));
    let cmd = args.get(7).map(String::as_str).unwrap_or_default();
    if cmd.contains("agy --print /usage") {
        assert!(cmd.starts_with("timeout 20 "));
        println!("{}", r#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.8,"reset_time":"2026-12-12T07:06:16Z"}]}]}}}"#);
    } else if cmd.contains("codex app-server --stdio") {
        assert!(cmd.starts_with("timeout 15 "));
        eprintln!("ERROR codex_app_server: Codex could not find bubblewrap on PATH.");
        let mut lines = io::stdin().lock().lines();
        let _ = lines.next().unwrap()?;
        println!("{}", r#"{"id":1,"result":{"codexHome":"/home/tester/.codex"}}"#);
        io::stdout().flush()?;
        let _ = lines.next().unwrap()?;
        println!("{}", r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":15,"windowDurationMins":300,"resetsAt":1795005000}}}}"#);
        io::stdout().flush()?;
    } else {
        panic!("unexpected command: {cmd}");
    }
    Ok(())
}
"##,
    )? {
        return Ok(());
    }
    let acct = wsl_account(Some("Ubuntu-D"));

    let agy_out = agy_quota::fetch_usage_for_account(&acct)?;
    let agy_parsed = agy_quota::parse_usage_for_account(&agy_out, NOW_MS, "wsl")?;
    assert_eq!(agy_parsed.snapshots.len(), 1);
    assert_eq!(agy_parsed.snapshots[0].provider, "agy-gemini@wsl");
    assert!((agy_parsed.snapshots[0].windows[0].used_percent - 20.0).abs() < 0.01);

    let codex_out = codex_quota::fetch_usage_for_account(&acct)?;
    let codex_parsed = codex_quota::parse_usage_for_account(&codex_out, NOW_MS, "wsl")?;
    assert_eq!(codex_parsed.snapshots.len(), 1);
    assert_eq!(codex_parsed.snapshots[0].provider, "codex@wsl");
    assert_eq!(codex_parsed.snapshots[0].windows[0].used_percent, 15.0);
    Ok(())
}

#[test]
fn fetch_usage_for_wsl_hanging_codex_times_out_cleanly() -> anyhow::Result<()> {
    if run_with_fake_wsl(
        "fetch_usage_for_wsl_hanging_codex_times_out_cleanly",
        r"
use std::{thread, time::Duration};
fn main() {
    thread::sleep(Duration::from_secs(12));
}
",
    )? {
        return Ok(());
    }
    let acct = wsl_account(Some("Ubuntu-D"));

    let start = Instant::now();
    let err =
        codex_quota::fetch_usage_for_account(&acct).expect_err("hanging wsl binary must time out");
    let elapsed = start.elapsed();
    assert!(
        elapsed >= FETCH_TIMEOUT - Duration::from_secs(1),
        "expected timeout >= {:?}, got {:?}: {err:#}",
        FETCH_TIMEOUT - Duration::from_secs(1),
        elapsed
    );
    assert!(
        elapsed <= FETCH_TIMEOUT + Duration::from_secs(4),
        "expected timeout <= {:?}, got {:?}: {err:#}",
        FETCH_TIMEOUT + Duration::from_secs(4),
        elapsed
    );
    let msg = format!("{err:#}");
    assert!(
        msg.contains("quá thời hạn") || msg.contains("timed out") || msg.contains("timeout"),
        "unexpected error message: {msg}"
    );
    Ok(())
}

#[test]
fn fetch_usage_for_wsl_missing_distro_fails_closed() {
    let acct = wsl_account(None);
    assert!(agy_quota::fetch_usage_for_account(&acct).is_err());
    assert!(codex_quota::fetch_usage_for_account(&acct).is_err());
}

#[test]
fn disabling_wsl_codex_poller_keeps_windows_codex_schedule_unchanged() -> anyhow::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let store = Store::open_in_memory()?;
    let win_calls = Arc::new(AtomicUsize::new(0));
    let wsl_calls = Arc::new(AtomicUsize::new(0));
    let win_cl = Arc::clone(&win_calls);
    let wsl_cl = Arc::clone(&wsl_calls);

    let mut win_poller = CodexQuotaPoller::new_for_account(
        15,
        "win".into(),
        Arc::new(move || {
            win_cl.fetch_add(1, Ordering::SeqCst);
            Ok(CODEX_WSL_USAGE.to_string())
        }),
    );
    let mut wsl_poller = CodexQuotaPoller::new_for_account(
        15,
        "wsl".into(),
        Arc::new(move || {
            wsl_cl.fetch_add(1, Ordering::SeqCst);
            Ok(CODEX_WSL_USAGE.to_string())
        }),
    );
    assert_eq!(win_poller.provider(), "codex");
    assert_eq!(wsl_poller.provider(), "codex@wsl");

    for _ in 0..200 {
        win_poller.tick_with_enabled(&store, NOW_MS, true)?;
        wsl_poller.tick_with_enabled(&store, NOW_MS, false)?;
        let rows = report::quota(&store, NOW_MS / 1000)?;
        if rows.iter().any(|r| r.provider == "codex") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(win_calls.load(Ordering::SeqCst), 1);
    assert_eq!(wsl_calls.load(Ordering::SeqCst), 0);
    let rows = report::quota(&store, NOW_MS / 1000)?;
    assert!(rows.iter().all(|r| r.provider == "codex"));

    // Next interval: win polls again on schedule; wsl still disabled.
    let next_ms = NOW_MS + 15 * 60_000;
    win_poller.tick_with_enabled(&store, next_ms, true)?;
    wsl_poller.tick_with_enabled(&store, next_ms, false)?;
    for _ in 0..50 {
        win_poller.tick_with_enabled(&store, next_ms + 100, true)?;
        wsl_poller.tick_with_enabled(&store, next_ms + 100, false)?;
        if win_calls.load(Ordering::SeqCst) == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(win_calls.load(Ordering::SeqCst), 2);
    assert_eq!(wsl_calls.load(Ordering::SeqCst), 0);
    Ok(())
}
