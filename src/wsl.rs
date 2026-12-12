//! Pure cross-platform helpers for reading WSL data and running commands inside a distro.
//!
//! Path conversion never touches the filesystem, so the same code is exercised by tests on Windows and Linux.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

/// Distro names may only contain characters WSL itself accepts (`Ubuntu-D`, `Ubuntu-22.04`).
pub(crate) fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !matches!(distro, "." | "..")
        && !distro.starts_with('-')
        && distro
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// An absolute Linux path with no control characters and no `..` component.
pub(crate) fn safe_linux_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == "..")
}

fn trim_posix(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".into()
    } else {
        trimmed.into()
    }
}

/// `//wsl.localhost/<distro>/...` or `//wsl$/<distro>/...` (backslashes already normalised) → `<distro>/...`.
fn wsl_unc_rest(path: &str) -> Option<&str> {
    let lower = path.to_ascii_lowercase();
    [
        "//wsl.localhost/",
        "//wsl$/",
        "//?/unc/wsl.localhost/",
        "//?/unc/wsl$/",
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix).map(|_| &path[prefix.len()..]))
}

/// Convert a Windows or WSL path to the Linux path WSL sees.
pub fn win_to_wsl_path(path: &str) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    let normalized = path.replace('\\', "/");
    let rest = normalized.strip_prefix("//?/").unwrap_or(&normalized);

    if let Some(unc) = wsl_unc_rest(&normalized) {
        let (distro, tail) = unc.split_once('/').unwrap_or((unc, ""));
        if !valid_distro(distro) {
            return None;
        }
        return Some(trim_posix(&format!("/{tail}")));
    }
    if rest.starts_with('/') {
        // A non-WSL UNC share has no Linux equivalent, and `//x` is not a POSIX path here.
        if rest.starts_with("//") {
            return None;
        }
        return Some(trim_posix(rest));
    }

    let bytes = rest.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let tail = &rest[2..];
        if tail.is_empty() {
            return Some(format!("/mnt/{drive}"));
        }
        let tail = tail.strip_prefix('/')?.trim_end_matches('/');
        return Some(if tail.is_empty() {
            format!("/mnt/{drive}")
        } else {
            format!("/mnt/{drive}/{tail}")
        });
    }
    None
}

/// Convert an absolute Linux path back to the Windows path that reaches it.
pub fn wsl_to_win_path(distro: &str, linux_path: &str) -> Option<String> {
    if !safe_linux_path(linux_path) {
        return None;
    }
    let parts: Vec<&str> = linux_path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if let [mnt, drive, rest @ ..] = parts.as_slice()
        && *mnt == "mnt"
        && drive.len() == 1
        && drive.as_bytes()[0].is_ascii_alphabetic()
    {
        let drive = drive.to_ascii_uppercase();
        return Some(if rest.is_empty() {
            format!("{drive}:\\")
        } else {
            format!("{drive}:\\{}", rest.join("\\"))
        });
    }
    if !valid_distro(distro) {
        return None;
    }
    let mut win = format!(r"\\wsl.localhost\{distro}");
    if parts.is_empty() {
        win.push('\\');
    }
    for part in parts {
        win.push('\\');
        win.push_str(part);
    }
    Some(win)
}

/// Join the segments of a Linux path onto an arbitrary Windows root.
fn join_under(base: &Path, linux_path: &str) -> Option<PathBuf> {
    if !safe_linux_path(linux_path) {
        return None;
    }
    let relative: PathBuf = linux_path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    Some(base.join(relative))
}

/// Resolve a Linux path under `root` (hermetic root for tests: the `AGM_WSL_ROOT` variant of [`unc_path`]).
pub fn unc_path_under(root: &Path, linux_path: &str) -> Option<PathBuf> {
    join_under(root, linux_path)
}

/// Windows path that reads `linux_path` from `distro`, honouring `AGM_WSL_ROOT` for offline tests.
pub fn unc_path(distro: &str, linux_path: &str) -> Option<PathBuf> {
    if !valid_distro(distro) {
        return None;
    }
    if let Some(root) = std::env::var_os("AGM_WSL_ROOT") {
        return unc_path_under(Path::new(&root), linux_path);
    }
    join_under(Path::new(&format!(r"\\wsl.localhost\{distro}")), linux_path)
}

