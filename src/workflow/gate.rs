use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

pub struct GateJob {
    pub task_id: String,
    pub cwd: String,
    pub cmd: String,
    pub timeout: Duration,
}

pub struct GateOutcome {
    pub ok: bool,
    pub output: String,
}

pub trait GateExec {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome>;
}

pub struct ShellGate;

impl GateExec for ShellGate {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let outcome = run_gate(&job).unwrap_or_else(|err| GateOutcome {
                ok: false,
                output: format!("gate {}: {err:#}", job.task_id),
            });
            let _ = tx.send(outcome);
        });
        rx
    }
}

fn run_gate(job: &GateJob) -> Result<GateOutcome> {
    let mut outcome = GateOutcome {
        ok: true,
        output: String::new(),
    };
    for segment in super::meta::split_gate(&job.cmd) {
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new("cmd");
            command
                .args(["/D", "/S", "/C"])
                .raw_arg(format!("\"{segment}\""));
            command
        };
        #[cfg(unix)]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", &segment]);
            command
        };
        let mut child = command
            .current_dir(&job.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("start gate segment: {segment}"))?;
        let stdout = child.stdout.take().context("gate stdout missing")?;
        let stderr = child.stderr.take().context("gate stderr missing")?;
        let stdout = thread::spawn(move || read_tail(stdout));
        let stderr = thread::spawn(move || read_tail(stderr));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().context("poll gate shell")? {
                break status;
            }
            if started.elapsed() >= job.timeout {
                let report = crate::proc::kill_child_tree(&mut child);
                let mut output = format!(
                    "gate timed out after {} s: {segment}",
                    job.timeout.as_secs()
                );
                match report {
                    Some(report) if !report.survivors.is_empty() => {
                        output
                            .push_str(&format!("\nsurviving process PIDs: {:?}", report.survivors));
                    }
                    None => output.push_str("\ncould not verify gate process cleanup"),
                    _ => {}
                }
                // Descendants may still hold the pipes; do not wait for their EOF on timeout.
                return Ok(GateOutcome { ok: false, output });
            }
            thread::sleep(Duration::from_millis(200));
        };
        let stdout = stdout
            .join()
            .map_err(|_| anyhow::anyhow!("gate stdout reader panicked"))??;
        let stderr = stderr
            .join()
            .map_err(|_| anyhow::anyhow!("gate stderr reader panicked"))??;
        outcome = GateOutcome {
            ok: status.success(),
            output: format!(
                "$ {segment}\nexit {}\n{stdout}\n{stderr}",
                status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| status.to_string())
            ),
        };
        if !outcome.ok {
            break;
        }
    }
    Ok(outcome)
}

fn read_tail(mut reader: impl Read) -> io::Result<String> {
    const LIMIT: usize = 64 * 1024;
    let mut tail = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        tail.extend_from_slice(&buffer[..count]);
        if tail.len() > LIMIT {
            tail.drain(..tail.len() - LIMIT);
        }
    }
    Ok(String::from_utf8_lossy(&tail).into_owned())
}

/// Added lint-bypass lines in JS/TS sources and any change to an ESLint config.
pub fn lint_bypass_violations(diff: &str) -> Vec<String> {
    const BAD: [&str; 3] = ["eslint-disable", "@ts-ignore", "@ts-nocheck"];
    const JS_TS: [&str; 8] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];

    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            current = None;
            if let Some((_, path)) = rest.rsplit_once(" b/") {
                let path = path.trim();
                if is_eslint_config(path) {
                    out.push(format!("{path}: ESLint config changed"));
                }
            }
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            current = rest.strip_prefix("b/").map(str::to_string);
        }
        if line.starts_with('+')
            && !line.starts_with("+++")
            && let Some(path) = &current
            && JS_TS.iter().any(|ext| path.ends_with(ext))
            && BAD.iter().any(|token| line.contains(token))
        {
            let text: String = line[1..].trim().chars().take(200).collect();
            out.push(format!("{path}: {text}"));
        }
    }
    out
}

fn is_eslint_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with("eslint.config.") && name.len() > "eslint.config.".len())
        || name.starts_with(".eslintrc")
}
