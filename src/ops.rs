//! Các lệnh v1 của binary `agm`: daemon, send, inbox, reply, spawn, kill, interrupt, rotate, budget, policy, link, ask, hook, ps.

use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use agmag::actions::{
    self, Caller, CleanupCandidate, SpawnReq, classify_caller, eligible_cleanups,
    execute_cleanup_batch,
};
use agmag::config::Config;
use agmag::git::GitCli;
use agmag::hc::{Hc, HcCli, effective_cwd, terminal_row_from};
use agmag::launch::{
    check_claude_hook_installed, extract_launch_argv, parse_cmd_tokens, parse_launch_spec,
};
use agmag::proc::quiet_command;
use agmag::store::{BudgetRow, HeadlessRun, MessageRow, RunFilter, Store};
use agmag::{correlate, daemon, policy, report, rotation, runs};

pub fn hc_terminal() -> Option<String> {
    std::env::var("HC_TERMINAL_ID")
        .ok()
        .filter(|s| !s.is_empty())
}

pub fn run_env() -> Option<String> {
    std::env::var_os(runs::RUN_ENV)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string_lossy().into_owned())
}

pub fn run_caller_party(value: &str) -> String {
    runs::parse_run_env(value).map_or_else(|| "run:?".into(), runs::run_party)
}

/// Ai đang gọi: người dùng (TTY, terminal gọi không phải agent) hay agent. Hỏi y/N khi cần xác nhận.
/// Fail-closed (`actions::detect_caller`): không chắc thì là agent.
pub fn caller(store: &Store, yes: bool, needs_confirm: Option<&str>) -> Result<Caller> {
    if let Some(value) = run_env() {
        return Ok(Caller::Agent(Some(run_caller_party(&value))));
    }
    let term = hc_terminal();
    let tty = std::io::stdin().is_terminal();
    let first = actions::detect_caller(store, &HcCli::default(), term.as_deref(), tty, yes);
    let Caller::User { confirmed } = first else {
        return Ok(first);
    };
    if confirmed {
        return Ok(first);
    }
    let Some(question) = needs_confirm else {
        return Ok(first);
    };
    eprint!("{question} [y/N] ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(classify_caller(
        term.as_deref(),
        false,
        tty,
        matches!(line.trim(), "y" | "Y" | "yes" | "có"),
    ))
}

pub fn print_json(v: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

pub fn messages_prune(store: &Store, older_than: &str, dry_run: bool, now: i64) -> Result<()> {
    if !dry_run {
        let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        actions::require_human(
            store,
            &HcCli::default(),
            hc_terminal().as_deref(),
            tty,
            "messages prune: only the user at an interactive terminal may delete messages",
        )?;
    }
    let cutoff = now.saturating_sub(agmag::history::parse_age(older_than)?);
    let preview = store.prune(cutoff, true)?;
    println!(
        "Would prune {} messages, {} resolved inbox items, {} runs older than {older_than} \
         (keeping {} messages of active runs/workflows; {} open inbox items untouched).",
        preview.messages, preview.inbox, preview.runs, preview.kept_messages, preview.open_inbox,
    );
    if dry_run {
        return Ok(());
    }

    std::io::stdout().flush()?;
    eprint!("Delete these rows? [y/N] ");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim(), "y" | "yes") {
        println!("Cancelled.");
        return Ok(());
    }

    let report = store.prune(cutoff, false)?;
    store.log_action(
        "user",
        "messages_prune",
        "messages",
        &serde_json::to_string(&report)?,
        true,
        now,
    )?;
    println!(
        "Pruned {} messages, {} resolved inbox items, {} runs older than {older_than} \
         (kept {} messages of active runs/workflows; {} open inbox items untouched).",
        report.messages, report.inbox, report.runs, report.kept_messages, report.open_inbox,
    );
    Ok(())
}

// ---------- headless runs ----------

pub fn run_start(
    store: &Store,
    mut req: runs::StartReq,
    prompt_file: Option<&Path>,
    json_out: bool,
    now: i64,
) -> Result<()> {
    if let Some(file) = prompt_file {
        req.prompt = Some(
            std::fs::read_to_string(file)
                .with_context(|| format!("read run prompt from {}", file.display()))?,
        );
    }
    if let Some(worktree) = req.worktree.as_mut().filter(|path| !path.trim().is_empty()) {
        let absolute = std::path::absolute(&*worktree)
            .with_context(|| format!("resolve run worktree {worktree:?}"))?;
        *worktree = absolute
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("absolute run worktree is not valid UTF-8"))?;
    }
    let parent = hc_terminal().unwrap_or_else(|| {
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            "user".into()
        } else {
            "agent".into()
        }
    });
    let run = runs::start(store, req, &parent, now)?;
    if json_out {
        return print_json(&json!({"id": run.id, "run": runs::run_party(run.id)}));
    }
    println!("{}", run.id);
    Ok(())
}

pub fn run_finish(
    store: &Store,
    id: i64,
    mut req: runs::FinishReq,
    detail_file: Option<&Path>,
    json_out: bool,
    now: i64,
) -> Result<()> {
    if let Some(file) = detail_file {
        req.detail = Some(
            std::fs::read_to_string(file)
                .with_context(|| format!("read run detail from {}", file.display()))?,
        );
    }
    let run = runs::finish(store, id, &req, now)?;
    if json_out {
        return print_json(&run);
    }
    println!("Finished run:{id} ({})", run.status);
    Ok(())
}

