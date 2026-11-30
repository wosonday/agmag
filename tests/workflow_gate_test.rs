use std::time::{Duration, Instant};

use agmag::workflow::gate::{GateExec, GateJob, GateOutcome, ShellGate};
use agmag::workflow::{GateShell, resolve_shell_program};

fn run_gate(cmd: &str, timeout: Duration) -> GateOutcome {
    run_gate_in(GateShell::Platform, cmd, timeout)
}

fn run_gate_in(shell: GateShell, cmd: &str, timeout: Duration) -> GateOutcome {
    let dir = tempfile::tempdir().unwrap();
    ShellGate
        .start(GateJob {
            task_id: "gate-test".into(),
            cwd: dir.path().to_str().unwrap().into(),
            cmd: cmd.into(),
            timeout,
            shell,
        })
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
}

#[test]
fn pwsh_gate_exit_codes() {
    let shell = GateShell::Pwsh;
    if resolve_shell_program(shell).is_none() {
        eprintln!("skip: pwsh not on PATH");
        return;
    }
    let timeout = Duration::from_secs(10);
    for (script, ok, expected) in [
        ("Write-Output hi", true, "exit 0\nhi"),
        ("exit 3", false, "\nexit 3\n"),
        ("Get-Item does-not-exist-xyz", false, "\nexit 1\n"),
    ] {
        let outcome = run_gate_in(shell, script, timeout);
        assert_eq!(outcome.ok, ok, "{}", outcome.output);
        assert!(outcome.output.contains(expected), "{}", outcome.output);
    }
}

#[test]
fn bash_gate_runs() {
    let shell = GateShell::Bash;
    if resolve_shell_program(shell).is_none() {
        eprintln!("skip: bash not on PATH");
        return;
    }
    let outcome = run_gate_in(shell, "echo $((1+2))", Duration::from_secs(10));
    assert!(outcome.ok, "{}", outcome.output);
    assert!(outcome.output.contains("exit 0\n3"), "{}", outcome.output);
}

#[test]
fn missing_shell_fails_gate() {
    const CASE: &str = "AGMAG_TEST_MISSING_SHELL";
    if std::env::var_os(CASE).is_some() {
        let outcome = run_gate_in(GateShell::Pwsh, "echo ok", Duration::from_secs(10));
        assert!(!outcome.ok);
        assert!(
            outcome.output.contains("not found on PATH"),
            "{}",
            outcome.output
        );
        return;
    }

    let empty_path = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "missing_shell_fails_gate"])
        .env(CASE, "1")
        .env("PATH", empty_path.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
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
            shell: GateShell::Platform,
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
            shell: GateShell::Platform,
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
fn exited_gate_times_out_when_a_descendant_holds_output_open() {
    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_str().unwrap();
    #[cfg(windows)]
    let cmd = format!(r#"start "" /B "{exe}" --exact gate_output_holder --ignored & exit /B 0"#);
    #[cfg(unix)]
    let cmd = format!(
        "'{}' --exact gate_output_holder --ignored & exit 0",
        exe.replace('\'', "'\\''")
    );

    let started = Instant::now();
    let outcome = ShellGate
        .start(GateJob {
            task_id: "held-output-test".into(),
            cwd: dir.path().to_str().unwrap().into(),
            cmd,
            timeout: Duration::from_secs(2),
            shell: GateShell::Platform,
        })
        .recv_timeout(Duration::from_secs(5))
        .expect("gate was still waiting for output after five seconds");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!outcome.ok);
    assert!(
        outcome
            .output
            .contains("gate output still held open after exit"),
        "{}",
        outcome.output
    );

    let pid = std::fs::read_to_string(dir.path().join("holder.pid"))
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while agmag::proc::snapshot().iter().any(|node| node.pid == pid) {
        assert!(Instant::now() < deadline, "output holder {pid} survived");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "invoked by the held-output fixture"]
fn gate_output_holder() {
    let marker = std::env::current_dir().unwrap().join("holder.pid");
    std::fs::write(&marker, std::process::id().to_string()).unwrap();
    let started = Instant::now();
    // Dropping the fixture directory releases the holder even when the regression test fails.
    while marker.exists() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
    }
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
