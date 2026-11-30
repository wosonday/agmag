use agmag::proc::{ProcNode, plan_kill};

fn node(pid: u32, parent: Option<u32>) -> ProcNode {
    ProcNode {
        pid,
        parent,
        name: "worker".into(),
        exe: None,
        cmd: String::new(),
        start_time: 100,
    }
}

#[test]
fn plans_only_the_requested_tree_with_children_before_parents() -> anyhow::Result<()> {
    let nodes = [
        node(1, None),
        node(2, Some(1)),
        node(3, Some(2)),
        node(4, Some(1)),
        node(5, None),
    ];
    let plan = plan_kill(&nodes, 1, Some(100))?;
    assert_eq!(plan.len(), 4);
    let position = |pid| plan.iter().position(|&item| item == pid).unwrap();
    assert!(position(3) < position(2));
    assert!(position(2) < position(1));
    assert!(position(4) < position(1));
    assert!(!plan.contains(&5));
    Ok(())
}

#[test]
fn terminates_on_a_cycle_and_visits_each_pid_once() {
    let nodes = [node(1, Some(3)), node(2, Some(1)), node(3, Some(2))];
    assert_eq!(plan_kill(&nodes, 1, None).unwrap(), [3, 2, 1]);
}

#[test]
fn rejects_missing_root() {
    assert!(plan_kill(&[node(2, Some(1))], 1, None).is_err());
}

#[test]
fn rejects_root_with_reused_pid() {
    assert!(plan_kill(&[node(1, None)], 1, Some(99)).is_err());
}

#[test]
fn refuses_the_entire_tree_if_any_process_is_protected() {
    for (name, cmd, agent) in [
        ("claude.exe", "", "claude-code"),
        ("codex", "", "codex"),
        (
            "node",
            "node /npm/@anthropic-ai/claude-code/cli.js",
            "claude-code",
        ),
        ("bun", "bun /npm/@openai/codex/bin/codex.js", "codex"),
    ] {
        let mut nodes = [node(1, None), node(2, Some(1)), node(3, Some(2))];
        nodes[2].name = name.into();
        nodes[2].cmd = cmd.into();
        let error = plan_kill(&nodes, 1, None).unwrap_err().to_string();
        assert!(error.contains(agent) && error.contains("3"), "{error}");
    }
}

#[cfg(any(unix, windows))]
#[test]
fn child_tree_kill_stops_a_shell_and_its_grandchild() -> anyhow::Result<()> {
    use agmag::proc::kill_child_tree;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

    struct Fixture {
        root: std::process::Child,
        descendants: Vec<(Pid, u64)>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(mut sys) = System::new() {
                let pids: Vec<_> = self.descendants.iter().map(|&(pid, _)| pid).collect();
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&pids),
                    true,
                    ProcessRefreshKind::nothing(),
                );
                for &(pid, start_time) in self.descendants.iter().rev() {
                    if let Some(process) = sys.process(pid)
                        && process.start_time() == start_time
                        && is_alive(process.status())
                    {
                        let _ = process.kill();
                    }
                }
            }
            let _ = self.root.kill();
            let _ = self.root.wait();
        }
    }

    fn is_alive(status: ProcessStatus) -> bool {
        !matches!(status, ProcessStatus::Zombie | ProcessStatus::Dead)
    }

    #[cfg(windows)]
    let (shell, args) = (
        "cmd.exe",
        [
            "/D",
            "/C",
            "cmd.exe",
            "/D",
            "/C",
            "ping.exe",
            "-n",
            "60",
            "127.0.0.1",
        ],
    );
    #[cfg(unix)]
    let (shell, args) = ("sh", ["-c", "sh -c 'sleep 60 & wait' & wait"]);
    let mut sys = System::new()?;
    let mut fixture = Fixture {
        root: Command::new(shell)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
        descendants: Vec::new(),
    };

    let root = Pid::from_u32(fixture.root.id());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        for process in sys.processes().values() {
            if (process.parent() == Some(root)
                || fixture.descendants.iter().any(|&(pid, start)| {
                    process.parent() == Some(pid) && start <= process.start_time()
                }))
                && !fixture
                    .descendants
                    .iter()
                    .any(|&(pid, _)| pid == process.pid())
            {
                fixture
                    .descendants
                    .push((process.pid(), process.start_time()));
            }
        }
        if fixture.descendants.len() >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "fixture did not start its grandchild"
        );
        thread::sleep(Duration::from_millis(20));
    }

    let deadline = Instant::now() + Duration::from_secs(15);
    kill_child_tree(&mut fixture.root);
    loop {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let survivors: Vec<_> = fixture
            .descendants
            .iter()
            .filter(|&&(pid, start)| {
                sys.process(pid).is_some_and(|process| {
                    process.start_time() == start && is_alive(process.status())
                })
            })
            .collect();
        if fixture.root.try_wait()?.is_some() && survivors.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "fixture survivors: {survivors:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