pub fn run_ls(store: &Store, filter: &RunFilter, json_out: bool) -> Result<()> {
    let rows = store.runs(filter)?;
    if json_out {
        return print_json(&rows);
    }
    println!("{}", runs::ls_text(&rows, filter.now_ms).trim_end());
    Ok(())
}

pub fn run_show(store: &Store, id: i64, json_out: bool, now: i64) -> Result<()> {
    if !json_out {
        print!("{}", runs::show_text(store, id, now)?);
        return Ok(());
    }

    #[derive(serde::Serialize)]
    struct RunView {
        #[serde(flatten)]
        run: HeadlessRun,
        messages: Vec<MessageRow>,
        asked: bool,
    }

    let tx = store.conn().unchecked_transaction()?;
    let view = RunView {
        run: store
            .run(id)?
            .with_context(|| format!("unknown run:{id}"))?,
        messages: store.messages_for_run(id)?,
        asked: runs::asked(store, id)?,
    };
    tx.commit()?;
    print_json(&view)
}

pub fn run_prompt(store: &Store, id: i64, note: Option<&str>) -> Result<()> {
    let run = store
        .run(id)?
        .with_context(|| format!("unknown run:{id}"))?;
    let mut out = std::io::stdout().lock();
    out.write_all(run.prompt.as_bytes())?;
    if let Some(note) = note {
        write!(out, "\n\nUser note (retake of run:{id}): {note}")?;
    }
    out.flush()?;
    Ok(())
}

pub fn run_cancel(store: &Store, batch: &str, json_out: bool, now: i64) -> Result<()> {
    runs::cancel_batch(store, batch, now)?;
    if json_out {
        return print_json(&json!({"batch": batch, "cancelled": true}));
    }
    println!("Cancelled batch {batch}");
    Ok(())
}

pub fn run_check(store: &Store, batch: &str) -> Result<()> {
    let status = if runs::batch_cancelled(store, batch)? {
        "cancelled"
    } else {
        "active"
    };
    println!("{status}");
    Ok(())
}

// ---------- branch ----------

pub fn branch_get(file: &Path, entry: &str, json_out: bool) -> Result<()> {
    let Some(fields) = agmag::branches::get(file, entry)? else {
        bail!("không có mục {entry} trong {}", file.display());
    };
    if json_out {
        return print_json(&json!({"entry": entry, "fields": fields}));
    }
    for (k, v) in fields {
        println!("{k}: {v}");
    }
    Ok(())
}

pub fn branch_set(
    store: &Store,
    file: &Path,
    entry: &str,
    pairs: &[String],
    worktree: Option<&str>,
    json_out: bool,
    cfg: &Config,
) -> Result<()> {
    let mut fields = Vec::new();
    for p in pairs {
        let Some((k, v)) = p.split_once('=') else {
            bail!("đối số '{p}' phải có dạng khóa=giá-trị");
        };
        fields.push((k.to_string(), v.to_string()));
    }
    let req = agmag::branches::BranchUpdate {
        file: file.to_path_buf(),
        entry: entry.to_string(),
        fields,
        worktree: worktree.map(str::to_string),
    };
    let out = agmag::branches::update(
        cfg,
        store,
        &GitCli,
        hc_terminal().as_deref(),
        &req,
        agmag::branches::LOCK_TIMEOUT,
        crate::now_ms(),
    )?;
    if json_out {
        return print_json(&out);
    }
    println!(
        "Updated {} ({})",
        out.entry,
        if out.created { "created" } else { "changed" }
    );
    Ok(())
}

// ---------- skills ----------

fn print_skills_warnings(warnings: &[String]) {
    for warning in warnings {
        eprintln!("agm: skills: {warning}");
    }
}

fn skill_json(skill: &agmag::skills::Skill) -> serde_json::Value {
    json!({
        "name": skill.name,
        "description": skill.description,
        "dir": skill.dir.to_string_lossy(),
        "skill_md": skill.skill_md.to_string_lossy(),
        "uri": format!("skill://{}/SKILL.md", skill.name),
        "builtin": skill.builtin.is_some(),
    })
}

/// Print the catalog from `providers.toml`, with scan warnings on stderr.
pub fn skills_ls(cfg: &Config, json_out: bool) -> Result<()> {
    let cat = agmag::skills::catalog(&cfg.skills);
    print_skills_warnings(&cat.warnings);
    if json_out {
        let skills: Vec<_> = cat.skills.iter().map(skill_json).collect();
        let shadowed: Vec<_> = cat.shadowed.iter().map(skill_json).collect();
        return print_json(&json!({
            "skills": skills,
            "shadowed": shadowed,
            "warnings": cat.warnings,
        }));
    }
    let mut t = comfy_table::Table::new();
    t.load_style(comfy_table::presets::UTF8_FULL_CONDENSED)
        .set_header(["name", "source dir", "description"]);
    for skill in &cat.skills {
        let source = if skill.builtin.is_some() {
            "(built-in)".to_string()
        } else {
            skill.dir.display().to_string()
        };
        t.add_row(vec![
            skill.name.clone(),
            source,
            agmag::skills::short_description(&skill.description),
        ]);
    }
    println!("{t}");
    for skill in &cat.shadowed {
        println!("shadowed: {} ({})", skill.name, skill.dir.display());
    }
    Ok(())
}