/// Resolve the agy app-data root, preferring the standard location and falling back to the snap install.
pub fn resolve_wsl_agy_root(
    distro: &str,
    home: &str,
    override_dir: Option<&str>,
) -> Option<PathBuf> {
    resolve_wsl_agy_root_with(distro, home, override_dir, unc_path)
}

/// [`resolve_wsl_agy_root`] with an injectable path resolver, so tests can use a temporary root.
pub fn resolve_wsl_agy_root_with(
    distro: &str,
    home: &str,
    override_dir: Option<&str>,
    unc: impl Fn(&str, &str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        if dir.trim().is_empty() {
            return None;
        }
        return Some(if dir.starts_with('/') {
            unc(distro, dir)?
        } else {
            PathBuf::from(dir)
        });
    }
    let standard = unc(distro, &format!("{home}/.gemini/antigravity-cli"))?;
    let snap = unc(
        distro,
        &format!("{home}/snap/antigravity-cli/common/.gemini/antigravity-cli"),
    )?;
    Some(if standard.is_dir() {
        standard
    } else if snap.is_dir() {
        snap
    } else {
        standard
    })
}

/// Resolve the codex sessions root, honouring an explicit override.
pub fn resolve_wsl_codex_root(
    distro: &str,
    home: &str,
    override_dir: Option<&str>,
) -> Option<PathBuf> {
    match override_dir {
        Some(dir) if dir.trim().is_empty() => None,
        Some(dir) if dir.starts_with('/') => unc_path(distro, dir),
        Some(dir) => Some(PathBuf::from(dir)),
        None => unc_path(distro, &format!("{home}/.codex/sessions")),
    }
}

/// The `wsl.exe` binary; `AGM_WSL_BIN` overrides it for tests and unusual installs.
pub fn wsl_bin() -> String {
    std::env::var("AGM_WSL_BIN").unwrap_or_else(|_| "wsl.exe".into())
}

/// Quote `s` for a POSIX shell, escaping embedded single quotes.
pub fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// argv for `wsl.exe` that runs `inner_cmd` under a `timeout` inside `distro`.
pub fn build_wsl_timeout_argv(
    distro: &str,
    linux_cwd: &str,
    timeout_secs: u64,
    inner_cmd: &str,
) -> Vec<String> {
    vec![
        "-d".into(),
        distro.into(),
        "--cd".into(),
        linux_cwd.into(),
        "--".into(),
        "bash".into(),
        "-lc".into(),
        format!("timeout {timeout_secs} {inner_cmd}"),
    ]
}

/// Build a quiet `wsl.exe` command for `distro`, optionally starting in `linux_cwd`.
pub fn build_wsl_command(distro: &str, linux_cwd: Option<&str>, shell_cmd: &str) -> Command {
    let mut command = crate::proc::quiet_command(wsl_bin());
    command.stdin(Stdio::null());
    command.args(["-d", distro]);
    if let Some(cwd) = linux_cwd {
        command.args(["--cd", cwd]);
    }
    command.args(["--", "bash", "-lc", shell_cmd]);
    command
}

/// Detect `$HOME` inside `distro`, caching one probe per distro for the process lifetime.
pub fn detect_wsl_home(distro: &str) -> Result<String> {
    anyhow::ensure!(valid_distro(distro), "invalid WSL distro");
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let shared = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(home) = shared.get(distro) {
            return Ok(home.clone());
        }
    }

    let output = build_wsl_command(distro, Some("/tmp"), "printf '%s' \"$HOME\"")
        .output()
        .with_context(|| format!("run {distro} to detect $HOME"))?;
    if !output.status.success() {
        bail!("WSL {distro} $HOME probe exited with {}", output.status);
    }
    let home = String::from_utf8(output.stdout).context("WSL $HOME is not UTF-8")?;
    let home = home.trim();
    if !safe_linux_path(home) {
        bail!("unexpected WSL $HOME for {distro}: {home:?}");
    }
    let home = home.to_string();
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(distro.to_string(), home.clone());
    Ok(home)
}

pub fn build_wsl_spawn_argv(
    exe: &str,
    distro: &str,
    cwd: &str,
    account: &str,
    inner: Vec<String>,
) -> Vec<String> {
    let mut args = vec![
        exe.into(),
        "wsl-exec".into(),
        "--distro".into(),
        distro.into(),
        "--cd".into(),
        cwd.into(),
        "--account".into(),
        account.into(),
        "--".into(),
    ];
    args.extend(inner);
    args
}

