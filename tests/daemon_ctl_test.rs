use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use agmag::daemon_ctl::{
    DaemonPaths, DaemonState, PidRecord, StopOutcome, acquire, status, stop, stop_requested,
};
use anyhow::Context;
use serde_json::{Value, json};

fn agm(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agm"));
    cmd.env("AGM_HOME", home)
        .env("AGM_HC_BIN", home.join("missing-hc"))
        .env("AGM_CODEX_DIR", home.join("codex"))
        .env("AGM_CLAUDE_DIR", home.join("claude"))
        .env("AGM_OPENCODE_DB", home.join("opencode.db"))
        .env("AGM_AGY_DIR", home.join("agy"))
        .env("AGM_CODEX_BIN", home.join("missing-codex"))
        .env("AGM_AGY_BIN", home.join("missing-agy"))
        .env("AGM_OPENCODE_BIN", home.join("missing-opencode"))
        .env_remove("AGM_RUN_ID")
        .env_remove("HC_TERMINAL_ID");
    cmd
}

fn output_json(output: Output) -> anyhow::Result<Value> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

const PID_JSON: &str = r#"{"pid":123,"start_time":456,"started_ms":789,"version":"0.11.1"}"#;

#[test]
fn acquire_writes_pid_and_blocks_second_acquire() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(&tmp.path().join("new-home"));
    let guard = acquire(&paths)?;
    let bytes = fs::read(&paths.pid)?;
    let pid: PidRecord = serde_json::from_slice(&bytes)?;
    assert_eq!(pid.pid, std::process::id());
    assert!(pid.start_time > 0);
    assert!(pid.started_ms / 1000 >= pid.start_time as i64);
    assert_eq!(pid.version, env!("CARGO_PKG_VERSION"));
    let Err(err) = acquire(&paths) else {
        panic!("second acquire succeeded while the guard was live");
    };
    assert_eq!(
        err.to_string(),
        format!("agm daemon is already running (pid {})", pid.pid)
    );
    assert_eq!(fs::read(&paths.pid)?, bytes);
    drop(guard);
    assert!(!paths.pid.exists());
    Ok(())
}

#[test]
fn acquire_after_guard_drop_succeeds() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    drop(acquire(&paths)?);
    assert!(paths.lock.exists(), "the lock file must keep its identity");
    let _guard = acquire(&paths)?;
    assert!(paths.pid.is_file());
    Ok(())
}

#[test]
fn status_running_reports_pid() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths)?;
    let DaemonState::Running(record) = status(&paths)? else {
        panic!("status did not see the held lock");
    };
    assert_eq!(record.pid, std::process::id());
    Ok(())
}

#[test]
fn stale_pid_without_lock_is_not_running() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    // The PID now belongs to this test process, but the record is stale.
    fs::write(
        &paths.pid,
        json!({"pid": std::process::id(), "start_time": 1,
            "started_ms": 1000, "version": "0.11.0"})
        .to_string(),
    )?;
    let DaemonState::NotRunning {
        stale_pid: Some(stale),
    } = status(&paths)?
    else {
        panic!("status did not report the stale record");
    };
    assert_eq!(stale.pid, std::process::id());
    assert_eq!(stale.start_time, 1);
    assert!(!paths.lock.exists());
    let _guard = acquire(&paths)?;
    assert!(matches!(status(&paths)?, DaemonState::Running(record) if record.start_time > 1));
    Ok(())
}

#[test]
fn stop_file_is_cleared_on_acquire() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    fs::write(&paths.stop, "")?;
    assert!(stop_requested(&paths));
    let _guard = acquire(&paths)?;
    assert!(!stop_requested(&paths));
    assert!(!paths.stop.exists());
    fs::write(&paths.stop, "")?;
    assert!(stop_requested(&paths));
    assert!(acquire(&paths).is_err());
    assert!(
        stop_requested(&paths),
        "a competing daemon must leave the request intact"
    );
    Ok(())
}

#[test]
fn stop_request_for_an_earlier_daemon_is_ignored() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths)?;
    fs::write(&paths.stop, PID_JSON)?;
    assert!(!stop_requested(&paths));
    Ok(())
}