/// Print absolute `SKILL.md` paths in input order; requested built-ins are materialized under `home` first.
pub fn skills_resolve(cfg: &Config, home: &Path, csv: &str, json_out: bool) -> Result<()> {
    let mut cat = agmag::skills::catalog(&cfg.skills);
    let root = home
        .join("skills")
        .join(format!("builtin-{}", env!("CARGO_PKG_VERSION")));
    let requested: Vec<&str> = csv.split(',').map(str::trim).collect();
    agmag::skills::materialize_builtins_where(&mut cat, &root, |name| requested.contains(&name))?;
    print_skills_warnings(&cat.warnings);
    let resolved = agmag::skills::resolve(&cat, csv)?;
    if json_out {
        let rows: Vec<_> = resolved
            .iter()
            .map(|(name, path)| json!({"name": name, "path": path.to_string_lossy()}))
            .collect();
        return print_json(&rows);
    }
    for (_, path) in &resolved {
        println!("{}", path.display());
    }
    Ok(())
}

// ---------- daemon ----------

pub fn daemon_replay(store: &Store, file: &Path, now: i64) -> Result<usize> {
    let text = std::fs::read_to_string(file).with_context(|| format!("đọc {}", file.display()))?;
    let mut n = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            daemon::apply_event(store, &v, now)?;
            n += 1;
        }
    }
    Ok(n)
}

fn lock_child_slot(slot: &Mutex<Option<Child>>) -> MutexGuard<'_, Option<Child>> {
    match slot.lock() {
        Ok(guard) => guard,
        Err(err) => {
            // The only state is ownership of one child. Keep its handle available for reaping.
            eprintln!("agm daemon: recovering poisoned hc child slot");
            let guard = err.into_inner();
            slot.clear_poison();
            guard
        }
    }
}

fn reap_hc_child(slot: &Mutex<Option<Child>>) -> bool {
    // Keep shutdown synchronized with the reader until the child has been reaped.
    let mut guard = lock_child_slot(slot);
    let Some(child) = guard.as_mut() else {
        return false;
    };
    // EOF may mean hc already exited. Also tolerate an exit between the check and kill.
    if !matches!(child.try_wait(), Ok(Some(_)))
        && let Err(err) = child.kill()
        && !matches!(child.try_wait(), Ok(Some(_)))
    {
        eprintln!("agm daemon: failed to stop hc events: {err}");
    }
    if let Err(err) = child.wait() {
        eprintln!("agm daemon: failed to reap hc events: {err}");
    }
    *guard = None;
    true
}

/// Vòng lặp nền: luồng `hc events --json` (tự nối lại) + mỗi `interval` giây quét log, ghép, policy, xoay vòng.
pub fn daemon_loop(
    store: &Store,
    cfg: &Config,
    interval: u64,
    mut periodic: impl FnMut(&Store) -> Result<()>,
    should_stop: impl Fn() -> bool,
) -> Result<()> {
    // Keep draining hc events while periodic work calls hc. A full bounded queue could
    // block the event pipe, and dropping events would leave policy with stale state.
    let (tx, rx) = mpsc::channel::<String>();
    let hc_bin = std::env::var("AGM_HC_BIN").unwrap_or_else(|_| "hc".into());
    let stop = Arc::new(AtomicBool::new(false));
    let child_slot = Arc::new(Mutex::new(None));
    {
        let stop = Arc::clone(&stop);
        let child_slot = Arc::clone(&child_slot);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match quiet_command(&hc_bin)
                    .args(["events", "--json"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(mut child) => {
                        let out = child.stdout.take();
                        *lock_child_slot(&child_slot) = Some(child);
                        // A stop that lands between the flag check and the spawn must not block on the pipe.
                        if !stop.load(Ordering::SeqCst)
                            && let Some(out) = out
                        {
                            for line in BufReader::new(out).lines().map_while(Result::ok) {
                                if tx.send(line).is_err() {
                                    break;
                                }
                            }
                        }
                        if !reap_hc_child(&child_slot) {
                            break; // The loop already took the child for cleanup.
                        }
                    }
                    Err(e) => eprintln!("agm daemon: không chạy được `{hc_bin} events`: {e}"),
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }
    let hc = HcCli::default();
    let git = GitCli;
    let mut workflow = agmag::workflow::Engine::new(Box::new(agmag::workflow::gate::ShellGate));
    eprintln!("agm daemon: watching (every {interval}s). Ctrl+C to stop.");
    let mut last: Option<std::time::Instant> = None;
    let result = 'run: {
        while !should_stop() {
            let wait = last.map_or(Duration::ZERO, |l| {
                Duration::from_secs(interval)
                    .saturating_sub(l.elapsed())
                    .min(Duration::from_secs(1))
            });
            match rx.recv_timeout(wait) {
                Ok(line) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&line)
                        && let Err(e) = daemon::apply_event(store, &v, crate::now_ms())
                    {
                        eprintln!("agm daemon: sự kiện lỗi: {e:#}");
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break 'run Err(anyhow::anyhow!("luồng sự kiện hc đã dừng"));
                }
            }
            if should_stop() {
                break;
            }
            if last.is_none_or(|l| l.elapsed() >= Duration::from_secs(interval)) {
                // Rút cạn sự kiện đã đến để policy chạy trên trạng thái mới nhất.
                while let Ok(line) = rx.try_recv() {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        let _ = daemon::apply_event(store, &v, crate::now_ms());
                    }
                }
                last = Some(std::time::Instant::now());
                let now = crate::now_ms();
                // Mỗi bước độc lập: một bước lỗi không làm bỏ qua các bước sau.
                let report = |name: &str, r: Result<()>| {
                    if let Err(e) = r {
                        eprintln!("agm daemon: {name} lỗi: {e:#}");
                    }
                };
                report("quét log", periodic(store));
                report("ghép terminal", correlate::link_all(store).map(|_| ()));
                report("policy", policy::tick(store, cfg, &hc, now));
                report("xoay vòng", rotation::tick(store, cfg, &hc, &git, now));
                report("workflow", workflow.tick(store, cfg, &hc, &git, now));
            }
        }
        Ok(())
    };
    // Reap the exact hc child we spawned; it ignores the stop file on its own.
    stop.store(true, Ordering::SeqCst);
    reap_hc_child(&child_slot);
    result
}

