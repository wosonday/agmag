use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const POLL_INTERVAL: Duration = Duration::from_millis(50);
const FORCED_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

pub struct DaemonPaths {
    pub lock: PathBuf,
    pub pid: PathBuf,
    pub stop: PathBuf,
    pub log: PathBuf,
    pub settings: PathBuf,
}

impl DaemonPaths {
    pub fn new(home: &Path) -> Self {
        Self {
            lock: home.join("daemon.lock"),
            pid: home.join("daemon.pid"),
            stop: home.join("daemon.stop"),
            log: home.join("daemon.log"),
            settings: home.join("daemon.json"),
        }
    }
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct PidRecord {
    pub pid: u32,
    pub start_time: u64,
    pub started_ms: i64,
    pub version: String,
    // Old daemons compare the serialized stop request with their interval-less PID file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct DaemonSettings {
    pub interval: u64,
}

pub fn remembered_settings(paths: &DaemonPaths) -> Result<Option<DaemonSettings>> {
    let bytes = match fs::read(&paths.settings) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("Read {}", paths.settings.display())),
    };
    let settings: DaemonSettings = serde_json::from_slice(&bytes)
        .with_context(|| format!("Parse {}", paths.settings.display()))?;
    if settings.interval == 0 {
        bail!(
            "Invalid {}: interval must be >= 1",
            paths.settings.display()
        );
    }
    Ok(Some(settings))
}

pub fn resolve_interval(explicit: Option<u64>, paths: &DaemonPaths) -> Result<u64> {
    if let Some(interval) = explicit {
        if interval == 0 {
            bail!("--interval must be >= 1");
        }
        return Ok(interval);
    }
    match remembered_settings(paths) {
        Ok(Some(settings)) => Ok(settings.interval),
        Ok(None) => Ok(10),
        Err(err) => {
            eprintln!("Warning: {err:#}; using daemon interval 10s");
            Ok(10)
        }
    }
}

pub struct DaemonGuard {
    _lock: File,
    pid: PathBuf,
    stop: PathBuf,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        // Keep the lock until PID cleanup finishes so the next daemon can safely publish its PID.
        for path in [&self.stop, &self.pid] {
            if let Err(err) = remove_if_present(path) {
                // Drop may run during unwinding. A closed stderr must not cause a panic.
                let _ = writeln!(std::io::stderr().lock(), "Warning: {err:#}");
            }
        }
    }
}

pub enum DaemonState {
    Running(PidRecord),
    NotRunning { stale_pid: Option<PidRecord> },
}

#[derive(Debug)]
pub enum StopOutcome {
    Graceful,
    Forced,
    NotRunning,
    Refused(String),
}

pub fn acquire(paths: &DaemonPaths, interval: u64) -> Result<DaemonGuard> {
    let (guard, ()) = acquire_initialized(paths, interval, || Ok(()))?;
    Ok(guard)
}

pub fn acquire_initialized<T>(
    paths: &DaemonPaths,
    interval: u64,
    initialize: impl FnOnce() -> Result<T>,
) -> Result<(DaemonGuard, T)> {
    if interval == 0 {
        bail!("--interval must be >= 1");
    }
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
        Err(TryLockError::WouldBlock) => return Err(already_running(paths)),
        Err(TryLockError::Error(err)) => {
            return Err(err).with_context(|| format!("Lock {}", paths.lock.display()));
        }
    }

    let guard = DaemonGuard {
        _lock: lock,
        pid: paths.pid.clone(),
        stop: paths.stop.clone(),
    };
    let tmp = paths.settings.with_extension("json.tmp");
    remove_if_present(&tmp)?;
    publish(
        &paths.settings,
        &tmp,
        &serde_json::to_vec(&DaemonSettings { interval })?,
    )?;
    remove_if_present(&paths.pid)?;
    remove_if_present(&paths.stop)?;
    let initialized = initialize()?;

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
        interval: Some(interval),
    };
    let bytes = serde_json::to_vec(&record)?;
    let tmp = paths.pid.with_extension("pid.tmp");
    remove_if_present(&tmp)?;
    publish(&paths.pid, &tmp, &bytes)?;
    Ok((guard, initialized))
}

