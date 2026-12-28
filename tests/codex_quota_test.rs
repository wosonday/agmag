//! Parse phản hồi `account/rateLimits/read` của `codex app-server` (0 token, không mở lượt hội thoại).

use agmag::codex_quota::{FETCH_TIMEOUT, fetch_usage, parse_usage, record_usage};
use agmag::store::Store;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn with_fake_codex(
    test: &str,
    build: fn(&Path) -> anyhow::Result<PathBuf>,
    check: fn(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if std::env::var("AGM_CODEX_QUOTA_FIXTURE").as_deref() == Ok(test) {
        let bin = std::env::var("AGM_CODEX_BIN")?;
        check(Path::new(&bin))?;
        eprintln!("completed {test}");
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    let bin = build(dir.path())?;
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .env("AGM_CODEX_QUOTA_FIXTURE", test)
        .env("AGM_CODEX_BIN", bin)
        .output()?;
    // libtest also exits successfully when the filter matches zero tests.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let marker = format!("completed {test}");
    assert!(
        output.status.success() && stderr.lines().any(|line| line == marker),
        "{test} did not complete ({})\n{}{stderr}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(())
}

#[test]
fn fetch_usage_reaps_its_owned_app_server_that_ignores_eof() -> anyhow::Result<()> {
    with_fake_codex(
        stringify!(fetch_usage_reaps_its_owned_app_server_that_ignores_eof),
        build_app_server,
        check_app_server_reaped,
    )
}

fn build_app_server(dir: &Path) -> anyhow::Result<PathBuf> {
    let source = dir.join("fake.rs");
    let bin = dir.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    // A native fixture keeps the exact process name and argv visible on Windows and Unix.
    fs::write(
        &source,
        r##"
use std::{env, fs, io::{self, BufRead}, process, thread, time::Duration};
fn main() -> io::Result<()> {
    fs::write(env::current_exe()?.with_extension("pid"), process::id().to_string())?;
    let mut input = io::stdin().lock().lines();
    for id in [1, 2] {
        input.next().unwrap()?;
        println!(r#"{{"id":{id},"result":{{}}}}"#);
    }
    assert!(input.next().is_none());
    thread::sleep(Duration::from_secs(5));
    Ok(())
}
"##,
    )?;
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compile = Command::new(rustc)
        .arg(&source)
        .arg("-o")
        .arg(&bin)
        .output()?;
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    Ok(bin)
}

fn check_app_server_reaped(bin: &Path) -> anyhow::Result<()> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    assert_eq!(fetch_usage()?, "{}");
    let pid = Pid::from_u32(fs::read_to_string(bin.with_extension("pid"))?.parse()?);
    let mut system = System::new()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    assert!(
        system.process(pid).is_none(),
        "owned fake app-server {pid} was still present after fetch_usage returned"
    );
    Ok(())
}

/// Phản hồi `result` đúng dạng schema `GetAccountRateLimitsResponse` của codex-cli 0.170.0
/// (`rateLimits` = single-bucket view; `primary`/`secondary` = `RateLimitWindow`).
const RATE_LIMITS: &str = r#"{
  "rateLimits": {
    "primary": { "usedPercent": 42, "windowDurationMins": 300, "resetsAt": 1795000000 },
    "secondary": { "usedPercent": 16, "windowDurationMins": 10080, "resetsAt": 1795400000 }
  }
}"#;

#[test]
fn parse_rate_limits_two_windows() {
    let now_ms = 1_800_000_000_000;
    let parsed = parse_usage(RATE_LIMITS, now_ms).expect("phản hồi hợp lệ");
    assert_eq!(parsed.snapshots.len(), 1);
    let snap = &parsed.snapshots[0];
    assert_eq!(snap.provider, "codex");
    assert_eq!(snap.ts_ms, now_ms);
    let mut wins: Vec<(u32, f64)> = snap
        .windows
        .iter()
        .map(|w| (w.window_minutes, w.used_percent))
        .collect();
    wins.sort_by_key(|w| w.0);
    assert_eq!(wins, [(300, 42.0), (10080, 16.0)]);
}

#[test]
fn parse_jsonrpc_envelope_and_bare_result() {
    let now_ms = 42;
    // Bọc JSON-RPC đầy đủ (những gì `fetch_usage` nhận được qua stdout).
    let wrapped = format!(r#"{{"jsonrpc":"2.0","id":2,"result":{RATE_LIMITS}}}"#);
    assert_eq!(
        parse_usage(&wrapped, now_ms).expect("envelope").snapshots[0]
            .windows
            .len(),
        2
    );
    // Chỉ phần result (như `fetch_usage` đã bóc) vẫn parse được.
    assert_eq!(
        parse_usage(RATE_LIMITS, now_ms).expect("bare").snapshots[0]
            .windows
            .len(),
        2
    );
}

#[test]
fn unknown_buckets_are_skipped_not_guessed() {
    let now_ms = 42;
    // Cửa sổ lạ (không phải 300/10080) và phần trăm ngoài 0..=100 → bỏ, không đoán.
    let junk = r#"{
      "rateLimits": {
        "primary": { "usedPercent": 42, "windowDurationMins": 60, "resetsAt": 1 },
        "secondary": { "usedPercent": 500, "windowDurationMins": 10080, "resetsAt": 2 }
      }
    }"#;
    let err = parse_usage(junk, now_ms).unwrap_err();
    assert!(
        err.to_string().contains("hạn mức hợp lệ"),
        "không có cửa sổ hợp lệ phải là lỗi: {err:#}"
    );
}

#[test]
fn bad_input_records_nothing() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    // JSON rác → lỗi, không ghi gì.
    assert!(record_usage(&store, "không phải json", 42).is_err());
    // Thiếu `rateLimits` → lỗi, không ghi gì.
    assert!(record_usage(&store, r#"{"foo":1}"#, 42).is_err());
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM quota", [], |r| r.get(0))?;
    assert_eq!(n, 0, "lỗi không được phép ghi 0% hay 100% vào bảng quota");
    Ok(())
}

#[test]
fn fetch_usage_hanging_binary_times_out() -> anyhow::Result<()> {
    with_fake_codex(
        stringify!(fetch_usage_hanging_binary_times_out),
        build_hanging_codex,
        |_| check_fetch_timeout(),
    )
}

fn build_hanging_codex(dir: &Path) -> anyhow::Result<PathBuf> {
    #[cfg(windows)]
    let (bin, content) = {
        let p = dir.join("fake-codex.cmd");
        // Treo giữ stdout mở, bỏ qua mọi đối số.
        (
            p,
            "@echo off\r\npowershell -NoProfile -Command \"Start-Sleep -Seconds 12\"\r\n",
        )
    };
    #[cfg(not(windows))]
    let (bin, content) = {
        let p = dir.join("fake-codex");
        (p, "#!/bin/sh\nsleep 12\n")
    };
    fs::write(&bin, content)?;
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))?;
    }

    Ok(bin)
}

