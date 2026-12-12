//! Plan and terminate process trees while protecting Claude Code and Codex.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Child, Command};

use anyhow::{Context, Result, ensure};
use sysinfo::{
    Pid, Process, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind,
};

use crate::sysmon::agent_of;

/// Build a child command without opening a console window on Windows.
pub fn quiet_command(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

#[derive(Debug)]
pub struct ProcNode {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub exe: Option<String>,
    pub cmd: String,
    pub start_time: u64,
}

fn protected_agent(node: &ProcNode) -> Option<&'static str> {
    agent_of(&node.name, node.exe.as_deref(), &node.cmd)
        .filter(|agent| matches!(*agent, "claude-code" | "claude-app" | "codex" | "codex-app"))
}

/// Validate the entire tree and return its PIDs in child-before-parent order.
pub fn plan_kill(nodes: &[ProcNode], root: u32, root_start: Option<u64>) -> Result<Vec<u32>> {
    let root_node = find_root(nodes, root, root_start)?;
    plan_tree(nodes, root_node, false)
}

fn find_root(nodes: &[ProcNode], root: u32, root_start: Option<u64>) -> Result<&ProcNode> {
    let root_node = nodes
        .iter()
        .find(|node| node.pid == root)
        .with_context(|| format!("process {root} is missing"))?;
    ensure!(
        root_start.is_none_or(|start| start == root_node.start_time),
        "process {root} has a different start time (PID reused)"
    );
    Ok(root_node)
}

fn plan_kill_owned_app_server(
    nodes: &[ProcNode],
    root: u32,
    root_start: u64,
    owner_pid: u32,
    argv: &[OsString],
) -> Result<Vec<u32>> {
    let root_node = find_root(nodes, root, Some(root_start))?;
    ensure!(
        root_node.parent == Some(owner_pid)
            && matches!(root_node.name.as_str(), "codex" | "codex.exe")
            && protected_agent(root_node) == Some("codex")
            && matches!(argv, [program, subcommand, transport]
                if !program.is_empty() && subcommand == "app-server" && transport == "--stdio"),
        "process {root} is not an owned codex app-server"
    );
    let plan = plan_tree(nodes, root_node, true)?;
    check_plan_identities(nodes, &plan)?;
    Ok(plan)
}

fn plan_tree(
    nodes: &[ProcNode],
    root_node: &ProcNode,
    allow_protected_root: bool,
) -> Result<Vec<u32>> {
    let mut children: HashMap<u32, Vec<&ProcNode>> = HashMap::new();
    for node in nodes {
        if let Some(parent) = node.parent {
            children.entry(parent).or_default().push(node);
        }
    }

    let mut visited = HashSet::new();
    let mut stack = vec![root_node];
    let mut order = Vec::new();
    while let Some(node) = stack.pop() {
        if !visited.insert(node.pid) {
            continue;
        }
        if !(allow_protected_root && node.pid == root_node.pid)
            && let Some(agent) = protected_agent(node)
        {
            anyhow::bail!("refusing to kill process {} ({agent})", node.pid);
        }
        order.push(node.pid);
        if let Some(children) = children.get(&node.pid) {
            stack.extend(children);
        }
    }
    order.reverse();
    Ok(order)
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_exe(UpdateKind::Always)
        .with_cmd(UpdateKind::Always)
}

fn is_alive(process: &Process) -> bool {
    !matches!(
        process.status(),
        ProcessStatus::Zombie | ProcessStatus::Dead
    )
}

fn read_node(process: &Process) -> ProcNode {
    ProcNode {
        pid: process.pid().as_u32(),
        parent: process.parent().map(Pid::as_u32),
        name: process.name().to_string_lossy().into_owned(),
        exe: process
            .exe()
            .map(|path| path.to_string_lossy().into_owned()),
        cmd: process
            .cmd()
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
        start_time: process.start_time(),
    }
}

fn process_table() -> Result<System> {
    let mut system = System::new().context("initialize process snapshot")?;
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    Ok(system)
}

