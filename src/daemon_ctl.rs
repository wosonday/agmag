use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub struct DaemonPaths {
    pub lock: PathBuf,
    pub pid: PathBuf,
    pub stop: PathBuf,
    pub log: PathBuf,
}

impl DaemonPaths {
    pub fn new(home: &Path) -> Self {
        Self {
            lock: home.join("daemon.lock"),
            pid: home.join("daemon.pid"),
            stop: home.join("daemon.stop"),
            log: home.join("daemon.log"),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PidRecord {
    pub pid: u32,
    pub start_time: u64,
    pub started_ms: i64,
    pub version: String,
}

pub struct DaemonGuard {
    _lock: File,
    pid: PathBuf,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        // Keep the lock until PID cleanup finishes so the next daemon can safely publish its PID.
        let _ = fs::remove_file(&self.pid);
    }
}

pub enum DaemonState {
    Running(PidRecord),
    NotRunning { stale_pid: Option<PidRecord> },
}

pub fn acquire(paths: &DaemonPaths) -> Result<DaemonGuard> {
    if let Some(home) = paths.lock.parent() {
        fs::create_dir_all(home).with_context(|| format!("Create {}", home.display()))?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x1 | 0x2); // Keep the lock file from being replaced while open.
    }
    let lock = options
        .open(&paths.lock)
        .with_context(|| format!("Open {}", paths.lock.display()))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            if let Ok(Some(record)) = read_pid(&paths.pid) {
                bail!("agm daemon is already running (pid {})", record.pid);
            }
            bail!("agm daemon is already running (PID unavailable)");
        }
        Err(TryLockError::Error(err)) => {
            return Err(err).with_context(|| format!("Lock {}", paths.lock.display()));
        }
    }

    let guard = DaemonGuard {
        _lock: lock,
        pid: paths.pid.clone(),
    };
    remove_if_present(&paths.pid)?;
    remove_if_present(&paths.stop)?;

    let pid = Pid::from_u32(std::process::id());
    let mut system = System::new().context("Initialize process snapshot")?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let process = system
        .process(pid)
        .context("Read daemon process start time")?;
    let record = PidRecord {
        pid: pid.as_u32(),
        start_time: process.start_time(),
        started_ms: i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?,
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let bytes = serde_json::to_vec(&record)?;
    let tmp = paths.pid.with_extension("pid.tmp");
    remove_if_present(&tmp)?;
    let mut file = File::create_new(&tmp).with_context(|| format!("Create {}", tmp.display()))?;
    let written = file.write_all(&bytes);
    drop(file);
    if let Err(err) = written.and_then(|()| fs::rename(&tmp, &paths.pid)) {
        let _ = fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("Publish {}", paths.pid.display()));
    }
    Ok(guard)
}

pub fn status(paths: &DaemonPaths) -> Result<DaemonState> {
    let lock = match File::open(&paths.lock) {
        Ok(lock) => lock,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(DaemonState::NotRunning {
                stale_pid: read_pid(&paths.pid)?,
            });
        }
        Err(err) => return Err(err).with_context(|| format!("Open {}", paths.lock.display())),
    };
    match lock.try_lock_shared() {
        Ok(()) => Ok(DaemonState::NotRunning {
            stale_pid: read_pid(&paths.pid)?,
        }),
        Err(TryLockError::WouldBlock) => read_pid(&paths.pid)?
            .map(DaemonState::Running)
            .context("Daemon lock is held but its PID file is unavailable"),
        Err(TryLockError::Error(err)) => {
            Err(err).with_context(|| format!("Check {}", paths.lock.display()))
        }
    }
}

pub fn stop_requested(paths: &DaemonPaths) -> bool {
    paths.stop.is_file()
}

fn read_pid(path: &Path) -> Result<Option<PidRecord>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("Read {}", path.display())),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .with_context(|| format!("Parse {}", path.display()))
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("Remove {}", path.display())),
    }
}
