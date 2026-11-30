use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

use agmag::config::Config;
use agmag::git::Git;
use agmag::hc::{Hc, RunSpec};
use agmag::store::Store;
use agmag::workflow::gate::{GateExec, GateJob, GateOutcome};
use agmag::workflow::{SubmitReq, cancel, list, resume, submit};
use anyhow::{Result, bail};
use serde_json::{Value, json};

#[derive(Default)]
struct WfHc {
    calls: RefCell<Vec<String>>,
    terminals: RefCell<Vec<Value>>,
    apps: HashMap<String, String>,
    fail_ls: bool,
    fail_run: bool,
}

impl Hc for WfHc {
    fn templates(&self) -> Result<Vec<Value>> {
        Ok([
            "worker-fast",
            "worker-mid",
            "worker-strong",
            "reviewer",
            "docs",
        ]
        .into_iter()
        .map(|name| json!({"name": name, "command": "opencode"}))
        .collect())
    }

    fn ls(&self, _all: bool) -> Result<Vec<Value>> {
        if self.fail_ls {
            bail!("ls failed");
        }
        Ok(self
            .terminals
            .borrow()
            .iter()
            .filter(|t| t["state"] == "live")
            .cloned()
            .collect())
    }

    fn get(&self, address: &str) -> Result<Value> {
        self.terminals
            .borrow()
            .iter()
            .find(|t| t["address"] == address)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing {address}"))
    }

    fn send(&self, address: &str, text: &str, _if_idle: bool, _force: bool) -> Result<Value> {
        self.calls
            .borrow_mut()
            .push(format!("send {address} {text}"));
        Ok(json!({}))
    }

    fn run(&self, spec: &RunSpec) -> Result<Value> {
        self.calls.borrow_mut().push(format!("run {spec:?}"));
        if self.fail_run {
            bail!("run failed");
        }
        let mut terminals = self.terminals.borrow_mut();
        let app = spec
            .argv
            .first()
            .and_then(|t| self.apps.get(t))
            .map(String::as_str)
            .unwrap_or("opencode");
        let terminal = json!({
            "address": format!("t{}", terminals.len() + 1),
            "name": spec.name, "argv": spec.argv, "cwd": spec.cwd, "labels": spec.labels,
            "state": "live", "status": {"app": app, "state": "idle"}
        });
        terminals.push(terminal.clone());
        Ok(terminal)
    }

    fn kill(&self, address: &str) -> Result<()> {
        self.calls.borrow_mut().push(format!("kill {address}"));
        Ok(())
    }

    fn interrupt(&self, address: &str) -> Result<()> {
        self.calls.borrow_mut().push(format!("interrupt {address}"));
        Ok(())
    }
}

struct WfGit {
    clean: Cell<bool>,
    diff: RefCell<String>,
    head: RefCell<String>,
    branch: RefCell<String>,
    worktree_adds: RefCell<Vec<(String, String, String, String)>>,
}

impl Default for WfGit {
    fn default() -> Self {
        Self {
            clean: Cell::new(true),
            diff: RefCell::new(String::new()),
            head: RefCell::new("0123456789abcdef0123456789abcdef01234567".into()),
            branch: RefCell::new("feat/abc".into()),
            worktree_adds: RefCell::new(Vec::new()),
        }
    }
}