fn merged_wslenv(existing: &str) -> String {
    let required = [
        "HC_TERMINAL_ID/u",
        "AGM_RUN_ID/u",
        "AGM_HOME/p",
        "AGM_ACCOUNT/u",
    ];
    existing
        .split(':')
        .filter(|entry| {
            !entry.is_empty()
                && !required
                    .iter()
                    .any(|key| key.split('/').next() == entry.split('/').next())
        })
        .chain(required)
        .collect::<Vec<_>>()
        .join(":")
}

#[test]
fn wslenv_preserves_other_entries_and_replaces_managed_flags_once() {
    let env = merged_wslenv("LANG:AGM_HOME/u:DATA/l:AGM_HOME/p:HC_TERMINAL_ID/u");
    assert_eq!(
        env,
        "LANG:DATA/l:HC_TERMINAL_ID/u:AGM_RUN_ID/u:AGM_HOME/p:AGM_ACCOUNT/u"
    );
    assert_eq!(merged_wslenv(&env), env);
}

pub fn spawn_command(distro: &str, cwd: &str, account: &str, argv: &[String]) -> Result<Command> {
    anyhow::ensure!(
        valid_distro(distro) && safe_linux_path(cwd) && !argv.is_empty(),
        "invalid WSL launch"
    );
    // hc sets HC_TERMINAL_ID only in the spawned child. Keep the command static across both shells.
    let env = merged_wslenv(&std::env::var("WSLENV").unwrap_or_default());
    let mut cmd = crate::proc::quiet_command(wsl_bin());
    cmd.stdin(std::process::Stdio::inherit());
    // Only the interactive helper must stay attached to hc's existing console.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0);
    cmd.env("WSLENV", env)
        .env("AGM_ACCOUNT", account)
        .args([
            "-d",
            distro,
            "--cd",
            cwd,
            "--exec",
            "/bin/bash",
            "-lc",
            r#"exec -- "$@""#,
            "_",
        ])
        .args(argv);
    Ok(cmd)
}

/// Diagnostics for one configured WSL account. Paths are included only for enabled tools.
#[derive(serde::Serialize, Debug)]
pub struct WslCheck {
    pub account: String,
    pub distro: String,
    pub home: Option<String>,
    pub tools: BTreeMap<String, String>,
    pub roots: BTreeMap<String, PathBuf>,
    pub warnings: Vec<String>,
}

/// One login per account. Never invoke the tools or print profile output or credentials.
const LOGIN_PROBE: &str = r#"
[[ -d "$HOME" ]] || exit 42
printf '\nAGM_HOME\t%s\n' "$HOME"
for tool in "$@"; do
    if path=$(type -P -- "$tool"); then
        printf 'AGM_TOOL\t%s\t%s\n' "$tool" "$path"
    fi
done
"#;

fn probe_worker<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if let Err(mpsc::SendError(late_result)) = tx.send(work()) {
            // The host already reported a timeout or cancelled the probe. No receiver can retry.
            drop(late_result);
        }
    });
    rx
}

fn probe_login(distro: &str, tools: &[String], deadline: Instant) -> Result<String> {
    const OUTPUT_LIMIT: usize = 64 * 1024;
    anyhow::ensure!(valid_distro(distro), "missing or invalid WSL distro");
    // Start timeout *before* bash so a stuck login profile is covered in Linux too.
    let mut cmd = crate::proc::quiet_command(wsl_bin());
    cmd.args([
        "-d",
        distro,
        "--cd",
        "/tmp",
        "--exec",
        "/usr/bin/timeout",
        "-k",
        "1s",
        "4s",
        "/bin/bash",
        "-lc",
        LOGIN_PROBE,
        "_",
    ])
    .args(tools)
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().context("cannot start WSL distro probe")?;
    let stdout = child.stdout.take().context("missing WSL stdout")?;
    let rx = probe_worker(move || {
        let mut output = Vec::new();
        stdout
            .take(OUTPUT_LIMIT as u64 + 1)
            .read_to_end(&mut output)
            .map(|_| output)
    });
    // A hung wrapper or a descendant holding stdout must not block the host.
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let output = (|| -> Result<Vec<u8>> {
        while !crate::proc::gate_shell_exited(&mut child)? {
            let left = remaining();
            anyhow::ensure!(!left.is_zero(), "WSL distro host timeout");
            std::thread::sleep(left.min(Duration::from_millis(20)));
        }
        let output = rx
            .recv_timeout(remaining())
            .context("WSL stdout timeout")??;
        anyhow::ensure!(output.len() <= OUTPUT_LIMIT, "WSL login output too large");
        Ok(output)
    })();
    let output = output.map_err(|err| match crate::proc::kill_gate_tree(&mut child) {
        Some(report) if report.survivors.is_empty() => err,
        Some(report) => err.context(format!(
            "WSL probe processes still running: {:?}",
            report.survivors
        )),
        None => err.context("could not verify WSL probe cleanup"),
    })?;
    let status = child.wait()?;
    match status.code() {
        // Decode only a successful Linux response. Windows failures may print UTF-16.
        Some(0) => String::from_utf8(output).context("WSL login output is not UTF-8"),
        Some(42) => bail!("WSL login HOME directory unavailable"),
        Some(124 | 137) => bail!("WSL distro login timeout"),
        _ => bail!("WSL distro login failed ({status})"),
    }
}

