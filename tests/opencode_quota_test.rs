use agmag::opencode_quota::parse_usage;
use agmag::store::Store;
use std::process::Command;
use std::time::Instant;

const SAMPLE: &str = r#"{
  "data": {
    "workspace": { "id": "org_x", "name": "x" },
    "go": {
      "rolling": { "percent": 0, "limited": false, "resetsAt": 1795156077000 },
      "weekly":  { "percent": 40, "limited": false, "resetsAt": 1795392000000 },
      "monthly": { "percent": 20, "limited": false, "resetsAt": 1797728748000 }
    },
    "budgets": []
  }
}"#;

#[test]
fn parse_three_meters_correct_windows() {
    let now_ms = 1_800_000_000_000_i64;
    let p = parse_usage(SAMPLE, now_ms).expect("valid sample");
    assert_eq!(p.snapshots.len(), 1);
    let snap = &p.snapshots[0];
    assert_eq!(snap.provider, "opencode-go");
    assert_eq!(snap.ts_ms, now_ms);
    let mut wins: Vec<(u32, f64, i64)> = snap
        .windows
        .iter()
        .map(|w| (w.window_minutes, w.used_percent, w.resets_at_s))
        .collect();
    wins.sort_by_key(|w| w.0);
    assert_eq!(
        wins,
        vec![
            (300, 0.0, 1_795_156_077),
            (10080, 40.0, 1_795_392_000),
            (43200, 20.0, 1_797_728_748),
        ]
    );
    assert_eq!(p.unknown, 0);
}

