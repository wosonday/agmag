use std::time::{Duration, Instant};

use agmag::workflow::gate::{GateExec, GateJob, GateOutcome, ShellGate};

fn run_gate(cmd: &str, timeout: Duration) -> GateOutcome {
    let dir = tempfile::tempdir().unwrap();
    ShellGate
        .start(GateJob {
            task_id: "gate-test".into(),
            cwd: dir.path().to_str().unwrap().into(),
            cmd: cmd.into(),
            timeout,
        })
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
}

#[test]
fn passing_segments_ok() {
    let outcome = run_gate("echo one; echo two", Duration::from_secs(10));
    assert!(outcome.ok, "{}", outcome.output);
    assert!(outcome.output.contains("two"), "{}", outcome.output);
}

#[test]
fn stops_at_first_failure() {
    let outcome = run_gate("echo a; exit 3; echo never", Duration::from_secs(10));
    assert!(!outcome.ok);
    assert!(
        outcome.output.contains("$ exit 3\nexit 3\n"),
        "{}",
        outcome.output
    );
    assert!(!outcome.output.contains("never"), "{}", outcome.output);
}

#[test]
fn runs_in_cwd() {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(windows)]
    let cmd = "cd";
    #[cfg(unix)]
    let cmd = "pwd";
    let outcome = ShellGate
        .start(GateJob {
            task_id: "cwd-test".into(),
            cwd: dir.path().to_str().unwrap().into(),
            cmd: cmd.into(),
            timeout: Duration::from_secs(10),
        })
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    assert!(outcome.ok, "{}", outcome.output);
    assert!(
        outcome
            .output
            .contains(dir.path().file_name().unwrap().to_str().unwrap()),
        "{}",
        outcome.output
    );
}

#[test]
fn timeout_kills_gate_process() {
    #[cfg(windows)]
    let cmd = "ping -n 30 127.0.0.1";
    #[cfg(unix)]
    let cmd = "sleep 30";
    let started = Instant::now();
    let outcome = run_gate(cmd, Duration::from_secs(1));
    assert!(!outcome.ok);
    assert!(outcome.output.contains("timed out"), "{}", outcome.output);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn timeout_stops_gate_grandchild_before_it_writes_marker() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("marker");
    #[cfg(windows)]
    let (script, contents, cmd) = (
        "delayed.cmd",
        "@ping.exe -n 4 127.0.0.1 >NUL && echo reached >marker\r\n",
        r"cmd.exe /D /C cmd.exe /D /C .\delayed.cmd",
    );
    #[cfg(unix)]
    let (script, contents, cmd) = (
        "delayed.sh",
        "sleep 3 && echo reached >marker\n",
        "sh -c 'sh delayed.sh & wait' & wait",
    );
    std::fs::write(dir.path().join(script), contents).unwrap();
    let outcome = ShellGate
        .start(GateJob {
            task_id: "grandchild-timeout-test".into(),
            cwd: dir.path().to_str().unwrap().into(),
            cmd: cmd.into(),
            timeout: Duration::from_secs(1),
        })
        .recv_timeout(Duration::from_secs(10));

    std::thread::sleep(Duration::from_secs(5));
    let outcome = outcome.unwrap();
    assert!(!outcome.ok);
    assert!(outcome.output.contains("timed out"), "{}", outcome.output);
    assert!(
        !marker.exists(),
        "gate grandchild wrote the marker: {}",
        outcome.output
    );
}

#[test]
fn output_is_bounded() {
    #[cfg(windows)]
    let cmd = "for /L %i in (1,1,30000) do @echo xxxxxxxxxx";
    #[cfg(unix)]
    let cmd = "yes xxxxxxxxxx | head -n 30000";
    let outcome = run_gate(cmd, Duration::from_secs(20));
    assert!(outcome.ok, "{}", outcome.output);
    assert!(outcome.output.contains("xxxxxxxxxx"));
    assert!(outcome.output.len() <= 2 * 64 * 1024 + 512);
}