impl Git for WfGit {
    fn head(&self, _cwd: &str) -> Result<String> {
        Ok(self.head.borrow().clone())
    }
    fn is_clean(&self, _cwd: &str) -> Result<bool> {
        Ok(self.clean.get())
    }
    fn touched_since(&self, _cwd: &str, _since: &str, _path: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn rev_parse(&self, cwd: &str, rev: &str) -> Result<String> {
        if rev != "HEAD" && rev != "base" {
            bail!("unknown revision {rev}");
        }
        self.head(cwd)
    }
    fn current_branch(&self, _cwd: &str) -> Result<String> {
        Ok(self.branch.borrow().clone())
    }
    fn worktree_add(&self, repo: &str, path: &str, branch: &str, base: &str) -> Result<()> {
        self.worktree_adds.borrow_mut().push((
            repo.into(),
            path.into(),
            branch.into(),
            base.into(),
        ));
        Ok(())
    }
    fn diff_since(&self, _cwd: &str, _base: &str) -> Result<String> {
        Ok(self.diff.borrow().clone())
    }
}

#[derive(Default)]
struct FakeGate {
    outcomes: RefCell<VecDeque<GateOutcome>>,
    starts: Cell<usize>,
}

impl GateExec for FakeGate {
    fn start(&self, _job: GateJob) -> Receiver<GateOutcome> {
        self.starts.set(self.starts.get() + 1);
        let (tx, rx) = mpsc::channel();
        if let Some(outcome) = self.outcomes.borrow_mut().pop_front() {
            tx.send(outcome).unwrap();
        }
        rx
    }
}

fn request(repo: &Path) -> SubmitReq {
    SubmitReq {
        task_id: "abc".into(),
        repo_cwd: repo.to_str().unwrap().into(),
        task_file: None,
        gate: Some("git --version".into()),
        tier: None,
        manager: None,
        worktree: None,
        branch: None,
        base: None,
        review_template: None,
        docs_template: None,
    }
}

fn task_file(repo: &Path, text: &str) -> std::path::PathBuf {
    let dir = repo.join(".agents/tasks");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("abc.md");
    std::fs::write(&path, text).unwrap();
    path
}

fn action_kinds(store: &Store) -> Vec<String> {
    store
        .conn()
        .prepare("SELECT kind FROM actions ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn submit_reads_task_file_and_defaults() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let path = task_file(repo.path(), "tier: vừa\nverify: git --version\n");
    let store = Store::open_in_memory()?;
    let git = WfGit::default();
    let mut req = request(repo.path());
    req.gate = None;
    let row = submit(&store, &Config::builtin(), &git, &req, "ceo", 100)?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.tier, "mid");
    assert_eq!(row.gate_cmd, "git --version");
    assert_eq!(row.branch, "feat/abc");
    let root = repo.path().parent().unwrap().join(format!(
        "{}.wt",
        repo.path().file_name().unwrap().to_str().unwrap()
    ));
    assert_eq!(Path::new(&row.worktree_path), root.join("abc"));
    assert_eq!(row.base_sha, *git.head.borrow());
    assert_eq!(row.review_tpl.as_deref(), Some("reviewer"));
    assert_eq!(row.docs_tpl, None);
    assert_eq!(
        row.task_file.as_deref().map(Path::new),
        Some(path.as_path())
    );
    assert_eq!(
        (row.created_ms, row.stage_ms, row.updated_ms),
        (100, 100, 100)
    );
    assert_eq!(store.task_run("abc")?, Some(row.clone()));
    assert_eq!(list(&store, true)?, vec![row]);
    assert_eq!(action_kinds(&store), ["workflow_submit"]);
    let action: (String, String) =
        store
            .conn()
            .query_row("SELECT actor, target FROM actions", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    assert_eq!(action, ("ceo".into(), "abc".into()));
    Ok(())
}

#[test]
fn submit_gate_precedence() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let mut cfg = Config::builtin();
    cfg.workflow.default_gate = "echo default".into();
    for (explicit, text, expected) in [
        (
            Some("echo explicit"),
            "gate: echo gate\nverify: echo verify",
            "echo explicit",
        ),
        (None, "gate: echo gate\nverify: echo verify", "echo gate"),
        (None, "verify: echo verify", "echo verify"),
        (None, "", "echo default"),
    ] {
        task_file(repo.path(), text);
        let store = Store::open_in_memory()?;
        let mut req = request(repo.path());
        req.gate = explicit.map(str::to_string);
        assert_eq!(
            submit(&store, &cfg, &WfGit::default(), &req, "user", 1)?.gate_cmd,
            expected
        );
    }
    Ok(())
}

#[test]
fn submit_rejects_bad_input() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let good = request(repo.path());
    let mut cases = Vec::new();
    let mut req = request(repo.path());
    req.task_id = "../bad".into();
    cases.push(req);
    let mut req = request(repo.path());
    req.repo_cwd = "relative".into();
    cases.push(req);
    let mut req = request(repo.path());
    req.repo_cwd = repo.path().join("missing").to_str().unwrap().into();
    cases.push(req);
    let mut req = request(repo.path());
    req.task_file = Some(repo.path().join("missing.md").to_str().unwrap().into());
    cases.push(req);
    let mut req = request(repo.path());
    req.tier = Some("unknown".into());
    cases.push(req);
    let mut req = request(repo.path());
    req.gate = None;
    cases.push(req);
    let mut req = request(repo.path());
    req.gate = Some("Run the checks".into());
    cases.push(req);
    let mut req = request(repo.path());
    req.gate = Some(" ; ; ".into());
    cases.push(req);
    let mut req = request(repo.path());
    req.worktree = Some("relative".into());
    cases.push(req);
    let mut req = request(repo.path());
    req.base = Some("missing".into());
    cases.push(req);
    for req in cases {
        let store = Store::open_in_memory()?;
        assert!(
            submit(
                &store,
                &Config::builtin(),
                &WfGit::default(),
                &req,
                "user",
                1
            )
            .is_err()
        );
        assert!(list(&store, false)?.is_empty());
        assert!(action_kinds(&store).is_empty());
    }
    let store = Store::open_in_memory()?;
    let row = submit(
        &store,
        &Config::builtin(),
        &WfGit::default(),
        &good,
        "user",
        1,
    )?;
    assert_eq!(row.task_file, None);
    assert_eq!(row.tier, "fast");
    Ok(())
}