fn read_nodes(system: &System) -> Vec<ProcNode> {
    system
        .processes()
        .values()
        .filter(|process| is_alive(process))
        .map(|process| {
            let mut node = read_node(process);
            // A newer process cannot be the original parent, even if its PID matches.
            if process
                .parent()
                .and_then(|parent| system.process(parent))
                .is_some_and(|parent| parent.start_time() > node.start_time && node.start_time != 0)
            {
                node.parent = None;
            }
            node
        })
        .collect()
}

/// Read the running process table with the fields needed for tree planning.
pub fn snapshot() -> Vec<ProcNode> {
    process_table().map_or_else(|_| Vec::new(), |system| read_nodes(&system))
}

#[derive(Debug)]
pub struct KillReport {
    pub killed: Vec<u32>,
    pub survivors: Vec<u32>,
}

fn checked_plan(nodes: &[ProcNode], pid: u32, start_time: Option<u64>) -> Result<Vec<u32>> {
    let plan = plan_kill(nodes, pid, start_time)?;
    check_plan_identities(nodes, &plan)?;
    Ok(plan)
}

fn check_plan_identities(nodes: &[ProcNode], plan: &[u32]) -> Result<()> {
    let planned: HashSet<_> = plan.iter().copied().collect();
    for node in nodes.iter().filter(|node| planned.contains(&node.pid)) {
        // A missing command line can hide an agent hosted by Node or Bun.
        let name = node.name.to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        ensure!(
            node.start_time != 0
                && !name.is_empty()
                && (!matches!(name, "node" | "bun") || !node.cmd.is_empty()),
            "cannot verify process {} ({})",
            node.pid,
            node.name
        );
    }
    Ok(())
}

/// Stop a checked tree and report which original process identities are still running.
pub fn kill_tree(pid: u32, start_time: Option<u64>) -> Result<KillReport> {
    let system = process_table()?;
    let plan = checked_plan(&read_nodes(&system), pid, start_time)?;
    terminate_plan(&system, plan)
}

#[cfg(windows)]
pub(crate) fn gate_shell_exited(child: &mut Child) -> std::io::Result<bool> {
    Ok(child.try_wait()?.is_some())
}