#[cfg(test)]
mod daemon_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cleanup_accepts_an_exited_child() -> Result<()> {
        let mut child = quiet_command(std::env::current_exe()?)
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()?;
        assert!(child.wait()?.success());
        let slot = Mutex::new(Some(child));
        assert!(reap_hc_child(&slot));
        assert!(!reap_hc_child(&slot));
        Ok(())
    }

    #[test]
    fn poisoned_slot_still_allows_child_cleanup_once() -> Result<()> {
        let child = quiet_command(std::env::current_exe()?)
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()?;
        let slot = Mutex::new(Some(child));
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let _guard = lock_child_slot(&slot);
                panic!("simulate a worker failing while holding the child slot");
            });
            assert!(worker.join().is_err());
        });
        assert!(slot.is_poisoned());
        assert!(reap_hc_child(&slot));
        assert!(!slot.is_poisoned());
        assert!(!reap_hc_child(&slot));
        Ok(())
    }

    #[test]
    fn daemon_loop_exits_when_stop_requested() -> Result<()> {
        const CHILD: &str = "AGM_DAEMON_LOOP_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let tmp = tempfile::tempdir()?;
            let out = quiet_command(std::env::current_exe()?)
                .args([
                    "--exact",
                    "ops::daemon_tests::daemon_loop_exits_when_stop_requested",
                ])
                .env(CHILD, "1")
                .env("AGM_HC_BIN", tmp.path().join("missing-hc"))
                .output()?;
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stdout)
            );
            return Ok(());
        }

        let ticks = Cell::new(0);
        daemon_loop(
            &Store::open_in_memory()?,
            &Config::builtin(),
            60,
            |_| {
                ticks.set(ticks.get() + 1);
                Ok(())
            },
            || ticks.get() > 0,
        )?;
        assert_eq!(ticks.get(), 1);
        Ok(())
    }

    const HC_PID_FILE: &str = "AGM_DAEMON_TEST_HC_PID_FILE";

    fn hc_fixture(tmp: &tempfile::TempDir) -> Result<std::path::PathBuf> {
        let source = tmp.path().join("hc.rs");
        let exe = tmp
            .path()
            .join(format!("hc{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(
            &source,
            r#"
use std::{env, fs, io::Write, path::PathBuf, thread, time::{Duration, Instant}};

fn main() {
    assert!(env::args().skip(1).eq(["events", "--json"]));
    let pid_file = PathBuf::from(env::var_os("AGM_DAEMON_TEST_HC_PID_FILE").unwrap());
    let mut launches = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(pid_file.with_extension("launches"))
        .unwrap();
    writeln!(launches, "{}", std::process::id()).unwrap();
    let pending = pid_file.with_extension("tmp");
    fs::write(&pending, std::process::id().to_string()).unwrap();
    fs::rename(pending, &pid_file).unwrap();
    let start = Instant::now();
    while !pid_file.with_extension("stop").exists() && start.elapsed() < Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(10));
    }
}
"#,
        )?;
        let built = quiet_command(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg(source)
            .arg("-o")
            .arg(&exe)
            .output()?;
        assert!(built.status.success(), "{built:?}");
        Ok(exe)
    }

    fn run_isolated(test: &str, tmp: &tempfile::TempDir, pid_file: &std::path::Path) -> Result<()> {
        let out = quiet_command(std::env::current_exe()?)
            .args(["--exact", test])
            .env(HC_PID_FILE, pid_file)
            .env("AGM_HC_BIN", hc_fixture(tmp)?)
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        Ok(())
    }

    fn run_until_hc_starts() -> Result<std::path::PathBuf> {
        let pid_file = std::path::PathBuf::from(std::env::var_os(HC_PID_FILE).unwrap());
        let started = std::time::Instant::now();
        daemon_loop(
            &Store::open_in_memory()?,
            &Config::builtin(),
            60,
            |_| Ok(()),
            || pid_file.is_file() || started.elapsed() >= Duration::from_secs(10),
        )?;
        Ok(pid_file)
    }

    #[test]
    fn daemon_loop_reaps_hc_events_child_on_stop() -> Result<()> {
        if std::env::var_os(HC_PID_FILE).is_none() {
            let tmp = tempfile::tempdir()?;
            return run_isolated(
                "ops::daemon_tests::daemon_loop_reaps_hc_events_child_on_stop",
                &tmp,
                &tmp.path().join("hc.pid"),
            );
        }

        let pid_file = run_until_hc_starts()?;
        let pid = std::fs::read_to_string(&pid_file).context("hc events did not start")?;
        let pid = sysinfo::Pid::from_u32(pid.parse()?);
        let mut system = sysinfo::System::new()?;
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        // Let the fixture exit on its own if the assertion fails against the old loop.
        std::fs::write(pid_file.with_extension("stop"), "")?;
        assert!(
            system.process(pid).is_none(),
            "hc events child {pid} was not reaped"
        );
        Ok(())
    }

    #[test]
    fn daemon_loop_does_not_respawn_hc_events_after_stop() -> Result<()> {
        if std::env::var_os(HC_PID_FILE).is_none() {
            let tmp = tempfile::tempdir()?;
            return run_isolated(
                "ops::daemon_tests::daemon_loop_does_not_respawn_hc_events_after_stop",
                &tmp,
                &tmp.path().join("hc.pid"),
            );
        }

        let pid_file = run_until_hc_starts()?;
        // The event thread sleeps 5s between launches, so give it longer than one cycle.
        std::thread::sleep(Duration::from_secs(7));
        let launches = std::fs::read_to_string(pid_file.with_extension("launches"))?;
        assert_eq!(
            launches.lines().count(),
            1,
            "hc events respawned after the loop stopped: {launches}"
        );
        Ok(())
    }
}