fn check_fetch_timeout() -> anyhow::Result<()> {
    let start = Instant::now();
    let err = fetch_usage().expect_err("binary treo phải trả lỗi");
    let elapsed = start.elapsed();

    // So sánh Duration, không as_secs(): as_secs() làm tròn xuống nên 8.99s vẫn là 8.
    // Biên trên 4s cho phép chi phí `taskkill`/`wait()` sau deadline trên máy tải cao.
    assert!(
        elapsed >= FETCH_TIMEOUT - Duration::from_secs(1),
        "lỗi phải đến từ hạn chót {FETCH_TIMEOUT:?}, thực tế {elapsed:?}: {err:#}"
    );
    assert!(
        elapsed <= FETCH_TIMEOUT + Duration::from_secs(4),
        "phải trả lỗi trong {FETCH_TIMEOUT:?} + 4s, thực tế {elapsed:?}: {err:#}"
    );
    let msg = format!("{err:#}");
    assert!(
        msg.contains("quá thời hạn") || msg.contains("timed out") || msg.contains("timeout"),
        "lỗi phải báo quá thời hạn: {msg}"
    );
    Ok(())
}

#[test]
fn codex_poller_respects_disabled_discards_inflight_and_preserves_newer_data() -> anyhow::Result<()> {
    use agmag::codex_quota::CodexQuotaPoller;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    let store = Store::open_in_memory()?;
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cl = Arc::clone(&calls);

    // 1. Disabled from start: never invokes fetch.
    let mut poller = CodexQuotaPoller::new(
        15,
        Arc::new(move || {
            calls_cl.fetch_add(1, Ordering::SeqCst);
            Ok(RATE_LIMITS.to_string())
        }),
    );
    poller.tick_with_enabled(&store, 1_000, false)?;
    poller.tick_with_enabled(&store, 1_000_000, false)?;
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // 2. Re-enabled after many ticks starts polling on schedule.
    poller.tick_with_enabled(&store, 2_000_000, true)?;
    for _ in 0..200 {
        poller.tick_with_enabled(&store, 2_000_100, true)?;
        let n: i64 = store
            .conn()
            .query_row("SELECT COUNT(*) FROM quota WHERE provider='codex'", [], |r| {
                r.get(0)
            })?;
        if n > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // 3. In-flight fetch when disabled is discarded without spawning a second thread.
    let store2 = Store::open_in_memory()?;
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(std::sync::Mutex::new(gate_rx));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let calls2 = Arc::new(AtomicUsize::new(0));
    let calls2_cl = Arc::clone(&calls2);
    let mut poller2 = CodexQuotaPoller::new(
        1,
        Arc::new(move || {
            calls2_cl.fetch_add(1, Ordering::SeqCst);
            let _ = started_tx.send(());
            let _ = gate_rx.lock().unwrap().recv();
            Ok(RATE_LIMITS.to_string())
        }),
    );
    poller2.tick_with_enabled(&store2, 10_000, true)?;
    started_rx.recv_timeout(Duration::from_secs(2))?;
    // Disable while fetch is blocked in flight.
    poller2.tick_with_enabled(&store2, 11_000, false)?;
    // Even if re-enabled while still blocked, must NOT spawn a second concurrent fetch.
    poller2.tick_with_enabled(&store2, 200_000, true)?;
    assert_eq!(calls2.load(Ordering::SeqCst), 1);
    // Release the blocked fetch; its result was marked discarded so DB stays empty.
    gate_tx.send(())?;
    for _ in 0..50 {
        poller2.tick_with_enabled(&store2, 200_100, false)?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let n2: i64 = store2
        .conn()
        .query_row("SELECT COUNT(*) FROM quota", [], |r| r.get(0))?;
    assert_eq!(n2, 0, "discarded in-flight fetch must not write to SQLite");

    // 4. Fast disable+enable between ticks (poller never sees enabled=false):
    // newer sample written while fetch was in flight must NOT be overwritten.
    let store3 = Store::open_in_memory()?;
    let (gate3_tx, gate3_rx) = mpsc::channel::<()>();
    let gate3_rx = Arc::new(std::sync::Mutex::new(gate3_rx));
    let (started3_tx, started3_rx) = mpsc::channel::<()>();
    let mut poller3 = CodexQuotaPoller::new(
        1,
        Arc::new(move || {
            let _ = started3_tx.send(());
            let _ = gate3_rx.lock().unwrap().recv();
            Ok(RATE_LIMITS.to_string()) // usedPercent 42 / 16
        }),
    );
    poller3.tick_with_enabled(&store3, 100_000, true)?;
    started3_rx.recv_timeout(Duration::from_secs(2))?;
    // Simulate CLI `enable` writing a newer sample at ts_ms = 105_000 (usedPercent 5).
    let newer = r#"{"rateLimits":{"primary":{"usedPercent":5,"windowDurationMins":300,"resetsAt":1795009999}}}"#;
    record_usage(&store3, newer, 105_000)?;
    gate3_tx.send(())?;
    for _ in 0..50 {
        poller3.tick_with_enabled(&store3, 110_000, true)?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let used: f64 = store3.conn().query_row(
        "SELECT used_percent FROM quota WHERE provider='codex' AND window_minutes=300 ORDER BY ts_ms DESC LIMIT 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(used, 5.0, "stale in-flight fetch must not overwrite newer sample");

    // 5. Interval 0 never auto-polls even when enabled.
    let calls0 = Arc::new(AtomicUsize::new(0));
    let calls0_cl = Arc::clone(&calls0);
    let mut poller0 = CodexQuotaPoller::new(
        0,
        Arc::new(move || {
            calls0_cl.fetch_add(1, Ordering::SeqCst);
            Ok(RATE_LIMITS.to_string())
        }),
    );
    poller0.tick_with_enabled(&store3, 500_000, true)?;
    assert_eq!(calls0.load(Ordering::SeqCst), 0);

    // 6. Network error writes no fake data and preserves prior sample.
    let mut failing = CodexQuotaPoller::new(
        1,
        Arc::new(|| anyhow::bail!("network unreachable")),
    );
    failing.tick_with_enabled(&store3, 600_000, true)?;
    for _ in 0..50 {
        failing.tick_with_enabled(&store3, 600_100, true)?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let used_after_err: f64 = store3.conn().query_row(
        "SELECT used_percent FROM quota WHERE provider='codex' AND window_minutes=300 ORDER BY ts_ms DESC LIMIT 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(used_after_err, 5.0);
    Ok(())
}
