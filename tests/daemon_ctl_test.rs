use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::{Command, Output};

use agmag::daemon_ctl::{DaemonPaths, DaemonState, PidRecord, acquire, status, stop_requested};
use serde_json::{Value, json};

fn agm(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agm"));
    cmd.env("AGM_HOME", home)
        .env("AGM_HC_BIN", home.join("missing-hc"))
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