#[test]
fn submit_refuses_active_duplicate_but_replaces_final() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let req = request(repo.path());
    let first = submit(&store, &cfg, &git, &req, "user", 1)?;
    let err = submit(&store, &cfg, &git, &req, "user", 2).unwrap_err();
    assert!(err.to_string().contains("queued"));
    assert_eq!(store.task_run("abc")?, Some(first));
    cancel(&store, "abc", "user", 3)?;
    let mut invalid = request(repo.path());
    invalid.gate = None;
    assert!(submit(&store, &cfg, &git, &invalid, "user", 4).is_err());
    assert_eq!(store.task_run("abc")?.unwrap().state, "cancelled");
    let row = submit(&store, &cfg, &git, &req, "user", 5)?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.created_ms, 5);
    assert_eq!(
        action_kinds(&store),
        [
            "workflow_submit",
            "workflow_cancel",
            "workflow_resubmit",
            "workflow_submit"
        ]
    );
    let mut ready = row;
    ready.state = "ready".into();
    assert!(store.cas_task_run(&ready, "queued")?);
    assert_eq!(submit(&store, &cfg, &git, &req, "user", 6)?.state, "queued");
    Ok(())
}

#[test]
fn resume_and_cancel_rules() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let hc = WfHc::default();
    // Task 7 never receives these executors; no process work can be triggered.
    let gate = FakeGate::default();
    let mut row = submit(
        &store,
        &Config::builtin(),
        &WfGit::default(),
        &request(repo.path()),
        "user",
        1,
    )?;
    assert!(resume(&store, "abc", "user", 2).is_err());
    assert!(resume(&store, "missing", "user", 2).is_err());
    assert!(cancel(&store, "missing", "user", 2).is_err());
    row.state = "paused".into();
    row.paused_from = Some("working".into());
    row.msg_seen_id = 42;
    assert!(store.cas_task_run(&row, "queued")?);
    row = resume(&store, "abc", "user", 3)?;
    assert_eq!(row.state, "working");
    assert_eq!(row.paused_from, None);
    assert_eq!(row.msg_seen_id, 42);
    assert_eq!((row.stage_ms, row.updated_ms, row.created_ms), (3, 3, 1));
    row.state = "needs_attention".into();
    row.paused_from = Some("queued".into());
    row.tier_failures = 2;
    assert!(store.cas_task_run(&row, "working")?);
    row = resume(&store, "abc", "user", 4)?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.tier_failures, 0);
    row.state = "paused".into();
    assert!(store.cas_task_run(&row, "queued")?);
    assert_eq!(resume(&store, "abc", "user", 5)?.state, "queued");
    row.state = "ready".into();
    assert!(store.cas_task_run(&row, "queued")?);
    assert!(cancel(&store, "abc", "user", 6).is_err());
    row.state = "working".into();
    row.terminal = Some("t1".into());
    assert!(store.cas_task_run(&row, "ready")?);
    let cancelled = cancel(&store, "abc", "user", 7)?;
    assert_eq!(cancelled.state, "cancelled");
    assert_eq!(cancelled.terminal.as_deref(), Some("t1"));
    assert_eq!(cancelled.updated_ms, 7);
    assert!(cancel(&store, "abc", "user", 8).is_err());
    assert!(list(&store, true)?.is_empty());
    assert_eq!(list(&store, false)?, vec![cancelled]);
    assert_eq!(
        action_kinds(&store),
        [
            "workflow_submit",
            "workflow_resume",
            "workflow_resume",
            "workflow_resume",
            "workflow_cancel"
        ]
    );
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(gate.starts.get(), 0);
    Ok(())
}

#[test]
fn resume_and_cancel_drop_losing_cas_without_logging() -> Result<()> {
    for operation in [resume, cancel] {
        let repo = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let mut row = submit(
            &store,
            &Config::builtin(),
            &WfGit::default(),
            &request(repo.path()),
            "user",
            1,
        )?;
        row.state = "paused".into();
        row.paused_from = Some("working".into());
        assert!(store.cas_task_run(&row, "queued")?);
        // Simulate a winning writer at the update boundary without thread timing.
        store.conn().execute_batch(
            "CREATE TRIGGER winning_writer BEFORE UPDATE ON task_runs
             WHEN NEW.state IN ('working', 'cancelled')
             BEGIN
               UPDATE task_runs SET state = 'needs_attention', updated_ms = 99
               WHERE task_id = OLD.task_id;
               SELECT RAISE(IGNORE);
             END;",
        )?;
        let winner = operation(&store, "abc", "user", 2)?;
        assert_eq!(winner.state, "needs_attention");
        assert_eq!(winner.updated_ms, 99);
        assert_eq!(store.task_run("abc")?, Some(winner));
        assert_eq!(action_kinds(&store), ["workflow_submit"]);
    }
    Ok(())
}