pub fn status(paths: &DaemonPaths) -> Result<DaemonState> {
    match open_lock(paths)? {
        Some(lock) if lock_is_held(&lock, paths)? => read_pid(&paths.pid)?
            .map(DaemonState::Running)
            .context("Daemon lock is held but its PID file is unavailable"),
        _unlocked => Ok(DaemonState::NotRunning {
            stale_pid: read_pid(&paths.pid)?,
        }),
    }
}

pub fn stop_requested(paths: &DaemonPaths) -> bool {
    fs::read(&paths.stop).is_ok_and(|request| {
        request.is_empty() || fs::read(&paths.pid).is_ok_and(|record| record == request)
    })
}

pub fn spawn_background(exe: &Path, interval: u64, paths: &DaemonPaths) -> Result<PidRecord> {
    if let Some(lock) = open_lock(paths)?
        && lock_is_held(&lock, paths)?
    {
        return Err(already_running(paths));
    }
    let home = paths.lock.parent().context("Daemon home is unavailable")?;
    fs::create_dir_all(home).with_context(|| format!("Create {}", home.display()))?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.log)
        .with_context(|| format!("Open {}", paths.log.display()))?;
    let mut command = Command::new(exe);
    command
        .args(["daemon", "--interval", &interval.to_string()])
        .env("AGM_HOME", home)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let mut child = spawn_detached(&mut command).context("Start background agm daemon")?;
    let result = (|| {
        let started = Instant::now();
        let timeout = Duration::from_secs(10);
        loop {
            if let Some(exit) = child.try_wait()? {
                if let Some(lock) = open_lock(paths)?
                    && lock_is_held(&lock, paths)?
                {
                    return Err(already_running(paths));
                }
                bail!(
                    "Background daemon exited ({exit}); see {}",
                    paths.log.display()
                );
            }
            if let Ok(DaemonState::Running(record)) = status(paths)
                && record.pid == child.id()
            {
                return Ok(record);
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                bail!(
                    "Background daemon did not start within 10s; see {}",
                    paths.log.display()
                );
            }
            thread::sleep(remaining.min(POLL_INTERVAL));
        }
    })();
    if result.is_err() && child.kill().is_ok() {
        let _ = child.wait();
    }
    result
}

#[cfg(windows)]
fn spawn_detached(command: &mut Command) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{
        GetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
    };

    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    let mut restore = Vec::new();
    let result = (|| {
        // A redirected stream can leave a second, inherited handle to the launcher's pipe.
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: The standard handle is borrowed and stays open throughout spawning.
            let handle = unsafe { GetStdHandle(stream) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut flags = 0;
            // SAFETY: The handle is borrowed and flags points to writable storage.
            if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if flags & HANDLE_FLAG_INHERIT != 0 {
                // SAFETY: Only the inheritance flag of the borrowed handle is changed.
                if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                restore.push(handle);
            }
        }
        command.spawn()
    })();
    for handle in restore {
        // SAFETY: These standard handles are still open and originally had this flag set.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    }
    result
}

#[cfg(unix)]
fn spawn_detached(command: &mut Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;

    command.process_group(0).spawn()
}