fn check_roots(
    cfg: crate::config::AccountCfg,
    home: &str,
) -> (BTreeMap<String, PathBuf>, Vec<String>) {
    let distro = cfg.distro.as_deref().unwrap_or_default();
    let mut roots = BTreeMap::new();
    let mut warnings = Vec::new();
    let readable = |path: &PathBuf| std::fs::read_dir(path).is_ok();
    if !unc_path(distro, home).as_ref().is_some_and(readable) {
        warnings.push("WSL HOME inaccessible via UNC".into());
    }
    for tool in cfg.tools {
        let root = match tool.as_str() {
            "agy" => resolve_wsl_agy_root(distro, home, cfg.agy_dir.as_deref()),
            "codex" => resolve_wsl_codex_root(distro, home, cfg.codex_dir.as_deref()),
            _ => continue,
        };
        if !root.as_ref().is_some_and(readable) {
            warnings.push(format!("{tool} log root inaccessible via UNC or override"));
        }
        if let Some(path) = root {
            roots.insert(tool, path);
        }
    }
    (roots, warnings)
}

/// Check WSL independently of local machine health. A failed account cannot abort the rest.
pub fn check_accounts(cfg: &crate::config::Config) -> Vec<WslCheck> {
    let mut checks = Vec::new();
    for (name, account) in &cfg.accounts {
        if account.env != crate::config::AccountEnv::Wsl {
            continue;
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut check = WslCheck {
            account: name.clone(),
            distro: account.distro.clone().unwrap_or_default(),
            home: None,
            tools: BTreeMap::new(),
            roots: BTreeMap::new(),
            warnings: Vec::new(),
        };
        let output = match probe_login(&check.distro, &account.tools, deadline) {
            Ok(output) => output,
            Err(err) => {
                check.warnings.push(format!("{err:#}"));
                checks.push(check);
                continue;
            }
        };
        for line in output.lines() {
            if let Some(home) = line
                .strip_prefix("AGM_HOME\t")
                .filter(|s| safe_linux_path(s))
            {
                check.home = Some(home.to_owned());
            } else if let Some((tool, path)) = line
                .strip_prefix("AGM_TOOL\t")
                .and_then(|s| s.split_once('\t'))
                && account.tools.iter().any(|t| t == tool)
                && safe_linux_path(path)
            {
                check.tools.insert(tool.to_owned(), path.to_owned());
            }
        }
        if check.home.is_none() {
            check
                .warnings
                .push("missing or invalid WSL login HOME".into());
        }
        for tool in &account.tools {
            if !check.tools.contains_key(tool) {
                check
                    .warnings
                    .push(format!("{tool} missing from WSL login PATH"));
            }
        }
        check.home = account.home.clone().or(check.home);
        // Even directory metadata on a disconnected UNC share can block the caller.
        if let Some(home) = check.home.clone() {
            let cfg = account.clone();
            let rx = probe_worker(move || check_roots(cfg, &home));
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((roots, warnings)) => {
                    check.roots = roots;
                    check.warnings.extend(warnings);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    check.warnings.push("WSL UNC timeout".into())
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    check.warnings.push("WSL UNC probe failed".into())
                }
            }
        }
        checks.push(check);
    }
    checks
}