// ---------- tin nhắn & hộp thư ----------

pub fn send(
    store: &Store,
    to: &str,
    kind: &str,
    task: Option<&str>,
    text: &str,
    json_out: bool,
    now: i64,
) -> Result<()> {
    let from = if let Some(value) = run_env() {
        let id = runs::parse_run_env(&value)
            .ok_or_else(|| anyhow::anyhow!("invalid run identity '{value}'"))?;
        runs::run_party(id)
    } else {
        hc_terminal().unwrap_or_else(|| "user".into())
    };
    let m = actions::send(store, &HcCli::default(), &from, to, kind, task, text, now)?;
    if json_out {
        print_json(&m)?;
    } else {
        println!(
            "Message #{} → {}: {}{}",
            m.id,
            m.to,
            m.status,
            m.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        );
    }
    if m.status == "failed" {
        bail!("gửi không thành công: {}", m.detail.unwrap_or_default());
    }
    Ok(())
}

pub fn inbox(store: &Store, all: bool, json_out: bool) -> Result<()> {
    let rows = store.inbox(!all)?;
    if json_out {
        return print_json(&rows);
    }
    if rows.is_empty() {
        println!("Inbox is empty.");
    }
    for r in rows {
        let done = if r.resolved_ms.is_some() {
            " (resolved)"
        } else {
            ""
        };
        println!(
            "#{} [{}{}] {} — {}{done}",
            r.id,
            r.source,
            r.kind.map(|k| format!("/{k}")).unwrap_or_default(),
            r.terminal.unwrap_or_else(|| "-".into()),
            r.text
        );
    }
    Ok(())
}

pub fn reply(store: &Store, id: i64, text: &str, now: i64) -> Result<()> {
    actions::reply(store, &HcCli::default(), id, text, now)?;
    println!("Replied to #{id}.");
    Ok(())
}

// ---------- sinh / dừng agent ----------

pub fn spawn(
    store: &Store,
    cfg: &Config,
    req: &SpawnReq,
    ignore_health: bool,
    now: i64,
) -> Result<()> {
    let caller = caller(store, false, None)?;
    match actions::spawn_as(
        store,
        &HcCli::default(),
        cfg,
        req,
        &caller,
        ignore_health,
        now,
    ) {
        Ok(result) => {
            println!("{}", result.address);
            if !result.warnings.is_empty() {
                eprintln!("warn: {}", result.warnings.join(", "));
            }
            Ok(())
        }
        Err(e) => {
            // Terminal đã mở: vẫn in địa chỉ ra stdout để script biết thợ nào đang chạy (mã thoát 3).
            if let Some(u) = e.downcast_ref::<actions::BriefUndelivered>() {
                println!("{}", u.address);
            }
            Err(e)
        }
    }
}

pub fn stop(store: &Store, target: &str, verb: &str, yes: bool, now: i64) -> Result<()> {
    let app = store
        .terminal(target)?
        .and_then(|t| t.app)
        .unwrap_or_else(|| "?".into());
    // Codex/Claude (hoặc chưa rõ app): luôn phải gõ y — `--yes` không đủ, vì agent có thể tự thêm cờ.
    let yes = yes && app == "opencode";
    let c = caller(store, yes, Some(&format!("{verb} {target} ({app})?")))?;
    let hc = HcCli::default();
    match verb {
        "kill" => actions::kill(store, &hc, &c, target, now)?,
        _ => actions::interrupt(store, &hc, &c, target, now)?,
    }
    println!("Done: {verb} {target}.");
    Ok(())
}