pub fn stop(
    paths: &DaemonPaths,
    timeout: Duration,
    kill: &dyn Fn(u32, u64) -> Result<()>,
) -> Result<StopOutcome> {
    let lock = match open_lock(paths)? {
        Some(lock) if lock_is_held(&lock, paths)? => lock,
        _unlocked => {
            return Ok(match read_pid(&paths.pid)? {
                Some(record) => {
                    StopOutcome::Refused(format!("Refusing to stop stale pid {}", record.pid))
                }
                None => StopOutcome::NotRunning,
            });
        }
    };
    let Some(record) = read_pid(&paths.pid)? else {
        return Ok(StopOutcome::Refused(
            "Daemon lock is held but its PID file is unavailable".into(),
        ));
    };
    // A stop racing with a restart must only be observed by the daemon we saw.
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let tmp = paths
        .stop
        .with_extension(format!("stop.{}.{nonce}.tmp", std::process::id()));
    publish(&paths.stop, &tmp, &serde_json::to_vec(&record)?)?;
    let started = Instant::now();
    loop {
        if !lock_is_held(&lock, paths)? {
            return Ok(StopOutcome::Graceful);
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(remaining.min(POLL_INTERVAL));
    }

    let mut system = System::new().context("Initialize process snapshot")?;
    let pid = Pid::from_u32(record.pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    if !lock_is_held(&lock, paths)? {
        return Ok(StopOutcome::Graceful);
    }
    if read_pid(&paths.pid)?.as_ref() != Some(&record) {
        return Ok(StopOutcome::Refused(
            "Daemon PID record changed while stopping".into(),
        ));
    }
    let Some(process) = system
        .process(pid)
        .filter(|p| record.start_time != 0 && p.start_time() == record.start_time)
    else {
        return Ok(StopOutcome::Refused(format!(
            "Refusing to stop pid {pid}: start time does not match"
        )));
    };
    let name = process
        .exe()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    if !name.is_some_and(is_agm_exe) {
        return Ok(StopOutcome::Refused(format!(
            "Refusing to stop pid {pid}: executable is not agm"
        )));
    }
    kill(record.pid, record.start_time)?;
    // TerminateProcess is asynchronous, so the lock is the only reliable signal that the daemon died.
    let forced = Instant::now();
    loop {
        if !lock_is_held(&lock, paths)? {
            // Only clean up files that still describe the daemon we just stopped.
            if read_pid(&paths.pid)?.as_ref() == Some(&record) {
                remove_if_present(&paths.pid)?;
                remove_if_present(&paths.stop)?;
            }
            return Ok(StopOutcome::Forced);
        }
        if forced.elapsed() >= FORCED_LOCK_TIMEOUT {
            bail!(
                "Forced stop of pid {} did not release {} within {}s",
                record.pid,
                paths.lock.display(),
                FORCED_LOCK_TIMEOUT.as_secs()
            );
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn restart(
    paths: &DaemonPaths,
    timeout: Duration,
    kill: &dyn Fn(u32, u64) -> Result<()>,
    start: &dyn Fn() -> Result<PidRecord>,
) -> Result<(StopOutcome, Option<PidRecord>)> {
    let outcome = stop(paths, timeout, kill)?;
    let record = if matches!(outcome, StopOutcome::Refused(_)) {
        None
    } else {
        Some(start()?)
    };
    Ok((outcome, record))
}

fn is_agm_exe(name: &str) -> bool {
    #[cfg(windows)]
    {
        // Windows executable names compare case-insensitively.
        name.eq_ignore_ascii_case("agm") || name.eq_ignore_ascii_case("agm.exe")
    }
    #[cfg(not(windows))]
    {
        matches!(name, "agm" | "agm.exe")
    }
}

fn open_lock(paths: &DaemonPaths) -> Result<Option<File>> {
    match File::open(&paths.lock) {
        Ok(lock) => Ok(Some(lock)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("Open {}", paths.lock.display())),
    }
}

fn lock_is_held(lock: &File, paths: &DaemonPaths) -> Result<bool> {
    match lock.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(err)) => {
            Err(err).with_context(|| format!("Check {}", paths.lock.display()))
        }
    }
}

fn already_running(paths: &DaemonPaths) -> anyhow::Error {
    match read_pid(&paths.pid) {
        Ok(Some(record)) => anyhow::anyhow!("agm daemon is already running (pid {})", record.pid),
        _ => anyhow::anyhow!("agm daemon is already running (PID unavailable)"),
    }
}

fn publish(path: &Path, tmp: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::create_new(tmp).with_context(|| format!("Create {}", tmp.display()))?;
    let written = file.write_all(bytes);
    drop(file);
    if let Err(err) = written.and_then(|()| fs::rename(tmp, path)) {
        let context = match remove_if_present(tmp) {
            Ok(()) => format!("Publish {}", path.display()),
            Err(cleanup) => format!("Publish {} (cleanup failed: {cleanup:#})", path.display()),
        };
        return Err(err).context(context);
    }
    Ok(())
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