#[cfg(unix)]
pub(crate) fn gate_shell_exited(child: &mut Child) -> std::io::Result<bool> {
    // Keep the exited shell unreaped so its PID still identifies the gate's process group.
    loop {
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        // SAFETY: info is writable and waitid only inspects the specified owned child.
        if unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        } == 0
        {
            // SAFETY: successful waitid sets si_pid to the child PID, or zero if still running.
            return Ok(unsafe { info.assume_init().si_pid() } != 0);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Clean up an exited gate while its owned shell PID is still reserved.
pub(crate) fn kill_exited_gate_tree(child: &Child) -> Result<KillReport> {
    let system = process_table()?;
    let mut nodes = read_nodes(&system);
    let pid = child.id();
    let root = exited_gate_root(child, &system, &mut nodes)?;
    let start_time = root.start_time;
    nodes.retain(|node| node.pid != pid);
    nodes.push(root);
    let plan = checked_plan(&nodes, pid, Some(start_time))?;
    terminate_plan(&system, plan.into_iter().filter(|&node| node != pid))
}

/// Timeout cleanup for a gate shell that may be running or may exit at any moment.
/// Windows: the owned handle keeps the shell identity, so kill the live tree and fall
/// back to the exited-tree cleanup when the shell exited first.
#[cfg(windows)]
pub(crate) fn kill_gate_tree(child: &mut Child) -> Option<KillReport> {
    let report = kill_child_tree(child).or_else(|| kill_exited_gate_tree(child).ok());
    // A refused tree (it holds Claude Code or Codex) leaves the shell running: never block on it.
    wait_bounded(child, GATE_REAP_LIMIT);
    report
}

/// How long a gate timeout waits to reap its shell after cleanup.
const GATE_REAP_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Reap `child` if it exits within `limit`; otherwise leave it (an unreaped Unix child stays
/// a zombie until agm exits, which is preferable to hanging the gate timeout forever).
fn wait_bounded(child: &mut Child, limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => return false,
        }
    }
}

/// Timeout cleanup for a gate shell that may be running or may exit at any moment.
/// Unix: never reap the shell before cleanup; while it is unreaped its PID (also the gate's
/// private process-group id) cannot be reused. No group-wide signal is sent: every pass
/// re-reads the tree plus the group members, refuses the whole cleanup if any of them is
/// Claude Code or Codex, and only then signals individually identity-checked processes.
/// The shell goes first so it stops starting new members; later passes catch members that
/// appeared after the previous snapshot.
#[cfg(unix)]
pub(crate) fn kill_gate_tree(child: &mut Child) -> Option<KillReport> {
    let report = kill_unreaped_gate_group(child).ok();
    wait_bounded(child, GATE_REAP_LIMIT);
    report
}

#[cfg(unix)]
const GATE_CLEANUP_PASSES: usize = 4;

#[cfg(unix)]
fn kill_unreaped_gate_group(child: &mut Child) -> Result<KillReport> {
    let pid = child.id();
    let mut total = KillReport {
        killed: Vec::new(),
        survivors: Vec::new(),
    };
    let mut shell_stopped = false;
    for _ in 0..GATE_CLEANUP_PASSES {
        let system = process_table()?;
        let mut nodes = read_nodes(&system);
        let root = exited_gate_root(child, &system, &mut nodes)?;
        let start_time = root.start_time;
        nodes.retain(|node| node.pid != pid);
        nodes.push(root);
        // Refuses the whole tree if it contains Claude Code or Codex.
        let plan = checked_plan(&nodes, pid, Some(start_time))?;
        if !shell_stopped {
            // The shell is our unreaped child, so its PID cannot have been reused.
            let _ = child.kill();
            total.killed.push(pid);
            shell_stopped = true;
        }
        let rest: Vec<u32> = plan.into_iter().filter(|&node| node != pid).collect();
        if rest.is_empty() {
            total.survivors.clear();
            break;
        }
        let report = terminate_plan(&system, rest)?;
        total.killed.extend(report.killed);
        total.survivors = report.survivors;
    }
    Ok(total)
}

#[cfg(windows)]
fn exited_gate_root(child: &Child, _: &System, _: &mut [ProcNode]) -> Result<ProcNode> {
    use std::os::windows::io::AsRawHandle;

    // The child's open handle keeps its PID reserved after exit. Windows preserves parent PIDs.
    Ok(ProcNode {
        pid: child.id(),
        parent: None,
        name: "cmd.exe".into(),
        exe: None,
        cmd: String::new(),
        start_time: windows_process_start(child.as_raw_handle()).context("identify gate shell")?,
    })
}

#[cfg(unix)]
fn exited_gate_root(child: &Child, system: &System, nodes: &mut [ProcNode]) -> Result<ProcNode> {
    let pid = child.id();
    let root = system
        .process(Pid::from_u32(pid))
        .map(read_node)
        .context("identify unreaped gate shell")?;
    // Unix reparents orphans. Recover the branches of the tree from the shell's private group.
    let group: HashSet<_> = nodes
        .iter()
        .filter(|node| {
            // SAFETY: getpgid only queries the process group of this positive PID.
            unsafe { libc::getpgid(node.pid as libc::pid_t) == pid as libc::pid_t }
        })
        .map(|node| node.pid)
        .collect();
    for node in nodes {
        if group.contains(&node.pid) && node.parent.is_none_or(|parent| !group.contains(&parent)) {
            node.parent = Some(pid);
        }
    }
    Ok(root)
}

fn terminate_plan(system: &System, plan: impl IntoIterator<Item = u32>) -> Result<KillReport> {
    let mut confirmed = System::new().context("initialize process identity check")?;
    let mut killed = Vec::new();
    let mut attempted = Vec::new();
    for pid in plan {
        let pid = Pid::from_u32(pid);
        if let Some(before) = system.process(pid) {
            // Pin the target before reading its current identity.
            #[cfg(target_os = "linux")]
            let pidfd = match PidFd::open(pid.as_u32()) {
                Ok(pidfd) => pidfd,
                Err(error) if error.raw_os_error() == Some(libc::ESRCH) => continue,
                Err(_) => {
                    attempted.push((pid, before.start_time()));
                    continue;
                }
            };
            attempted.push((pid, before.start_time()));
            confirmed.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                refresh_kind(),
            );
            let Some(current) = confirmed
                .process(pid)
                .filter(|process| is_alive(process) && process.start_time() == before.start_time())
            else {
                continue;
            };
            if current.name() != before.name()
                || current.cmd() != before.cmd()
                || current.exe() != before.exe()
            {
                // A process can exec between the original snapshot and termination.
                anyhow::bail!("process {pid} changed while checking its identity");
            }
            #[cfg(target_os = "linux")]
            if pidfd.kill().is_ok() {
                pidfd.wait_for_exit();
                killed.push(pid.as_u32());
            }
            #[cfg(not(target_os = "linux"))]
            if terminate(current) {
                killed.push(pid.as_u32());
            }
        }
    }

    let pids: Vec<_> = attempted.iter().map(|&(pid, _)| pid).collect();
    confirmed.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    let survivors: Vec<_> = attempted
        .into_iter()
        .filter(|&(pid, start)| {
            confirmed
                .process(pid)
                .is_some_and(|process| is_alive(process) && process.start_time() == start)
        })
        .map(|(pid, _)| pid.as_u32())
        .collect();
    killed.retain(|pid| !survivors.contains(pid));
    Ok(KillReport { killed, survivors })
}