pub fn rotate(store: &Store, target: &str, yes: bool, now: i64) -> Result<()> {
    let Some(t) = store.terminal(target)? else {
        bail!("không biết terminal {target}")
    };
    match t.app.as_deref() {
        Some("opencode") => {
            if rotation::start(store, &t.address, None, true, now)? {
                println!(
                    "Queued {target} for rotation; the daemon will request a handoff when the agent is idle."
                );
            } else {
                println!("{target} is already rotating.");
            }
            Ok(())
        }
        Some(app @ ("claude-code" | "codex")) => {
            if t.handoff_state == "handed_off" {
                bail!("{target} đã bàn giao sang phiên mới rồi; dùng `agm cleanup` để dọn.");
            }
            if !t.managed {
                bail!(
                    "{target} ({app}) là phiên mở tay chưa bật quản lý — chạy `agm manage {target}` trước."
                );
            }
            if rotation::start(store, &t.address, None, true, now)? {
                println!(
                    "Queued {target} ({app}) for handoff and a successor session (the old session is not killed)."
                );
            } else {
                println!("{target} is already in a handoff or has handed off.");
            }
            Ok(())
        }
        other => {
            let c = caller(store, yes, None)?;
            bail!(
                "xoay vòng chưa hỗ trợ {}; hãy tự bàn giao rồi `agm kill {target}`{}",
                other.unwrap_or("app chưa rõ"),
                if matches!(c, Caller::Agent(_)) {
                    " (chỉ người dùng được kill)"
                } else {
                    ""
                }
            );
        }
    }
}

fn claude_settings_home() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("AGM_CLAUDE_HOME") {
        return Some(std::path::PathBuf::from(p));
    }
    dirs::home_dir()
}

pub fn manage(
    store: &Store,
    target: &str,
    off: bool,
    cmd: Option<&str>,
    raw_argv: &[String],
    now: i64,
) -> Result<()> {
    let Some(mut t) = store.terminal(target)? else {
        bail!("không biết terminal {target} (chạy `agm daemon` hoặc `agm ps` trước)");
    };
    if off {
        store.clear_terminal_managed(&t.address)?;
        // Tắt quản lý là hạ quyền nên ai cũng được làm, nhưng nhật ký phải ghi đúng người gọi.
        let who = hc_terminal().unwrap_or_else(|| "user".into());
        store.log_action(&who, "manage", &t.address, "off", true, now)?;
        println!("Automatic management disabled for {}.", t.address);
        return Ok(());
    }
    let hc = HcCli::default();
    let hc_info = hc.get(&t.address).ok();
    if let Some(v) = &hc_info {
        let fresh = terminal_row_from(v);
        if let Some(app) = fresh.app {
            t.app = Some(app);
        }
        // Thư mục người dùng đang đứng (foreground) khi gõ `agm manage`, không phải thư mục
        // lúc tạo shell — câu hỏi xác nhận in `cwd=` và launch_spec lưu đúng thư mục này.
        if let Some(cwd) = effective_cwd(v) {
            t.cwd = Some(cwd);
        }
    }
    let Some(app) = t
        .app
        .as_deref()
        .filter(|a| matches!(*a, "claude-code" | "codex"))
    else {
        bail!(
            "agm manage chỉ hỗ trợ claude-code và codex ({} là {})",
            t.address,
            t.app.as_deref().unwrap_or("không rõ app")
        );
    };
    let Some(cwd) = t.cwd.as_deref().filter(|c| !c.trim().is_empty()) else {
        bail!("không biết cwd của {}", t.address);
    };
    if app == "claude-code" {
        let home = claude_settings_home()
            .context("không tìm thấy thư mục home cho .claude/settings.json")?;
        check_claude_hook_installed(&home)?;
    }
    let argv = if !raw_argv.is_empty() {
        raw_argv.to_vec()
    } else if let Some(c) = cmd {
        parse_cmd_tokens(c)?
    } else if let Some(v) = &hc_info
        && let Some(found) = extract_launch_argv(v, app)
    {
        found
    } else {
        let bin = if app == "claude-code" {
            "claude"
        } else {
            "codex"
        };
        bail!(
            "không đọc được lệnh chạy {app} trực tiếp từ {} — hãy truyền lệnh tường minh qua `agm manage {target} -- {bin} ...`",
            t.address
        );
    };
    let spec = parse_launch_spec(app, &argv, cwd)?;
    let question = format!(
        "Bật quản lý tự động cho {} ({app}): exe={}, args={:?}, cwd={}?",
        t.address, spec.executable, spec.argv, spec.cwd
    );
    // Không nhận --yes: agent chạy ngầm có thể tự truyền --yes để nâng quyền argv cho phiên kế nhiệm.
    let c = caller(store, false, Some(&question))?;
    actions::set_managed_launch(store, &c, &t.address, &spec, now)?;
    println!(
        "Management enabled for {} ({app}): exe={}, args={:?}, cwd={}",
        t.address, spec.executable, spec.argv, spec.cwd
    );
    Ok(())
}

