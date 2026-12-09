use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use agmag::daemon_ctl::{
    DaemonPaths, DaemonState, PidRecord, StopOutcome, acquire, status, stop, stop_requested,
};
use anyhow::Context;
use serde_json::{Value, json};

fn agm(home: &Path) -> Command {
    agm_from(home, Path::new(env!("CARGO_BIN_EXE_agm")))
}

fn agm_from(home: &Path, exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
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
fn acquire_writes_settings_file() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths, 3)?;
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&paths.settings)?)?,
        json!({"interval": 3})
    );
    let DaemonState::Running(record) = status(&paths)? else {
        panic!("daemon not running");
    };
    assert_eq!(record.interval, Some(3));
    Ok(())
}

#[test]
fn stop_keeps_settings_file() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let guard = acquire(&paths, 3)?;
        let paths = &paths;
        scope.spawn(move || {
            while !stop_requested(paths) {
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(guard);
        });
        assert!(matches!(
            stop(paths, Duration::from_secs(5), &|_, _| panic!("called kill"))?,
            StopOutcome::Graceful
        ));
        Ok(())
    })?;
    assert_eq!(
        agmag::daemon_ctl::remembered_settings(&paths)?
            .unwrap()
            .interval,
        3
    );
    Ok(())
}

#[test]
fn old_pid_file_without_interval_parses() -> anyhow::Result<()> {
    let record: PidRecord = serde_json::from_str(PID_JSON)?;
    assert_eq!(record.interval, None);
    Ok(())
}

#[test]
fn resolve_interval_prefers_explicit() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    fs::write(&paths.settings, r#"{"interval":3}"#)?;
    assert_eq!(agmag::daemon_ctl::resolve_interval(Some(7), &paths)?, 7);
    fs::write(&paths.settings, "invalid")?;
    assert_eq!(agmag::daemon_ctl::resolve_interval(Some(7), &paths)?, 7);
    Ok(())
}

#[test]
fn resolve_interval_uses_remembered() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    fs::write(&paths.settings, r#"{"interval":1}"#)?;
    assert_eq!(agmag::daemon_ctl::resolve_interval(None, &paths)?, 1);
    Ok(())
}

#[test]
fn resolve_interval_defaults_to_10_without_file() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    assert!(agmag::daemon_ctl::remembered_settings(&paths)?.is_none());
    assert_eq!(agmag::daemon_ctl::resolve_interval(None, &paths)?, 10);
    assert!(!paths.settings.exists());
    Ok(())
}

#[test]
fn invalid_or_unreadable_settings_are_reported() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    for invalid in ["invalid", "{}", r#"{"interval":0}"#, r#"{"interval":-1}"#] {
        fs::write(&paths.settings, invalid)?;
        assert!(agmag::daemon_ctl::remembered_settings(&paths).is_err());
        assert_eq!(agmag::daemon_ctl::resolve_interval(None, &paths)?, 10);
    }
    fs::remove_file(&paths.settings)?;
    fs::create_dir(&paths.settings)?;
    assert!(agmag::daemon_ctl::remembered_settings(&paths).is_err());
    assert_eq!(agmag::daemon_ctl::resolve_interval(None, &paths)?, 10);
    assert!(agmag::daemon_ctl::resolve_interval(Some(0), &paths).is_err());
    Ok(())
}

#[test]
fn restart_refused_starts_nothing() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths, 3)?;
    let mut record: PidRecord = serde_json::from_slice(&fs::read(&paths.pid)?)?;
    record.start_time += 1;
    fs::write(&paths.pid, serde_json::to_vec(&record)?)?;
    let (outcome, record) = agmag::daemon_ctl::restart(
        &paths,
        Duration::ZERO,
        &|_, _| panic!("called kill"),
        &|| panic!("called start"),
    )?;
    assert!(matches!(outcome, StopOutcome::Refused(reason) if reason.contains("start time")));
    assert!(record.is_none());
    Ok(())
}

#[test]
fn restart_when_not_running_starts() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let calls = std::cell::Cell::new(0);
    let (outcome, record) = agmag::daemon_ctl::restart(
        &paths,
        Duration::ZERO,
        &|_, _| panic!("called kill"),
        &|| {
            calls.set(calls.get() + 1);
            Ok(serde_json::from_str(PID_JSON)?)
        },
    )?;
    assert!(matches!(outcome, StopOutcome::NotRunning));
    assert_eq!(record.unwrap().interval, None);
    assert_eq!(calls.get(), 1);
    Ok(())
}