#[test]
fn foreground_daemon_refused_while_lock_held() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp.path().join("daemon.lock"))?;
    lock.try_lock()?;
    let pid = tmp.path().join("daemon.pid");
    fs::write(&pid, PID_JSON)?;
    // A daemon without the guard fails on config instead of starting an endless loop.
    fs::write(tmp.path().join("providers.toml"), "[")?;
    let out = agm(tmp.path()).arg("daemon").output()?;
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("agm daemon is already running (pid 123)"),
        "{stderr}"
    );
    assert_eq!(fs::read_to_string(pid)?, PID_JSON);
    Ok(())
}

#[test]
fn daemon_status_json_shape() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("agm-home");
    let mut cmd = agm(&home);
    cmd.args(["daemon", "status"]).env("AGM_RUN_ID", "run:999");
    assert_eq!(
        output_json(cmd.output()?)?,
        json!({"running": false, "stale_pid": null})
    );
    assert!(!home.exists(), "status must leave a missing home untouched");

    fs::create_dir(&home)?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(home.join("daemon.lock"))?;
    lock.try_lock()?;
    fs::write(home.join("daemon.pid"), PID_JSON)?;
    assert_eq!(
        output_json(cmd.output()?)?,
        json!({"running": true, "pid": 123, "start_time": 456,
            "started_ms": 789, "version": "0.11.1"})
    );
    drop(lock);

    assert_eq!(
        output_json(cmd.output()?)?,
        json!({"running": false, "stale_pid": serde_json::from_str::<Value>(PID_JSON)?})
    );
    assert!(!home.join("agm.db").exists());
    Ok(())
}

#[test]
fn daemon_replay_takes_no_lock() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp.path().join("daemon.lock"))?;
    lock.try_lock()?;
    let pid = tmp.path().join("daemon.pid");
    fs::write(&pid, PID_JSON)?;
    let events = tmp.path().join("events.jsonl");
    fs::write(&events, "{}\n")?;
    let out = agm(tmp.path())
        .args(["daemon", "--replay"])
        .arg(events)
        .output()?;
    assert_eq!(output_json(out)?, json!({"applied": 1}));
    assert_eq!(fs::read_to_string(pid)?, PID_JSON);
    Ok(())
}

struct Background(DaemonPaths);

impl Drop for Background {
    fn drop(&mut self) {
        // Request cleanup even if an assertion fails before the test calls stop.
        if self.0.pid.is_file() && fs::write(&self.0.stop, "").is_ok() {
            for _ in 0..100 {
                if !self.0.pid.is_file() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn setup_background(home: &Path) -> anyhow::Result<Background> {
    fs::create_dir_all(home)?;
    fs::write(
        home.join("providers.toml"),
        "[policy]\nagy_quota_poll_min = 0\ncodex_quota_poll_min = 0\nopencode_quota_poll_min = 0\n",
    )?;
    Ok(Background(DaemonPaths::new(home)))
}

fn launch_background(home: &Path) -> std::io::Result<Child> {
    agm(home)
        .args(["daemon", "--bg", "--interval", "1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn launcher_output(launcher: Child) -> anyhow::Result<Output> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(launcher.wait_with_output());
    });
    receive
        .recv_timeout(Duration::from_secs(12))
        .context("Background launcher did not close its captured output")?
        .context("Read background launcher output")
}

#[test]
fn bg_start_status_stop_round_trip() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    fs::write(&bg.0.log, "previous run\n")?;
    fs::write(&bg.0.pid, PID_JSON)?;
    let out = launcher_output(launch_background(tmp.path())?)?;
    assert!(out.status.success(), "{out:?}");
    let payload = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(payload["running"], true);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!(
            "agm daemon started (pid {}, log {})",
            payload["pid"],
            bg.0.log.display()
        )
    );
    let out = agm(tmp.path())
        .args(["daemon", "stop", "--timeout", "10"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "stopped");
    assert!(matches!(
        status(&bg.0)?,
        DaemonState::NotRunning { stale_pid: None }
    ));
    assert!(!bg.0.pid.exists());
    assert!(!bg.0.stop.exists());
    let log = fs::read_to_string(&bg.0.log)?;
    assert!(
        log.starts_with("previous run\n") && log.contains("watching (every 1s)"),
        "{log}"
    );
    Ok(())
}

#[test]
fn bg_start_waits_for_database_initialization() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    let db = rusqlite::Connection::open(tmp.path().join("agm.db"))?;
    db.execute_batch("PRAGMA journal_mode=WAL; BEGIN IMMEDIATE;")?;
    let mut launcher = launch_background(tmp.path())?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) && !bg.0.lock.exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(bg.0.lock.exists(), "daemon did not begin initialization");
    let start = Instant::now();
    let mut exited = false;
    while start.elapsed() < Duration::from_millis(250) {
        if launcher.try_wait()?.is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    db.execute_batch("ROLLBACK;")?;
    let out = launcher_output(launcher)?;
    assert!(out.status.success(), "{out:?}");
    assert!(
        !exited,
        "launcher exited before the daemon could initialize: {out:?}"
    );
    Ok(())
}

#[test]
fn second_bg_start_is_refused() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let _bg = setup_background(tmp.path())?;
    let first = launch_background(tmp.path())?;
    let second = launch_background(tmp.path())?;
    let first = launcher_output(first)?;
    let second = launcher_output(second)?;
    assert_ne!(
        first.status.success(),
        second.status.success(),
        "{first:?} {second:?}"
    );
    let refused = if first.status.success() {
        second
    } else {
        first
    };
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("already running"),
        "{refused:?}"
    );
    let foreground = agm(tmp.path())
        .arg("daemon")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let out = launcher_output(foreground)?;
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already running"),
        "{out:?}"
    );
    let out = agm(tmp.path())
        .args(["daemon", "stop", "--timeout", "10"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "stopped");
    Ok(())
}