pub fn cleanup(
    store: &Store,
    targets: &[String],
    all: bool,
    _yes: bool,
    json_out: bool,
    now: i64,
) -> Result<()> {
    let candidates = eligible_cleanups(store)?;
    if json_out && targets.is_empty() && !all {
        return print_json(&candidates);
    }
    if candidates.is_empty() {
        if json_out {
            return print_json(&serde_json::json!({"done": 0, "skipped": [], "errors": []}));
        }
        println!("No handed-off sessions are ready for cleanup.");
        return Ok(());
    }

    let selected: Vec<CleanupCandidate> = if all {
        candidates.clone()
    } else if !targets.is_empty() {
        let mut chosen = Vec::new();
        for t in targets {
            let Some(item) = candidates
                .iter()
                .find(|c| c.old_terminal == *t || c.old_name.as_deref() == Some(t.as_str()))
            else {
                bail!("terminal '{t}' không nằm trong danh sách đủ điều kiện dọn dẹp");
            };
            if !chosen
                .iter()
                .any(|x: &CleanupCandidate| x.rotation_id == item.rotation_id)
            {
                chosen.push(item.clone());
            }
        }
        chosen
    } else {
        print_cleanup_candidates(&candidates);
        if !std::io::stdin().is_terminal() {
            bail!("cần chỉ định terminal, `--all` hoặc chạy ở terminal tương tác để chọn");
        }
        eprint!("Select items to clean up (e.g. 1,2 or all; Enter cancels): ");
        std::io::stderr().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        let indices = parse_selection(line.trim(), candidates.len())?;
        if indices.is_empty() {
            println!("Cancelled.");
            return Ok(());
        }
        indices
            .into_iter()
            .map(|idx| candidates[idx].clone())
            .collect()
    };

    if targets.is_empty() && !all {
        // Đã hiển thị bảng ở trên; giờ chỉ hiện danh sách đã chốt.
        println!("Will clean up {} item(s):", selected.len());
    } else {
        print_cleanup_candidates(&selected);
    }
    let prompt = format!(
        "Confirm cleanup of {} handed-off session(s)?",
        selected.len()
    );
    // Batch cleanup always requires one typed confirmation, including --yes.
    // A cached app classification must never authorize a protected live target.
    let c = caller(store, false, Some(&prompt))?;
    if !matches!(c, Caller::User { confirmed: true }) {
        println!("Cancelled.");
        return Ok(());
    }
    let report = execute_cleanup_batch(store, &HcCli::default(), &c, &selected, now)?;
    if json_out {
        return print_json(&report);
    }
    println!(
        "Cleanup finished: {} cleaned, {} skipped, {} errors.",
        report.done,
        report.skipped.len(),
        report.errors.len()
    );
    for s in &report.skipped {
        println!("  [skipped] {s}");
    }
    for e in &report.errors {
        println!("  [error] {e}");
    }
    Ok(())
}

pub fn parse_selection(input: &str, max: usize) -> Result<Vec<usize>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.eq_ignore_ascii_case("all") {
        return Ok((0..max).collect());
    }
    let mut out = Vec::new();
    for part in trimmed.split([',', ' ']).filter(|s| !s.is_empty()) {
        let idx: usize = part
            .parse()
            .with_context(|| format!("số mục không hợp lệ: '{part}'"))?;
        if idx == 0 || idx > max {
            bail!("mục #{idx} nằm ngoài phạm vi 1..={max}");
        }
        if !out.contains(&(idx - 1)) {
            out.push(idx - 1);
        }
    }
    Ok(out)
}

fn print_cleanup_candidates(items: &[CleanupCandidate]) {
    for (i, c) in items.iter().enumerate() {
        let old_st = if c.old_live { "live" } else { "exited" };
        let new_desc = match (&c.new_terminal, c.new_live) {
            (Some(a), true) => format!("{a} (live)"),
            (Some(a), false) => format!("{a} (not live)"),
            (None, _) => "-".into(),
        };
        println!(
            "#{} {} ({}, {}) → {}  [rot #{} · {}]",
            i + 1,
            c.old_terminal,
            c.old_app.as_deref().unwrap_or("?"),
            old_st,
            new_desc,
            c.rotation_id,
            c.handoff_path.as_deref().unwrap_or("-"),
        );
    }
}

// ---------- ngân sách, policy, ghép tay ----------

pub fn budget_set(store: &Store, scope: &str, soft: f64, hard: f64, action: &str) -> Result<()> {
    let unit = policy::validate_budget(scope, soft, hard, action)?;
    store.set_budget(&BudgetRow {
        scope: scope.into(),
        unit: unit.into(),
        soft,
        hard,
        action: action.into(),
    })?;
    println!("Budget {scope} set: soft {soft}, hard {hard} {unit}, action {action}.");
    Ok(())
}

pub fn budget_ls(store: &Store, json_out: bool, now_ms: i64) -> Result<()> {
    let mut rows = Vec::new();
    for b in store.budgets()? {
        let v = policy::budget_value(store, &Config::builtin(), &b, now_ms)?;
        rows.push(json!({"scope": b.scope, "unit": b.unit, "soft": b.soft, "hard": b.hard, "action": b.action, "value": v}));
    }
    if json_out {
        return print_json(&rows);
    }
    for r in rows {
        println!(
            "{} — {} / soft {} / hard {} {} ({})",
            r["scope"],
            r["value"],
            r["soft"],
            r["hard"],
            r["unit"].as_str().unwrap_or(""),
            r["action"].as_str().unwrap_or("")
        );
    }
    Ok(())
}

pub fn link(store: &Store, terminal: &str, session_prefix: &str) -> Result<()> {
    let (sid, path) = report::resolve_session(store, session_prefix)?;
    if store.terminal(terminal)?.is_none() {
        bail!("không biết terminal {terminal} (chạy `agm daemon` hoặc `agm ps` trước)");
    }
    store.link_terminal(terminal, sid, "manual")?;
    println!("Linked {terminal} ↔ {path}.");
    Ok(())
}

