//! Pure cross-platform helpers for reading WSL data and running commands inside a distro.
//!
//! Path conversion never touches the filesystem, so the same code is exercised by tests on Windows and Linux.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result, bail};

/// Distro names may only contain characters WSL itself accepts (`Ubuntu-D`, `Ubuntu-22.04`).
fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && distro
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// An absolute Linux path with no control characters and no `..` component.
fn safe_linux_path(path: &str) -> bool {
    path.starts_with('/')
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
    ["//wsl.localhost/", "//wsl$/"]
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

    if let Some(unc) = wsl_unc_rest(rest) {
        let (distro, tail) = unc.split_once('/').unwrap_or((unc, ""));
        if distro.is_empty() {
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
        let tail = tail.strip_prefix('/')?;
        let tail = tail.trim_end_matches('/');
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
    let parts: Vec<&str> = linux_path.split('/').filter(|part| !part.is_empty()).collect();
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
    let relative: PathBuf = linux_path.split('/').filter(|part| !part.is_empty()).collect();
    Some(base.join(relative))
}

/// Resolve a Linux path under `root` (hermetic root for tests: the `AGM_WSL_ROOT` variant of [`unc_path`]).
pub fn unc_path_under(root: &Path, linux_path: &str) -> Option<PathBuf> {
    join_under(root, linux_path)
}

/// Windows path that reads `linux_path` from `distro`, honouring `AGM_WSL_ROOT` for offline tests.
pub fn unc_path(distro: &str, linux_path: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("AGM_WSL_ROOT") {
        return unc_path_under(Path::new(&root), linux_path);
    }
    if !valid_distro(distro) {
        return None;
    }
    join_under(Path::new(&format!(r"\\wsl.localhost\{distro}")), linux_path)
}

/// Resolve the agy app-data root, preferring the standard location and falling back to the snap install.
pub fn resolve_wsl_agy_root(distro: &str, home: &str, override_dir: Option<&str>) -> Option<PathBuf> {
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
pub fn resolve_wsl_codex_root(distro: &str, home: &str, override_dir: Option<&str>) -> Option<PathBuf> {
    match override_dir {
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
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let shared = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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
    if !home.starts_with('/') || home.contains('\n') || home.contains('\r') {
        bail!("unexpected WSL $HOME for {distro}: {home:?}");
    }
    let home = home.to_string();
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(distro.to_string(), home.clone());
    Ok(home)
}