#[cfg(target_os = "linux")]
struct PidFd(OwnedFd);

#[cfg(target_os = "linux")]
impl PidFd {
    fn open(pid: u32) -> std::io::Result<Self> {
        // SAFETY: pidfd_open takes a PID and zero flags, and returns a new fd on success.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the successful syscall transferred ownership of this fd.
        Ok(Self(unsafe {
            OwnedFd::from_raw_fd(fd as std::os::fd::RawFd)
        }))
    }

    fn kill(&self) -> std::io::Result<()> {
        // SAFETY: the fd is owned here and null siginfo selects the kernel's default.
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        if result < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn wait_for_exit(&self) {
        let mut pollfd = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // The signal is asynchronous. Give the task a bounded time to exit before refreshing.
        // SAFETY: pollfd is one writable entry and its fd is owned here.
        let _ = unsafe { libc::poll(&mut pollfd, 1, 100) };
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn terminate(process: &Process) -> bool {
    process.kill()
}

#[cfg(windows)]
fn terminate(process: &Process) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    };

    // sysinfo 0.40.4 shells out by PID on Windows. Check and terminate through one handle.
    // SAFETY: OpenProcess returns null on failure, or transfers ownership of a process handle.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            process.pid().as_u32(),
        )
    };
    if handle.is_null() {
        return false;
    }
    // SAFETY: handle is non-null and owned here.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    if windows_process_start(handle.as_raw_handle()) != Some(process.start_time()) {
        return false;
    }
    // SAFETY: OwnedHandle keeps the start-time-checked handle open with PROCESS_TERMINATE rights.
    unsafe { TerminateProcess(handle.as_raw_handle(), 1) != 0 }
}

#[cfg(windows)]
fn windows_process_start(handle: std::os::windows::io::RawHandle) -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;

    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: GetProcessTimes checks the handle and writes to four distinct FILETIMEs.
    if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Some((ticks / 10_000_000).saturating_sub(11_644_473_600))
}

/// Stop and reap an owned child when the process tree passes the protection check.
/// Returns the termination report when cleanup can be verified.
pub fn kill_child_tree(child: &mut Child) -> Option<KillReport> {
    if !matches!(child.try_wait(), Ok(None)) {
        return None;
    }
    let pid = child.id();
    let report = kill_tree(pid, None).ok()?;
    if report.killed.contains(&pid) {
        let _ = child.wait();
        return Some(report);
    }
    // On Linux a failed pidfd operation must leave the process unsignalled.
    #[cfg(not(target_os = "linux"))]
    if report.survivors.contains(&pid)
        && checked_plan(&snapshot(), pid, None).is_ok()
        && child.kill().is_ok()
    {
        let mut report = report;
        if child.wait().is_ok() {
            report.survivors.retain(|&survivor| survivor != pid);
            report.killed.push(pid);
        }
        return Some(report);
    }
    let _ = child.try_wait();
    Some(report)
}