#[test]
fn acquire_writes_pid_and_blocks_second_acquire() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(&tmp.path().join("new-home"));
    let guard = acquire(&paths, 10)?;
    let bytes = fs::read(&paths.pid)?;
    let pid: PidRecord = serde_json::from_slice(&bytes)?;
    assert_eq!(pid.pid, std::process::id());
    assert!(pid.start_time > 0);
    assert!(pid.started_ms / 1000 >= pid.start_time as i64);
    assert_eq!(pid.version, env!("CARGO_PKG_VERSION"));
    let Err(err) = acquire(&paths, 10) else {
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
    drop(acquire(&paths, 10)?);
    assert!(paths.lock.exists(), "the lock file must keep its identity");
    // On Linux a child that another test forks keeps a copy of the flock descriptor until its exec
    // finishes (O_CLOEXEC closes it only then). A slow exec, such as a binary on a WSL /mnt drive,
    // can hold the released lock briefly, so retry for a short, bounded time.
    let deadline = Instant::now() + Duration::from_secs(2);
    let _guard = loop {
        match acquire(&paths, 10) {
            Ok(guard) => break guard,
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => return Err(err),
        }
    };
    assert!(paths.pid.is_file());
    Ok(())
}

#[test]
fn status_running_reports_pid() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths, 10)?;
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
    let _guard = acquire(&paths, 10)?;
    assert!(matches!(status(&paths)?, DaemonState::Running(record) if record.start_time > 1));
    Ok(())
}

#[test]
fn stop_file_is_cleared_on_acquire() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    fs::write(&paths.stop, "")?;
    assert!(stop_requested(&paths));
    let _guard = acquire(&paths, 10)?;
    assert!(!stop_requested(&paths));
    assert!(!paths.stop.exists());
    fs::write(&paths.stop, "")?;
    assert!(stop_requested(&paths));
    assert!(acquire(&paths, 10).is_err());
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
    let _guard = acquire(&paths, 10)?;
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
            "started_ms": 789, "version": "0.11.1", "interval": null})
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
            "agm daemon started (pid {}, interval 1s, log {})",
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
fn bg_without_interval_reuses_remembered_interval() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    let out = agm(tmp.path())
        .args(["daemon", "--bg", "--interval", "3"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let out = agm(tmp.path()).args(["daemon", "stop"]).output()?;
    assert!(out.status.success(), "{out:?}");
    assert!(bg.0.settings.is_file());
    let out = agm(tmp.path()).args(["daemon", "--bg"]).output()?;
    assert!(out.status.success(), "{out:?}");
    let payload = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(payload["interval"], 3);
    Ok(())
}

#[test]
fn restart_keeps_interval_and_changes_pid() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    let out = agm(tmp.path())
        .args(["daemon", "--bg", "--interval", "3"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let before = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    let out = agm(tmp.path()).args(["daemon", "restart"]).output()?;
    assert!(out.status.success(), "{out:?}");
    let after = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_ne!(before["pid"], after["pid"]);
    assert_eq!(after["interval"], 3);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!(
            "stopped\nagm daemon started (pid {}, interval 3s, log {})",
            after["pid"],
            bg.0.log.display()
        )
    );
    let out = agm(tmp.path())
        .args(["daemon", "restart", "--interval", "1", "--timeout", "10"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let after = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(after["interval"], 1);
    Ok(())
}

#[test]
fn restart_old_pid_without_settings_defaults_to_10() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    assert!(
        launcher_output(launch_background(tmp.path())?)?
            .status
            .success()
    );
    let mut old: Value = serde_json::from_slice(&fs::read(&bg.0.pid)?)?;
    old.as_object_mut().unwrap().remove("interval");
    fs::write(&bg.0.pid, serde_json::to_vec(&old)?)?;
    fs::remove_file(&bg.0.settings)?;
    let payload = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(payload["interval"], Value::Null);
    let out = agm(tmp.path())
        .args(["daemon", "restart", "--timeout", "2"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let payload = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(payload["interval"], 10);
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with("stopped\n"),
        "{out:?}"
    );
    Ok(())
}

#[test]
fn invalid_settings_file_warns_and_uses_default() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let bg = setup_background(tmp.path())?;
    fs::write(&bg.0.settings, "invalid")?;
    let out = agm(tmp.path()).args(["daemon", "--bg"]).output()?;
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.matches("daemon.json").count(), 1, "{stderr}");
    let payload = output_json(agm(tmp.path()).args(["daemon", "status"]).output()?)?;
    assert_eq!(payload["interval"], 10);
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

fn with_stop_target(
    home: &Path,
    exe: &Path,
    test: impl FnOnce(&DaemonPaths, File, PidRecord) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let paths = DaemonPaths::new(home);
    // Simulate an OS-released lock without running DaemonGuard's graceful cleanup.
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&paths.lock)?;
    lock.try_lock()?;
    // An idle agm child supplies a real executable identity and ignores daemon.stop.
    let mut child = agm_from(home, exe)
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
        let record = PidRecord {
            pid,
            start_time,
            started_ms: 0,
            version: env!("CARGO_PKG_VERSION").into(),
            interval: Some(10),
        };
        fs::write(&paths.pid, serde_json::to_vec(&record)?)?;
        test(&paths, lock, record)
    })();
    child.wait()?;
    result
}

