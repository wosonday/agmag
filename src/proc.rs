//! Plan and terminate process trees while protecting Claude Code and Codex.

use std::collections::{HashMap, HashSet};
use std::process::Child;

use anyhow::{Context, Result, ensure};
use sysinfo::{
    Pid, Process, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind,
};

use crate::sysmon::agent_of;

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
    let root_node = nodes
        .iter()
        .find(|node| node.pid == root)
        .with_context(|| format!("process {root} is missing"))?;
    ensure!(
        root_start.is_none_or(|start| start == root_node.start_time),
        "process {root} has a different start time (PID reused)"
    );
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
        if let Some(agent) = protected_agent(node) {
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
    Ok(plan)
}

/// Stop a checked tree and report which original process identities are still running.
pub fn kill_tree(pid: u32, start_time: Option<u64>) -> Result<KillReport> {
    let system = process_table()?;
    let plan = checked_plan(&read_nodes(&system), pid, start_time)?;
    let mut confirmed = System::new().context("initialize process identity check")?;
    let mut killed = Vec::new();
    let mut attempted = Vec::new();
    for pid in plan {
        let pid = Pid::from_u32(pid);
        if let Some(before) = system.process(pid) {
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

#[cfg(not(windows))]
fn terminate(process: &Process) -> bool {
    process.kill()
}

#[cfg(windows)]
fn terminate(process: &Process) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        TerminateProcess,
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
    // SAFETY: handle is non-null and owned here. GetProcessTimes writes to four distinct FILETIMEs.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    if unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return false;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let start = (ticks / 10_000_000).saturating_sub(11_644_473_600);
    // SAFETY: the handle has PROCESS_TERMINATE rights and still refers to the checked process.
    start == process.start_time() && unsafe { TerminateProcess(handle.as_raw_handle(), 1) != 0 }
}

/// Stop and reap an owned child when the process tree passes the protection check.
/// Returns the termination report when cleanup can be verified.
pub fn kill_child_tree(child: &mut Child) -> Option<KillReport> {
    if !matches!(child.try_wait(), Ok(None)) {
        return None;
    }
    let pid = child.id();
    let mut report = kill_tree(pid, None).ok()?;
    if report.killed.contains(&pid)
        || (report.survivors.contains(&pid)
            && checked_plan(&snapshot(), pid, None).is_ok()
            && child.kill().is_ok())
    {
        if child.wait().is_ok() && report.survivors.contains(&pid) {
            report.survivors.retain(|&survivor| survivor != pid);
            report.killed.push(pid);
        }
    } else {
        let _ = child.try_wait();
    }
    Some(report)
}