/// Stop the quota app-server spawned by this fetch after verifying its owned child identity.
pub(crate) fn kill_owned_codex_app_server(child: &mut Child) -> Option<KillReport> {
    if !matches!(child.try_wait(), Ok(None)) {
        return None;
    }
    let pid = child.id();
    let root_pid = Pid::from_u32(pid);
    let system = process_table().ok()?;
    let root = system.process(root_pid)?;
    root.exe()?;

    #[cfg(windows)]
    let start = {
        use std::os::windows::io::AsRawHandle;
        windows_process_start(child.as_raw_handle())?
    };
    #[cfg(not(windows))]
    let start = root.start_time();

    let plan = plan_kill_owned_app_server(
        &read_nodes(&system),
        pid,
        start,
        std::process::id(),
        root.cmd(),
    )
    .ok()?;
    let (_, descendants) = plan.split_last()?;

    let confirm_root = || {
        let mut live = System::new().ok()?;
        live.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[root_pid]),
            true,
            refresh_kind(),
        );
        let current = live.process(root_pid)?;
        (is_alive(current)
            && current.start_time() == start
            && current.parent() == root.parent()
            && current.name() == root.name()
            && current.exe() == root.exe()
            && current.cmd() == root.cmd())
        .then_some(())
    };
    confirm_root()?;
    let mut report = if !descendants.is_empty() {
        let report = terminate_plan(&system, descendants.iter().copied()).ok()?;
        confirm_root()?;
        report
    } else {
        KillReport {
            killed: Vec::new(),
            survivors: Vec::new(),
        }
    };

    // The Windows handle and the unreaped Unix child both keep the root PID reserved.
    child.kill().ok()?;
    child.wait().ok()?;
    report.killed.push(pid);
    Some(report)
}

#[cfg(test)]
mod wait_bounded_tests {
    use super::{quiet_command, wait_bounded};
    #[cfg(windows)]
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    #[test]
    fn wait_bounded_gives_up_on_a_running_child() -> std::io::Result<()> {
        #[cfg(windows)]
        let mut child = quiet_command("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()?;
        #[cfg(unix)]
        let mut child = quiet_command("sleep").arg("30").spawn()?;
        let started = Instant::now();
        assert!(!wait_bounded(&mut child, Duration::from_millis(200)));
        assert!(started.elapsed() < Duration::from_secs(5));
        child.kill()?;
        assert!(wait_bounded(&mut child, Duration::from_secs(5)));
        Ok(())
    }
}

#[cfg(test)]
mod owned_app_server_tests {
    use super::{ProcNode, plan_kill, plan_kill_owned_app_server};
    use std::ffi::OsString;

    fn node(pid: u32, parent: Option<u32>, name: &str, cmd: &str) -> ProcNode {
        ProcNode {
            pid,
            parent,
            name: name.into(),
            exe: None,
            cmd: cmd.into(),
            start_time: 100,
        }
    }

    fn app_server(name: &str) -> ProcNode {
        node(2, Some(1), name, &format!("{name} app-server --stdio"))
    }