#[test]
fn stop_forces_after_timeout_with_matching_identity() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths)?;
    // An idle agm child supplies a real executable identity and ignores daemon.stop.
    let mut child = agm(tmp.path())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| {
        let pid = child.id();
        let mut system = sysinfo::System::new()?;
        let sys_pid = sysinfo::Pid::from_u32(pid);
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[sys_pid]), true);
        let start_time = system.process(sys_pid).unwrap().start_time();
        let mut record: PidRecord = serde_json::from_slice(&fs::read(&paths.pid)?)?;
        record.pid = pid;
        record.start_time = start_time;
        fs::write(&paths.pid, serde_json::to_vec(&record)?)?;
        let called = std::cell::Cell::new(None);
        let timeout = Duration::from_millis(10);
        let started = Instant::now();
        let outcome = stop(&paths, timeout, &|pid, start_time| {
            assert!(stop_requested(&paths));
            assert!(started.elapsed() >= timeout);
            called.set(Some((pid, start_time)));
            Ok(())
        })?;
        assert!(matches!(outcome, StopOutcome::Forced), "{outcome:?}");
        assert_eq!(called.get(), Some((pid, start_time)));
        anyhow::Ok(())
    })();
    child.wait()?;
    result
}

#[test]
fn stop_refuses_on_start_time_mismatch() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths)?;
    let mut record: PidRecord = serde_json::from_slice(&fs::read(&paths.pid)?)?;
    record.start_time += 1;
    fs::write(&paths.pid, serde_json::to_vec(&record)?)?;
    let outcome = stop(&paths, Duration::ZERO, &|_, _| panic!("called kill"))?;
    assert!(matches!(outcome, StopOutcome::Refused(reason) if reason.contains("start time")));
    Ok(())
}

#[test]
fn stop_refuses_when_exe_is_not_agm() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths)?;
    let outcome = stop(&paths, Duration::ZERO, &|_, _| panic!("called kill"))?;
    assert!(matches!(outcome, StopOutcome::Refused(reason) if reason.contains("executable")));
    Ok(())
}

#[test]
fn stop_refuses_stale_pid_without_lock() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    fs::write(&paths.pid, PID_JSON)?;
    let outcome = stop(&paths, Duration::ZERO, &|_, _| panic!("called kill"))?;
    assert!(matches!(outcome, StopOutcome::Refused(reason) if reason.contains("stale pid")));
    assert!(!paths.stop.exists());
    Ok(())
}