#[test]
fn stop_forces_after_timeout_with_matching_identity() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    with_stop_target(
        tmp.path(),
        Path::new(env!("CARGO_BIN_EXE_agm")),
        |paths, lock, record| {
            std::thread::scope(|scope| {
                let lock = std::cell::Cell::new(Some(lock));
                let timeout = Duration::from_millis(10);
                let started = Instant::now();
                let outcome = stop(paths, timeout, &|pid, start_time| {
                    assert!(stop_requested(paths));
                    assert!(started.elapsed() >= timeout);
                    assert_eq!((pid, start_time), (record.pid, record.start_time));
                    let lock = lock.take().unwrap();
                    scope.spawn(move || {
                        std::thread::sleep(Duration::from_millis(200));
                        drop(lock);
                    });
                    Ok(())
                })?;
                assert!(matches!(outcome, StopOutcome::Forced), "{outcome:?}");
                assert!(lock.take().is_none(), "the kill callback was skipped");
                assert!(!paths.pid.exists());
                assert!(!paths.stop.exists());
                Ok(())
            })
        },
    )
}

#[test]
fn forced_stop_preserves_files_when_pid_record_changes() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    with_stop_target(
        tmp.path(),
        Path::new(env!("CARGO_BIN_EXE_agm")),
        |paths, lock, _| {
            let lock = std::cell::Cell::new(Some(lock));
            let outcome = stop(paths, Duration::ZERO, &|_, _| {
                fs::write(&paths.pid, PID_JSON)?;
                fs::write(&paths.stop, PID_JSON)?;
                drop(lock.take());
                Ok(())
            })?;
            assert!(matches!(outcome, StopOutcome::Forced), "{outcome:?}");
            assert_eq!(fs::read_to_string(&paths.pid)?, PID_JSON);
            assert_eq!(fs::read_to_string(&paths.stop)?, PID_JSON);
            Ok(())
        },
    )
}

#[test]
fn forced_stop_fails_if_daemon_lock_stays_held() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    with_stop_target(
        tmp.path(),
        Path::new(env!("CARGO_BIN_EXE_agm")),
        |paths, _lock, _| {
            let err = stop(paths, Duration::ZERO, &|_, _| Ok(())).unwrap_err();
            assert!(err.to_string().contains("lock"), "{err:#}");
            assert!(paths.pid.is_file());
            assert!(paths.stop.is_file());
            Ok(())
        },
    )
}

#[test]
fn stop_checks_executable_case_according_to_platform() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let exe = tmp.path().join("AGM.EXE");
    fs::copy(env!("CARGO_BIN_EXE_agm"), &exe)?;
    with_stop_target(tmp.path(), &exe, |paths, lock, _| {
        let lock = std::cell::Cell::new(Some(lock));
        let outcome = stop(paths, Duration::ZERO, &|_, _| {
            drop(lock.take());
            Ok(())
        })?;
        if cfg!(windows) {
            assert!(matches!(outcome, StopOutcome::Forced), "{outcome:?}");
            assert!(lock.take().is_none(), "the kill callback was skipped");
        } else {
            assert!(
                matches!(outcome, StopOutcome::Refused(reason) if reason.contains("executable"))
            );
            assert!(lock.take().is_some(), "a case mismatch called kill");
        }
        Ok(())
    })
}

#[test]
fn stop_refuses_on_start_time_mismatch() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = DaemonPaths::new(tmp.path());
    let _guard = acquire(&paths, 10)?;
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
    let _guard = acquire(&paths, 10)?;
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