    fn argv(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn owned_app_server_plan_visits_descendants_before_root() -> anyhow::Result<()> {
        for name in ["codex", "codex.exe"] {
            let nodes = [
                app_server(name),
                node(3, Some(2), "worker", ""),
                node(4, Some(3), "worker", ""),
                node(5, Some(1), "claude", "claude"),
            ];
            let args = argv(&[name, "app-server", "--stdio"]);
            assert_eq!(
                plan_kill_owned_app_server(&nodes, 2, 100, 1, &args)?,
                [4, 3, 2]
            );
        }
        Ok(())
    }

    #[test]
    fn owned_app_server_plan_refuses_a_different_parent() {
        let args = argv(&["codex", "app-server", "--stdio"]);
        assert!(plan_kill_owned_app_server(&[app_server("codex")], 2, 100, 9, &args).is_err());
    }

    #[test]
    fn owned_app_server_plan_requires_exact_arguments() {
        for args in [
            &["codex"][..],
            &["codex", "exec", "app-server --stdio"],
            &["codex", "app-server --stdio"],
            &["codex", "app-server", "--stdio", "--extra"],
        ] {
            let root = node(2, Some(1), "codex", &args.join(" "));
            assert!(
                plan_kill_owned_app_server(&[root], 2, 100, 1, &argv(args)).is_err(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn owned_app_server_plan_refuses_other_names_and_codex_desktop() {
        let args = argv(&["codex", "app-server", "--stdio"]);
        let other = app_server("worker");
        let mut desktop = app_server("codex");
        desktop.exe = Some("/Applications/Codex.app/Contents/MacOS/codex".into());
        for root in [other, desktop] {
            assert!(plan_kill_owned_app_server(&[root], 2, 100, 1, &args).is_err());
        }
    }

    #[test]
    fn owned_app_server_plan_refuses_unknown_or_mismatched_start() {
        let args = argv(&["codex", "app-server", "--stdio"]);
        assert!(plan_kill_owned_app_server(&[app_server("codex")], 2, 99, 1, &args).is_err());
        let mut root = app_server("codex");
        root.start_time = 0;
        assert!(plan_kill_owned_app_server(&[root], 2, 0, 1, &args).is_err());
    }

    #[test]
    fn owned_app_server_plan_refuses_protected_or_unverifiable_descendants() {
        let args = argv(&["codex", "app-server", "--stdio"]);
        for descendant in [
            app_server("codex"),
            node(4, Some(3), "codex", "codex"),
            node(4, Some(3), "claude", "claude"),
            node(4, Some(3), "node", ""),
        ] {
            let nodes = [
                app_server("codex"),
                node(3, Some(2), "worker", ""),
                ProcNode {
                    pid: 4,
                    parent: Some(3),
                    ..descendant
                },
            ];
            assert!(plan_kill_owned_app_server(&nodes, 2, 100, 1, &args).is_err());
        }
    }

    #[test]
    fn general_plan_still_refuses_app_server() {
        assert!(plan_kill(&[app_server("codex")], 2, Some(100)).is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod pidfd_tests {
    use super::{PidFd, gate_shell_exited, kill_tree, quiet_command};
    use std::io;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Stdio;
    use std::time::Duration;

    #[test]
    fn pidfd_open_own_process() -> io::Result<()> {
        PidFd::open(std::process::id())?;
        Ok(())
    }

    #[test]
    fn pidfd_open_reaped_child_is_esrch() -> io::Result<()> {
        let mut child = quiet_command("true").stdin(Stdio::null()).spawn()?;
        let pid = child.id();
        assert!(child.wait()?.success());
        assert_eq!(
            PidFd::open(pid)
                .err()
                .and_then(|error| error.raw_os_error()),
            Some(libc::ESRCH)
        );
        Ok(())
    }

    #[test]
    fn kill_tree_uses_pidfd_for_own_child() -> anyhow::Result<()> {
        let mut child = quiet_command("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .spawn()?;
        let pid = child.id();
        let report = kill_tree(pid, None);
        let status = child.wait()?;
        let report = report?;
        assert!(report.killed.contains(&pid), "{report:?}");
        assert!(report.survivors.is_empty(), "{report:?}");
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        Ok(())
    }

    #[test]
    fn pidfd_kill_after_exit_is_esrch() -> io::Result<()> {
        let mut child = quiet_command("true").stdin(Stdio::null()).spawn()?;
        while !gate_shell_exited(&mut child)? {
            std::thread::sleep(Duration::from_millis(1));
        }
        let pidfd = PidFd::open(child.id());
        assert!(child.wait()?.success());
        assert_eq!(
            pidfd?.kill().err().and_then(|error| error.raw_os_error()),
            Some(libc::ESRCH)
        );
        Ok(())
    }
}