// ---------- hook ----------

/// Không bao giờ lỗi: statusline phải luôn in ra một dòng.
pub fn hook_statusline(home: &Path, now: i64) -> String {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let run = || -> Result<String> {
        let v: Value = serde_json::from_str(&input)?;
        let store = Store::open(&home.join("agm.db"))?;
        agmag::hook::statusline(&store, &v, hc_terminal().as_deref(), now)
    };
    run().unwrap_or_else(|_| "agm".into())
}

pub fn hook_install(agm_exe: &Path) -> Result<()> {
    let path = dirs::home_dir()
        .context("không tìm thấy home")?
        .join(".claude")
        .join("settings.json");
    match agmag::hook::install_statusline(&path, agm_exe)? {
        agmag::hook::InstallOutcome::Added => println!("Added statusLine to {}.", path.display()),
        agmag::hook::InstallOutcome::AlreadyInstalled => {
            println!("agm statusLine is already installed in {}.", path.display())
        }
    }
    Ok(())
}

// ---------- workflow ----------

pub fn workflow_submit(
    store: &Store,
    cfg: &Config,
    git: &dyn agmag::git::Git,
    req: &agmag::workflow::SubmitReq,
    caller: &Caller,
    json_out: bool,
    now: i64,
) -> Result<()> {
    let terminal = hc_terminal();
    let actor = match caller {
        Caller::User { .. } => terminal.as_deref().unwrap_or("user"),
        Caller::Agent(terminal) => terminal.as_deref().unwrap_or("agent"),
    };
    let row = agmag::workflow::submit_with_hc(
        store,
        cfg,
        Some(&HcCli::default()),
        git,
        req,
        caller,
        actor,
        now,
    )?;
    if json_out {
        return print_json(&row);
    }
    println!("Submitted {} (state {})", row.task_id, row.state);
    Ok(())
}

pub fn workflow_ls(store: &Store, active_only: bool, json_out: bool) -> Result<()> {
    let rows = agmag::workflow::list(store, active_only)?;
    if json_out {
        return print_json(&rows);
    }
    let mut t = crate::table(&["task", "tier", "attempt", "state", "terminal", "updated"]);
    for r in &rows {
        t.add_row(vec![
            r.task_id.clone(),
            r.tier.clone(),
            r.attempt.to_string(),
            r.state.clone(),
            r.terminal.clone().unwrap_or_default(),
            crate::hhmm(r.updated_ms),
        ]);
    }
    println!("{t}");
    Ok(())
}

pub fn workflow_show(store: &Store, task_id: &str, json_out: bool) -> Result<()> {
    let row = store
        .task_run(task_id)?
        .with_context(|| format!("unknown workflow task {task_id}"))?;
    if json_out {
        return print_json(&row);
    }
    // Serialize once so every field (including last_error) is shown without a hand-written list.
    let value = serde_json::to_value(&row)?;
    let mut t = crate::table(&["field", "value"]);
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            t.add_row(vec![k.clone(), text]);
        }
    }
    println!("{t}");
    Ok(())
}

pub fn workflow_resume(
    store: &Store,
    task_id: &str,
    actor: &str,
    extra_round: bool,
    json_out: bool,
    now: i64,
) -> Result<()> {
    let row = agmag::workflow::resume(store, task_id, actor, extra_round, now)?;
    if json_out {
        return print_json(&row);
    }
    println!("Resumed {} (state {})", row.task_id, row.state);
    Ok(())
}

pub fn workflow_cancel(
    store: &Store,
    cfg: &Config,
    task_id: &str,
    actor: &str,
    json_out: bool,
    now: i64,
) -> Result<()> {
    let row = agmag::workflow::cancel(store, cfg, &HcCli::default(), task_id, actor, now)?;
    if json_out {
        return print_json(&row);
    }
    println!("Cancelled {} (state {})", row.task_id, row.state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agmag::git::Git;
    use agmag::workflow::SubmitReq;

    struct SubmitGit;

    impl Git for SubmitGit {
        fn head(&self, cwd: &str) -> Result<String> {
            self.rev_parse(cwd, "HEAD")
        }

        fn is_clean(&self, _cwd: &str) -> Result<bool> {
            Ok(true)
        }

        fn touched_since(&self, _cwd: &str, _since: &str, _path: &str) -> Result<Option<String>> {
            Ok(None)
        }

        fn rev_parse(&self, _cwd: &str, _rev: &str) -> Result<String> {
            Ok("abc".into())
        }
    }

    #[test]
    fn user_cli_workflow_submit_accepts_unlisted_gate() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let caller = actions::detect_caller(&store, &HcCli::default(), None, true, false);
        let req = SubmitReq {
            task_id: "custom".into(),
            repo_cwd: repo.path().to_string_lossy().into_owned(),
            gate: Some("echo   custom".into()),
            ..Default::default()
        };
        workflow_submit(
            &store,
            &Config::builtin(),
            &SubmitGit,
            &req,
            &caller,
            true,
            0,
        )?;
        assert_eq!(store.task_run("custom")?.unwrap().gate_cmd, "echo   custom");
        Ok(())
    }
}