#[test]
fn data_null_records_nothing() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let p = agmag::opencode_quota::parse_usage(r#"{"data":null}"#, 42)?;
    assert!(p.snapshots.is_empty() || p.snapshots.iter().all(|s| s.windows.is_empty()));
    agmag::opencode_quota::record_usage(&store, r#"{"data":null}"#, 42)?;
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM quota", [], |r| r.get(0))?;
    assert_eq!(n, 0);
    Ok(())
}

#[test]
fn missing_go_and_unknown_meter_counted_not_written_as_fake() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    // missing go
    let p = parse_usage(r#"{"data":{"workspace":{}}}"#, 1)?;
    assert!(p.snapshots.is_empty() || p.snapshots.iter().all(|s| s.windows.is_empty()));
    assert!(p.unknown >= 1);
    agmag::opencode_quota::record_usage(&store, r#"{"data":{"workspace":{}}}"#, 1)?;
    // unknown meter name and missing fields on known meter
    let weird = r#"{"data":{"go":{"rolling":{"percent":10,"limited":false,"resetsAt":1000},"yearly":{"percent":1,"limited":false,"resetsAt":2000},"weekly":{"percent":5,"limited":false}}}}"#;
    let p2 = parse_usage(weird, 2)?;
    assert_eq!(
        p2.snapshots[0].windows.len(),
        1,
        "only rolling valid; weekly missing resetsAt, yearly unknown"
    );
    assert!(p2.unknown >= 2);
    let n: i64 = store.conn().query_row(
        "SELECT COUNT(*) FROM quota WHERE provider='opencode-go'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(n, 0);
    Ok(())
}

#[test]
fn percent_out_of_range_clamped_and_bad_json_errors() -> anyhow::Result<()> {
    let clamped = r#"{"data":{"go":{"rolling":{"percent":150,"limited":true,"resetsAt":5000},"weekly":{"percent":-5,"limited":false,"resetsAt":6000},"monthly":{"percent":20,"limited":false,"resetsAt":7000}}}}"#;
    let p = parse_usage(clamped, 3)?;
    let mut wins: Vec<(u32, f64)> = p.snapshots[0]
        .windows
        .iter()
        .map(|w| (w.window_minutes, w.used_percent))
        .collect();
    wins.sort_by_key(|w| w.0);
    assert_eq!(wins, vec![(300, 100.0), (10080, 0.0), (43200, 20.0)]);

    let store = Store::open_in_memory()?;
    assert!(agmag::opencode_quota::record_usage(&store, "not json", 4).is_err());
    let n: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM quota", [], |r| r.get(0))?;
    assert_eq!(n, 0);
    Ok(())
}

#[test]
fn fetch_usage_hanging_binary_times_out_and_kills_tree() -> anyhow::Result<()> {
    const TEST: &str = stringify!(fetch_usage_hanging_binary_times_out_and_kills_tree);
    if std::env::var("AGM_OPENCODE_QUOTA_FIXTURE").as_deref() == Ok(TEST) {
        // Reject missing or non-UTF-8 overrides before fetch_usage can fall back to PATH.
        std::env::var("AGM_OPENCODE_BIN")?;
        check_fetch_timeout()?;
        eprintln!("completed {TEST}");
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    #[cfg(windows)]
    let (bin, content) = {
        let p = dir.path().join("fake-opencode.cmd");
        (
            p,
            "@echo off\r\npowershell -NoProfile -Command \"Start-Sleep -Seconds 999\"\r\n",
        )
    };
    #[cfg(not(windows))]
    let (bin, content) = {
        let p = dir.path().join("fake-opencode");
        (p, "#!/bin/sh\nsleep 999\n")
    };
    std::fs::write(&bin, content)?;
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
    }

    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", TEST, "--nocapture"])
        .env("AGM_OPENCODE_QUOTA_FIXTURE", TEST)
        .env("AGM_OPENCODE_BIN", bin)
        .output()?;
    // libtest also exits successfully when the filter matches zero tests.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let marker = format!("completed {TEST}");
    assert!(
        output.status.success() && stderr.lines().any(|line| line == marker),
        "{TEST} did not complete ({})\n{}{stderr}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(())
}

fn check_fetch_timeout() -> anyhow::Result<()> {
    let start = Instant::now();
    let err = agmag::opencode_quota::fetch_usage().expect_err("binary treo phải trả lỗi");
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_secs() <= 8,
        "phải quá hạn trong ≤ 8 s (hạn chót 5 s + dư), thực tế {elapsed:?}: {err:#}"
    );
    let msg = format!("{err:#}");
    assert!(
        msg.contains("quá thời hạn") || msg.contains("timeout") || msg.contains("timed out"),
        "lỗi phải báo quá thời hạn: {msg}"
    );
    Ok(())
}

#[test]
fn opencode_poller_respects_disabled_and_never_overwrites_newer_limited_flag() -> anyhow::Result<()>
{
    use agmag::opencode_quota::OpenCodeQuotaPoller;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Duration;

    let store = Store::open_in_memory()?;
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cl = Arc::clone(&calls);

    // Disabled poller never calls fetch.
    let mut poller = OpenCodeQuotaPoller::new(
        15,
        Arc::new(move || {
            calls_cl.fetch_add(1, Ordering::SeqCst);
            Ok(SAMPLE.to_string())
        }),
    );
    poller.tick_with_enabled(&store, 1_000, false)?;
    poller.tick_with_enabled(&store, 1_000_000, false)?;
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Interval 0 never auto-polls even when enabled.
    let calls0 = Arc::new(AtomicUsize::new(0));
    let calls0_cl = Arc::clone(&calls0);
    let mut poller0 = OpenCodeQuotaPoller::new(
        0,
        Arc::new(move || {
            calls0_cl.fetch_add(1, Ordering::SeqCst);
            Ok(SAMPLE.to_string())
        }),
    );
    poller0.tick_with_enabled(&store, 1_000, true)?;
    assert_eq!(calls0.load(Ordering::SeqCst), 0);

    // Fast disable+enable between ticks: stale in-flight response (limited=false, percent=0)
    // must NOT overwrite newer CLI sample (limited=true, percent=100).
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(std::sync::Mutex::new(gate_rx));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let mut poller_race = OpenCodeQuotaPoller::new(
        1,
        Arc::new(move || {
            let _ = started_tx.send(());
            let _ = gate_rx.lock().unwrap().recv();
            Ok(SAMPLE.to_string()) // rolling percent=0, limited=false
        }),
    );
    poller_race.tick_with_enabled(&store, 100_000, true)?;
    started_rx.recv_timeout(Duration::from_secs(2))?;

    let newer_limited = r#"{
      "data": {
        "go": {
          "rolling": { "percent": 100, "limited": true, "resetsAt": 1795159999000 },
          "weekly":  { "percent": 80, "limited": false, "resetsAt": 1795392000000 },
          "monthly": { "percent": 40, "limited": false, "resetsAt": 1797728748000 }
        }
      }
    }"#;
    agmag::opencode_quota::record_usage(&store, newer_limited, 105_000)?;
    gate_tx.send(())?;
    for _ in 0..50 {
        poller_race.tick_with_enabled(&store, 110_000, true)?;
        std::thread::sleep(Duration::from_millis(5));
    }

    let used: f64 = store.conn().query_row(
        "SELECT used_percent FROM quota WHERE provider='opencode-go' AND window_minutes=300 ORDER BY ts_ms DESC LIMIT 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(
        used, 100.0,
        "stale in-flight fetch must not overwrite newer row"
    );
    assert_eq!(
        store.setting("quota_limited:opencode-go:300")?.as_deref(),
        Some("1"),
        "stale in-flight fetch must not overwrite newer limited flag"
    );
    Ok(())
}
