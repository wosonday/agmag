mod common;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use agmag::actions::Caller;
use agmag::config::Config;
use agmag::git::Git;
use agmag::hc::{Hc, HcFailure, RunSpec};
use agmag::store::{MessageRow, Store, TaskRun};
use agmag::workflow::gate::{GateExec, GateJob, GateOutcome};
use agmag::workflow::{Engine, GateShell, SubmitReq, cancel, list, resume, submit, submit_with_hc};
use anyhow::{Result, bail};
use serde_json::{Value, json};

const USER: Caller = Caller::User { confirmed: false };

#[derive(Default)]
struct WfHc {
    calls: RefCell<Vec<String>>,
    health: RefCell<agmag::sysmon::Health>,
    runs: RefCell<Vec<RunSpec>>,
    terminals: RefCell<Vec<Value>>,
    apps: HashMap<String, String>,
    on_ls: Option<Box<dyn Fn() -> Result<()>>>,
    fail_get: Cell<bool>,
    fail_ls: bool,
    fail_run: bool,
    fail_send: bool,
}

impl agmag::sysmon::HealthProbe for WfHc {
    fn check(&self, _: &agmag::config::Policy) -> agmag::sysmon::Health {
        self.health.borrow().clone()
    }
}

impl Hc for WfHc {
    fn health_probe(&self) -> &dyn agmag::sysmon::HealthProbe {
        self
    }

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
        if let Some(on_ls) = &self.on_ls {
            on_ls()?;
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
        if self.fail_get.replace(false) {
            bail!("get failed for {address}");
        }
        self.terminals
            .borrow()
            .iter()
            .find(|t| t["address"] == address)
            .cloned()
            .ok_or_else(|| {
                HcFailure {
                    kind: "not_found".into(),
                    message: format!("missing {address}"),
                }
                .into()
            })
    }

    fn send(&self, address: &str, text: &str, _if_idle: bool, _force: bool) -> Result<Value> {
        self.calls
            .borrow_mut()
            .push(format!("send {address} {text}"));
        if self.fail_send {
            bail!("send failed");
        }
        Ok(json!({}))
    }

    fn run(&self, spec: &RunSpec) -> Result<Value> {
        self.calls.borrow_mut().push(format!("run {spec:?}"));
        self.runs.borrow_mut().push(spec.clone());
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
        if let Some(terminal) = self
            .terminals
            .borrow_mut()
            .iter_mut()
            .find(|terminal| terminal["address"] == address)
        {
            terminal["state"] = json!("finished");
        }
        Ok(())
    }

    fn interrupt(&self, address: &str) -> Result<()> {
        self.calls.borrow_mut().push(format!("interrupt {address}"));
        Ok(())
    }
}

const WORKFLOW_BASE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

struct WfGit {
    clean: Cell<bool>,
    diff: RefCell<String>,
    head: RefCell<String>,
    head_on_clean_check: RefCell<Option<String>>,
    on_files_at_rev: Option<Box<dyn Fn() -> Result<()>>>,
    outside: RefCell<Result<Vec<String>, String>>,
    files_at_head: RefCell<HashMap<String, String>>,
    files_at_base: RefCell<HashMap<String, String>>,
    subjects: RefCell<Vec<(String, String, bool)>>,
    branch: RefCell<String>,
    worktree_adds: RefCell<Vec<(String, String, String, String)>>,
}

impl Default for WfGit {
    fn default() -> Self {
        Self {
            clean: Cell::new(true),
            diff: RefCell::new(String::new()),
            head: RefCell::new(WORKFLOW_BASE_SHA.into()),
            head_on_clean_check: RefCell::new(None),
            on_files_at_rev: None,
            outside: RefCell::new(Ok(vec!["src/lib.rs".into()])),
            files_at_head: RefCell::new(HashMap::new()),
            files_at_base: RefCell::new(HashMap::new()),
            subjects: RefCell::new(Vec::new()),
            branch: RefCell::new("feat/abc".into()),
            worktree_adds: RefCell::new(Vec::new()),
        }
    }
}

impl Git for WfGit {
    fn is_ancestor(&self, _: &str, _: &str, _: &str) -> Result<bool> {
        Ok(true)
    }
    fn files_at_rev(&self, _: &str, _: &str) -> Result<Vec<String>> {
        if let Some(on_files_at_rev) = &self.on_files_at_rev {
            on_files_at_rev()?;
        }
        Ok(self.files_at_head.borrow().keys().cloned().collect())
    }
    fn head(&self, _cwd: &str) -> Result<String> {
        Ok(self.head.borrow().clone())
    }
    fn is_clean(&self, _cwd: &str) -> Result<bool> {
        if let Some(head) = self.head_on_clean_check.take() {
            self.head.replace(head);
        }
        Ok(self.clean.get())
    }
    fn touched_since(&self, _cwd: &str, _since: &str, _path: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn changed_outside_agents(&self, _cwd: &str, _since: &str) -> Result<Vec<String>> {
        match self.outside.borrow().as_ref() {
            Ok(files) => Ok(files.clone()),
            Err(s) => bail!(s.clone()),
        }
    }
    fn file_at_head(&self, _cwd: &str, path: &str) -> Result<Option<String>> {
        Ok(self.files_at_head.borrow().get(path).cloned())
    }
    fn rev_parse(&self, cwd: &str, rev: &str) -> Result<String> {
        if rev != "HEAD" && rev != "base" {
            bail!("unknown revision {rev}");
        }
        self.head(cwd)
    }
    fn current_branch(&self, cwd: &str) -> Result<String> {
        if !Path::new(cwd).exists() {
            bail!("missing worktree");
        }
        Ok(self.branch.borrow().clone())
    }
    fn worktree_add(&self, repo: &str, path: &str, branch: &str, base: &str) -> Result<()> {
        self.worktree_adds.borrow_mut().push((
            repo.into(),
            path.into(),
            branch.into(),
            base.into(),
        ));
        std::fs::create_dir_all(path)?;
        Ok(())
    }
    fn diff_since(&self, _cwd: &str, _base: &str) -> Result<String> {
        Ok(self.diff.borrow().clone())
    }
    fn file_at_rev(&self, cwd: &str, rev: &str, path: &str) -> Result<Option<String>> {
        match rev {
            WORKFLOW_BASE_SHA => Ok(self.files_at_base.borrow().get(path).cloned()),
            "HEAD" => self.file_at_head(cwd, path),
            _ if rev == *self.head.borrow() => self.file_at_head(cwd, path),
            _ => bail!("unexpected revision {rev}"),
        }
    }
    fn subjects_since(&self, _cwd: &str, base: &str) -> Result<Vec<(String, String, bool)>> {
        assert_eq!(base, WORKFLOW_BASE_SHA);
        Ok(self.subjects.borrow().clone())
    }
}

#[derive(Clone, Default)]
struct FakeGate(Rc<FakeGateState>);

#[derive(Default)]
struct FakeGateState {
    outcomes: RefCell<VecDeque<GateOutcome>>,
    shells: RefCell<Vec<GateShell>>,
    sender: RefCell<Option<Sender<GateOutcome>>>,
}

impl FakeGate {
    fn queue(&self, ok: bool, output: &str) {
        self.0.outcomes.borrow_mut().push_back(GateOutcome {
            ok,
            output: output.into(),
        });
    }

    fn starts(&self) -> usize {
        self.0.shells.borrow().len()
    }
}

impl GateExec for FakeGate {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome> {
        self.0.shells.borrow_mut().push(job.shell);
        let (tx, rx) = mpsc::channel();
        if let Some(outcome) = self.0.outcomes.borrow_mut().pop_front() {
            tx.send(outcome).unwrap();
        } else {
            self.0.sender.replace(Some(tx));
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
        ..Default::default()
    }
}

#[test]
fn default_branch_entry_sanitizes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("x");
    for (repo_name, task, expected) in [
        ("My Repo", "abc", "my-repo/abc"),
        ("agmag", "t1", "agmag/t1"),
        ("A_é.B", "t1", "a_--.b/t1"),
    ] {
        let repo = root.join(repo_name);
        assert_eq!(
            agmag::workflow::default_branch_entry(repo.to_str().unwrap(), task),
            expected
        );
    }
    Ok(())
}

#[test]
fn submit_validates_branch_entry() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let mut req = request(repo.path());
    req.branch_entry = Some("Bad Entry".into());
    let err = submit(&store, &cfg, &git, &req, &USER, "user", 1).unwrap_err();
    assert!(err.to_string().contains("Bad Entry"), "{err}");
    assert!(store.task_run("abc")?.is_none());

    req.branch_entry = Some("repo/abc".into());
    submit(&store, &cfg, &git, &req, &USER, "user", 2)?;
    assert_eq!(
        store.task_run("abc")?.unwrap().branch_entry.as_deref(),
        Some("repo/abc")
    );
    Ok(())
}

#[test]
fn submit_gate_shell_rules() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let git = WfGit::default();
    let mut cfg = Config::builtin();
    let mut req = request(repo.path());
    cfg.workflow.default_gate = req.gate.clone().unwrap();

    req.gate_shell = Some("fish".into());
    let err = submit(&store, &cfg, &git, &req, &USER, "user", 1).unwrap_err();
    assert!(err.to_string().contains("unknown gate shell"), "{err:#}");

    for override_value in ["cmd", "", "fish"] {
        req.gate_shell = Some(override_value.into());
        let err = submit(&store, &cfg, &git, &req, &Caller::Agent(None), "agent", 1).unwrap_err();
        assert!(err.to_string().contains("chosen by the user"), "{err:#}");
    }
    assert!(store.task_runs(false)?.is_empty());

    req.gate_shell = None;
    submit(&store, &cfg, &git, &req, &USER, "user", 1)?;
    assert_eq!(store.task_run("abc")?.unwrap().gate_shell, None);

    #[cfg(windows)]
    let configured = "cmd";
    #[cfg(unix)]
    let configured = "sh";
    cfg.workflow.gate_shell = format!(" {} ", configured.to_ascii_uppercase());
    req.task_id = "configured".into();
    submit(&store, &cfg, &git, &req, &Caller::Agent(None), "agent", 1)?;
    assert_eq!(
        store.task_run("configured")?.unwrap().gate_shell.as_deref(),
        Some(configured)
    );

    req.task_id = "platform".into();
    req.gate_shell = Some(" ".into());
    submit(&store, &cfg, &git, &req, &USER, "user", 1)?;
    assert_eq!(store.task_run("platform")?.unwrap().gate_shell, None);
    Ok(())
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

/// A skills root holding one disk skill `tdd`, and a config that serves it.
fn skills_cfg(root: &Path) -> Config {
    std::fs::create_dir_all(root.join("tdd")).unwrap();
    std::fs::write(
        root.join("tdd/SKILL.md"),
        "---
name: tdd
description: Use when testing first
---
",
    )
    .unwrap();
    let mut cfg = Config::builtin();
    cfg.skills.paths = vec![root.to_str().unwrap().into()];
    cfg
}

#[test]
fn submit_accepts_known_skills_and_existing_refs() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let skills = tempfile::tempdir()?;
    let cfg = skills_cfg(skills.path());
    let tdd = skills.path().join("tdd/SKILL.md");
    task_file(
        repo.path(),
        &format!(
            "skills: tdd, agm-worker-protocol
skill_refs: {}, skill://agm-worker-protocol/SKILL.md, superpowers:tdd
",
            tdd.display()
        ),
    );
    let store = Store::open_in_memory()?;
    let row = submit(
        &store,
        &cfg,
        &WfGit::default(),
        &request(repo.path()),
        &USER,
        "ceo",
        1,
    )?;
    assert_eq!(row.state, "queued");
    Ok(())
}

#[test]
fn submit_accepts_none_selected() -> Result<()> {
    let repo = tempfile::tempdir()?;
    task_file(
        repo.path(),
        "skills: none
skill_refs: none selected; retain the final verification protocol
",
    );
    let store = Store::open_in_memory()?;
    submit(
        &store,
        &Config::builtin(),
        &WfGit::default(),
        &request(repo.path()),
        &USER,
        "ceo",
        1,
    )?;
    Ok(())
}

#[test]
fn submit_refuses_unknown_skill_or_missing_ref() -> Result<()> {
    let skills = tempfile::tempdir()?;
    let cfg = skills_cfg(skills.path());
    let missing = skills.path().join("gone/SKILL.md");
    for (text, needle) in [
        (
            "skills: tdd, no-such-skill
"
            .to_string(),
            "unknown skills: no-such-skill",
        ),
        (
            format!(
                "skill_refs: {}
",
                missing.display()
            ),
            "skill_refs not found",
        ),
        (
            "skill_refs: skill://no-such-skill/SKILL.md
"
            .to_string(),
            "skill_refs not found",
        ),
    ] {
        let repo = tempfile::tempdir()?;
        task_file(repo.path(), &text);
        let store = Store::open_in_memory()?;
        let err = submit(
            &store,
            &cfg,
            &WfGit::default(),
            &request(repo.path()),
            &USER,
            "ceo",
            1,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains(needle), "{err:#}");
        assert!(
            store.task_run("abc")?.is_none(),
            "nothing recorded on refusal"
        );
    }
    Ok(())
}

#[test]
fn submit_rejects_underpowered_snc_without_writing_run() -> Result<()> {
    let repo = tempfile::tempdir()?;
    task_file(repo.path(), "snc: 0/0/2\ntier: fast\n");
    let store = Store::open_in_memory()?;
    let err = submit(
        &store,
        &Config::builtin(),
        &WfGit::default(),
        &request(repo.path()),
        &USER,
        "ceo",
        1,
    )
    .unwrap_err();
    assert!(
        err.to_string().starts_with("brief check failed:\n"),
        "{err}"
    );
    assert!(store.task_run("abc")?.is_none());
    assert!(action_kinds(&store).is_empty());
    Ok(())
}

#[test]
fn submit_snc_uses_resolved_tier() -> Result<()> {
    for (text, explicit, expected) in [
        ("snc: 0/0/2\ntier: fast", Some("strong"), "strong"),
        ("snc: 0/0/2\ntier: strong", None, "strong"),
        ("snc: 1/0/0", None, "fast"),
        ("tier: mid\ngate: git --version\nskills: none", None, "mid"),
    ] {
        let repo = tempfile::tempdir()?;
        task_file(repo.path(), text);
        let store = Store::open_in_memory()?;
        let mut req = request(repo.path());
        req.tier = explicit.map(str::to_string);
        let row = submit(
            &store,
            &Config::builtin(),
            &WfGit::default(),
            &req,
            &USER,
            "ceo",
            1,
        )?;
        assert_eq!(row.tier, expected);
        assert_eq!(store.task_run("abc")?, Some(row));
    }
    Ok(())
}

#[test]
fn submit_strict_requires_task_file_and_complete_brief() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let mut cfg = Config::builtin();
    cfg.workflow.strict_brief = true;
    let store = Store::open_in_memory()?;
    let req = request(repo.path());
    let git = WfGit::default();
    let err = submit(&store, &cfg, &git, &req, &USER, "ceo", 1).unwrap_err();
    assert_eq!(err.to_string(), "brief check failed: no task file");
    task_file(repo.path(), "tier: mid");
    let err = submit(&store, &cfg, &git, &req, &USER, "ceo", 1).unwrap_err();
    assert!(
        err.to_string().contains("missing required field goal:"),
        "{err}"
    );
    assert!(store.task_run("abc")?.is_none());
    task_file(
        repo.path(),
        "\u{feff}task_id: abc\r\nowner: ceo\r\ntier: mid\r\nphase: implementation\r\nwork_type: feature\r\nponytail: full\r\nskills: none\r\nskill_refs: none\r\nfiles_allowed: src/\r\ngoal: x\r\nout_of_scope: other\r\nverify: git --version\r\n",
    );
    assert_eq!(
        submit(&store, &cfg, &git, &req, &USER, "ceo", 1)?.tier,
        "mid"
    );
    Ok(())
}

#[test]
fn submit_reads_task_file_and_defaults() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let path = task_file(repo.path(), "tier: vừa\nverify: git --version\n");
    let store = Store::open_in_memory()?;
    let git = WfGit::default();
    let mut req = request(repo.path());
    req.gate = None;
    let row = submit(&store, &Config::builtin(), &git, &req, &USER, "ceo", 100)?;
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
            submit(&store, &cfg, &WfGit::default(), &req, &USER, "user", 1)?.gate_cmd,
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
                &USER,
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
        &USER,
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
    let first = submit(&store, &cfg, &git, &req, &USER, "user", 1)?;
    let err = submit(&store, &cfg, &git, &req, &USER, "user", 2).unwrap_err();
    assert!(err.to_string().contains("queued"));
    assert_eq!(store.task_run("abc")?, Some(first));
    cancel(&store, &cfg, &WfHc::default(), "abc", "user", 3)?;
    let mut invalid = request(repo.path());
    invalid.gate = None;
    assert!(submit(&store, &cfg, &git, &invalid, &USER, "user", 4).is_err());
    assert_eq!(store.task_run("abc")?.unwrap().state, "cancelled");
    let row = submit(&store, &cfg, &git, &req, &USER, "user", 5)?;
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
    assert_eq!(
        submit(&store, &cfg, &git, &req, &USER, "user", 6)?.state,
        "queued"
    );
    Ok(())
}

#[test]
fn resume_and_cancel_rules() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let hc = WfHc::default();
    let cfg = Config::builtin();
    let gate = FakeGate::default();
    let mut row = submit(
        &store,
        &cfg,
        &WfGit::default(),
        &request(repo.path()),
        &USER,
        "user",
        1,
    )?;
    assert!(resume(&store, "abc", "user", false, 2).is_err());
    assert!(resume(&store, "missing", "user", false, 2).is_err());
    assert!(cancel(&store, &cfg, &hc, "missing", "user", 2).is_err());
    row.state = "paused".into();
    row.paused_from = Some("working".into());
    row.msg_seen_id = 42;
    assert!(store.cas_task_run(&row, "queued")?);
    row = resume(&store, "abc", "user", false, 3)?;
    assert_eq!(row.state, "working");
    assert_eq!(row.paused_from, None);
    assert_eq!(row.msg_seen_id, 42);
    assert_eq!((row.stage_ms, row.updated_ms, row.created_ms), (3, 3, 1));
    row.state = "needs_attention".into();
    row.paused_from = Some("queued".into());
    row.tier_failures = 2;
    assert!(store.cas_task_run(&row, "working")?);
    row = resume(&store, "abc", "user", false, 4)?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.tier_failures, 0);
    row.state = "paused".into();
    assert!(store.cas_task_run(&row, "queued")?);
    assert_eq!(resume(&store, "abc", "user", false, 5)?.state, "queued");
    row.state = "ready".into();
    assert!(store.cas_task_run(&row, "queued")?);
    assert!(cancel(&store, &cfg, &hc, "abc", "user", 6).is_err());
    row.state = "working".into();
    row.terminal = Some("t1".into());
    assert!(store.cas_task_run(&row, "ready")?);
    let cancelled = cancel(&store, &cfg, &hc, "abc", "user", 7)?;
    assert_eq!(cancelled.state, "cancelled");
    assert_eq!(cancelled.terminal.as_deref(), Some("t1"));
    assert_eq!(cancelled.updated_ms, 7);
    assert!(cancel(&store, &cfg, &hc, "abc", "user", 8).is_err());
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
    assert_eq!(gate.starts(), 0);
    Ok(())
}

#[test]
fn resume_and_cancel_drop_losing_cas_without_logging() -> Result<()> {
    for cancelling in [false, true] {
        let repo = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let mut row = submit(
            &store,
            &Config::builtin(),
            &WfGit::default(),
            &request(repo.path()),
            &USER,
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
        let winner = if cancelling {
            cancel(
                &store,
                &Config::builtin(),
                &WfHc::default(),
                "abc",
                "user",
                2,
            )?
        } else {
            resume(&store, "abc", "user", false, 2)?
        };
        assert_eq!(winner.state, "needs_attention");
        assert_eq!(winner.updated_ms, 99);
        assert_eq!(store.task_run("abc")?, Some(winner));
        assert_eq!(action_kinds(&store), ["workflow_submit"]);
    }
    Ok(())
}

fn queued(store: &Store, cfg: &Config, git: &WfGit, root: &Path, id: &str) -> Result<TaskRun> {
    let mut req = request(root);
    req.task_id = id.into();
    req.worktree = Some(root.join("wt").join(id).to_str().unwrap().into());
    submit(store, cfg, git, &req, &USER, "ceo", 1)
}

fn spawning(store: &Store, mut row: TaskRun, role: &str, name: &str) -> Result<TaskRun> {
    row.state = "spawning".into();
    row.spawn_role = Some(role.into());
    row.spawn_name = Some(name.into());
    row.spawn_seq = if role == "worker" { 1 } else { 2 };
    assert!(store.cas_task_run(&row, "queued")?);
    Ok(row)
}

fn engine() -> Engine {
    Engine::new(Box::new(FakeGate::default()))
}

#[test]
fn queued_creates_worktree_and_spawns_worker() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = "tier: mid\nverify: git --version\n";
    task_file(root.path(), text);
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(
        *git.worktree_adds.borrow(),
        vec![(
            row.repo_cwd,
            row.worktree_path.clone(),
            "feat/abc".into(),
            row.base_sha
        )]
    );
    let runs = hc.runs.borrow();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].name.as_deref(), Some("wf-abc-w1"));
    assert_eq!(runs[0].cwd.as_deref(), Some(row.worktree_path.as_str()));
    assert_eq!(runs[0].argv[0], "worker-mid");
    assert_eq!(runs[0].labels["agm.task"], "abc");
    assert_eq!(runs[0].labels["agm.role"], "worker");
    assert!(runs[0].argv[1].contains("abc"));
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "working");
    assert_eq!(row.terminal.as_deref(), Some("t1"));
    assert_eq!(row.spawn_name, None);
    assert_eq!(row.spawn_role, None);
    assert_eq!((row.spawn_seq, row.stage_ms, row.updated_ms), (1, 10, 10));
    assert_eq!(
        std::fs::read_to_string(Path::new(&row.worktree_path).join(".agents/tasks/abc.md"))?,
        text
    );
    assert!(action_kinds(&store).contains(&"workflow_spawn".into()));
    Ok(())
}

#[test]
fn existing_worktree_on_same_branch_is_reused() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    std::fs::create_dir_all(&row.worktree_path)?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert!(git.worktree_adds.borrow().is_empty());
    assert_eq!(store.task_run("abc")?.unwrap().state, "working");
    Ok(())
}

#[test]
fn worktree_on_other_branch_needs_attention() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    *git.branch.borrow_mut() = "other".into();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    std::fs::create_dir_all(&row.worktree_path)?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("queued"));
    assert!(row.last_error.unwrap().contains("other"));
    assert!(hc.runs.borrow().is_empty());
    assert!(git.worktree_adds.borrow().is_empty());
    Ok(())
}

#[test]
fn fan_out_respects_max_workers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 2;
    let git = WfGit::default();
    let hc = WfHc::default();
    for id in ["abc", "def", "ghi"] {
        queued(&store, &cfg, &git, root.path(), id)?;
    }
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(hc.runs.borrow().len(), 2);
    assert_eq!(store.task_run("ghi")?.unwrap().state, "spawning");
    store.finish_terminal("t1", None, 11)?;
    engine.tick(&store, &cfg, &hc, &git, 12)?;
    assert_eq!(hc.runs.borrow().len(), 3);
    assert_eq!(store.task_run("ghi")?.unwrap().state, "working");
    Ok(())
}

#[test]
fn reviewer_spawn_ignores_worker_slots() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 1;
    let git = WfGit::default();
    let hc = WfHc::default();
    store.upsert_terminal(&agmag::hc::terminal_row_from(&json!({
        "address": "busy", "state": "live", "labels": {"agm.role": " WORKER "}
    })))?;
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    spawning(&store, row, "reviewer", "wf-abc-r2")?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    let runs = hc.runs.borrow();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].name.as_deref(), Some("wf-abc-r2"));
    assert_eq!(runs[0].argv[0], "reviewer");
    assert_eq!(runs[0].labels["agm.role"], "reviewer");
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "reviewing");
    assert_eq!(row.stage_terminal.as_deref(), Some("t1"));
    Ok(())
}

#[test]
fn policy_off_does_nothing() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    store.set_setting("policy", "off")?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(store.task_run("abc")?, Some(row));
    assert!(hc.calls.borrow().is_empty());
    assert!(git.worktree_adds.borrow().is_empty());
    Ok(())
}

fn crash_adoption(from_store: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 1;
    let git = WfGit::default();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    spawning(&store, row, "worker", "wf-abc-w1")?;
    let terminal = json!({"address": "t7", "name": "wf-abc-w1", "state": "live"});
    if from_store {
        let mut row = agmag::hc::terminal_row_from(&terminal);
        row.role = Some("worker".into());
        store.upsert_terminal(&row)?;
    } else {
        hc.terminals.borrow_mut().push(terminal);
    }
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert!(hc.runs.borrow().is_empty());
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "working");
    assert_eq!(row.terminal.as_deref(), Some("t7"));
    if !from_store {
        let terminal = store.terminal("t7")?.unwrap();
        assert_eq!(terminal.task.as_deref(), Some("abc"));
        assert_eq!(terminal.role.as_deref(), Some("worker"));
    }
    Ok(())
}

#[test]
fn crash_after_spawn_adopts_from_store() -> Result<()> {
    crash_adoption(true)
}

#[test]
fn crash_after_spawn_adopts_from_hc_ls() -> Result<()> {
    crash_adoption(false)
}

#[test]
fn hc_ls_error_waits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc {
        fail_ls: true,
        ..Default::default()
    };
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    spawning(&store, row, "worker", "wf-abc-w1")?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert!(hc.runs.borrow().is_empty());
    assert_eq!(store.task_run("abc")?.unwrap().state, "spawning");
    Ok(())
}

#[test]
fn new_engine_never_respawns() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    queued(&store, &cfg, &git, root.path(), "abc")?;
    let mut a = engine();
    a.tick(&store, &cfg, &hc, &git, 10)?;
    drop(a);
    let mut b = engine();
    for now in 11..14 {
        b.tick(&store, &cfg, &hc, &git, now)?;
    }
    assert_eq!(hc.runs.borrow().len(), 1);
    assert_eq!(store.task_run("abc")?.unwrap().state, "working");
    Ok(())
}

fn run_happy_path(restart_after_tick: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let gate = FakeGate::default();
    let mut engine = Engine::new(Box::new(gate.clone()));
    let mut tick = |now| -> Result<TaskRun> {
        engine.tick(&store, &cfg, &hc, &git, now)?;
        if restart_after_tick {
            engine = Engine::new(Box::new(gate.clone()));
        }
        Ok(store.task_run("abc")?.unwrap())
    };

    assert_eq!(
        queued(&store, &cfg, &git, root.path(), "abc")?.state,
        "queued"
    );
    let worker = tick(10)?;
    assert_eq!(worker.state, "working");
    report(&store, worker.terminal.as_deref().unwrap(), "BÁO CÁO")?;
    assert_eq!(tick(11)?.state, "gate_checking");

    gate.queue(true, "ok");
    let reviewer = tick(12)?;
    assert_eq!(reviewer.state, "reviewing");
    assert_eq!(reviewer.attempt, 1);
    report(&store, reviewer.stage_terminal.as_deref().unwrap(), "ĐẠT")?;
    assert_eq!(tick(13)?.state, "ready");
    assert_eq!(tick(14)?.state, "ready");

    let runs = hc.runs.borrow();
    let names: Vec<_> = runs.iter().map(|run| run.name.as_deref()).collect();
    assert_eq!(names, [Some("wf-abc-w1"), Some("wf-abc-r2")]);
    assert_eq!(gate.starts(), 1);
    let inbox = store.inbox(false)?;
    let ready: Vec<_> = inbox
        .iter()
        .filter(|item| item.source == "workflow" && item.kind.as_deref() == Some("ready"))
        .collect();
    assert_eq!(ready.len(), 1);
    assert!(ready[0].text.contains("abc"));
    Ok(())
}

#[test]
fn happy_path_end_to_end() -> Result<()> {
    run_happy_path(false)
}

#[test]
fn restart_at_every_step_never_double_spawns() -> Result<()> {
    run_happy_path(true)
}

#[test]
fn crash_between_cas_and_run() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    std::fs::create_dir_all(&row.worktree_path)?;
    spawning(&store, row, "worker", "wf-abc-w1")?;
    assert!(store.terminals(false)?.is_empty());
    assert!(hc.ls(false)?.is_empty());

    engine().tick(&store, &cfg, &hc, &git, 10)?;
    engine().tick(&store, &cfg, &hc, &git, 11)?;

    let runs = hc.runs.borrow();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].name.as_deref(), Some("wf-abc-w1"));
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "working");
    assert_eq!(row.terminal.as_deref(), Some("t1"));
    assert_eq!(row.spawn_seq, 1);
    Ok(())
}

#[test]
fn two_runs_in_parallel_progress_independently() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let mut cfg = Config::builtin();
    cfg.policy.max_workers = 2;
    let git = WfGit::default();
    let hc = WfHc::default();
    let gate = FakeGate::default();
    let mut engine = Engine::new(Box::new(gate.clone()));
    let row = |id| -> Result<TaskRun> { Ok(store.task_run(id)?.unwrap()) };
    let send = |task: &str, from: &str, kind: &str| {
        store.add_message(&MessageRow {
            from: from.into(),
            to: "user".into(),
            kind: kind.into(),
            task: Some(task.into()),
            status: "inbox".into(),
            ..Default::default()
        })
    };

    queued(&store, &cfg, &git, root.path(), "abc")?;
    queued(&store, &cfg, &git, root.path(), "def")?;
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    let first = row("abc")?;
    let second = row("def")?;
    assert_eq!(first.state, "working");
    assert_eq!(second.state, "working");
    assert_ne!(first.terminal, second.terminal);

    send("abc", first.terminal.as_deref().unwrap(), "BÁO CÁO")?;
    engine.tick(&store, &cfg, &hc, &git, 11)?;
    assert_eq!(row("abc")?.state, "gate_checking");
    assert_eq!(row("def")?.state, "working");
    gate.queue(true, "ok");
    engine.tick(&store, &cfg, &hc, &git, 12)?;
    let first = row("abc")?;
    assert_eq!(first.state, "reviewing");
    assert_eq!(row("def")?.attempt, 0);

    send("abc", first.stage_terminal.as_deref().unwrap(), "ĐẠT")?;
    send("def", second.terminal.as_deref().unwrap(), "BÁO CÁO")?;
    engine.tick(&store, &cfg, &hc, &git, 13)?;
    assert_eq!(row("abc")?.state, "ready");
    assert_eq!(row("def")?.state, "gate_checking");
    gate.queue(true, "ok");
    engine.tick(&store, &cfg, &hc, &git, 14)?;
    let second = row("def")?;
    assert_eq!(second.state, "reviewing");
    assert_eq!(second.attempt, 1);
    assert_ne!(first.stage_terminal, second.stage_terminal);

    send("def", second.stage_terminal.as_deref().unwrap(), "ĐẠT")?;
    engine.tick(&store, &cfg, &hc, &git, 15)?;
    assert_eq!(row("abc")?.state, "ready");
    assert_eq!(row("def")?.state, "ready");
    assert_eq!(hc.runs.borrow().len(), 4);
    Ok(())
}

#[test]
fn classify_spawn_error_detects_brief_undelivered() {
    use agmag::workflow::engine::{SpawnError, classify_spawn_error};
    let err = anyhow::Error::from(agmag::actions::BriefUndelivered {
        address: "t5".into(),
        detail: "x".into(),
    })
    .context("wrapped");
    match classify_spawn_error(&err) {
        SpawnError::Undelivered { address, detail } => {
            assert_eq!(address, "t5");
            assert_eq!(detail, "x");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(classify_spawn_error(&anyhow::anyhow!("other")),
        SpawnError::Other(msg) if msg.contains("other")));
}

#[test]
fn spawn_error_needs_attention_with_spawning_resume() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let mut hc = WfHc {
        fail_run: true,
        ..Default::default()
    };
    queued(&store, &cfg, &git, root.path(), "abc")?;
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("spawning"));
    assert_eq!(row.spawn_name.as_deref(), Some("wf-abc-w1"));
    assert!(store.inbox(true)?.iter().any(|i| i.source == "workflow"));
    hc.fail_run = false;
    resume(&store, "abc", "ceo", false, 11)?;
    engine.tick(&store, &cfg, &hc, &git, 12)?;
    assert_eq!(store.task_run("abc")?.unwrap().state, "working");
    assert_eq!(hc.runs.borrow().len(), 2);
    assert!(
        hc.runs
            .borrow()
            .iter()
            .all(|r| r.name.as_deref() == Some("wf-abc-w1"))
    );
    Ok(())
}

#[test]
fn losing_spawning_cas_never_runs_or_logs_a_spawn() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    queued(&store, &cfg, &git, root.path(), "abc")?;
    store.conn().execute_batch(
        "CREATE TRIGGER winning_cancel BEFORE UPDATE ON task_runs
         WHEN NEW.state = 'spawning'
         BEGIN
           UPDATE task_runs SET state = 'cancelled' WHERE task_id = OLD.task_id;
           SELECT RAISE(IGNORE);
         END;",
    )?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(store.task_run("abc")?.unwrap().state, "cancelled");
    assert!(hc.calls.borrow().is_empty());
    assert_eq!(action_kinds(&store), ["workflow_submit"]);
    Ok(())
}

#[test]
fn per_run_error_does_not_stop_other_runs() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = Config::builtin();
    let git = WfGit::default();
    let hc = WfHc::default();
    let file = task_file(root.path(), "task");
    queued(&store, &cfg, &git, root.path(), "abc")?;
    std::fs::remove_file(file)?;
    queued(&store, &cfg, &git, root.path(), "def")?;
    engine().tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(store.task_run("abc")?.unwrap().state, "queued");
    assert_eq!(store.task_run("def")?.unwrap().state, "working");
    assert!(action_kinds(&store).contains(&"workflow_error".into()));
    assert_eq!(hc.runs.borrow().len(), 1);
    Ok(())
}

#[test]
fn queued_retirement_obeys_app_and_config_guards() -> Result<()> {
    for (app, enabled, killed) in [
        (Some("opencode"), true, true),
        (Some("claude-code"), true, false),
        (Some("codex"), true, false),
        (None, true, false),
        (Some("opencode"), false, false),
    ] {
        let root = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let mut cfg = Config::builtin();
        cfg.workflow.retire_workers = enabled;
        let git = WfGit::default();
        let hc = WfHc::default();
        let old = json!({
            "address": "old", "state": "live", "status": {"app": app}
        });
        store.upsert_terminal(&agmag::hc::terminal_row_from(&old))?;
        hc.terminals.borrow_mut().push(old);
        let mut row = queued(&store, &cfg, &git, root.path(), "abc")?;
        row.terminal = Some("old".into());
        assert!(store.cas_task_run(&row, "queued")?);
        engine().tick(&store, &cfg, &hc, &git, 10)?;
        assert_eq!(hc.calls.borrow().iter().any(|c| c == "kill old"), killed);
        assert!(!hc.calls.borrow().iter().any(|c| c.starts_with("interrupt")));
        assert_eq!(
            store.terminal("old")?.unwrap().state,
            if killed { "finished" } else { "live" }
        );
        assert!(store.inbox(true)?.iter().all(|i| i.source != "request"));
    }
    Ok(())
}

#[test]
fn attention_notifies_manager_but_never_sends_to_user() -> Result<()> {
    for manager in ["ceo", "user"] {
        let root = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let cfg = Config::builtin();
        let git = WfGit::default();
        let hc = WfHc {
            fail_run: true,
            ..Default::default()
        };
        let mut row = queued(&store, &cfg, &git, root.path(), "abc")?;
        row.manager = Some(manager.into());
        assert!(store.cas_task_run(&row, "queued")?);
        engine().tick(&store, &cfg, &hc, &git, 10)?;
        let count: i64 = store.conn().query_row(
            "SELECT COUNT(*) FROM messages WHERE to_t = ?1",
            [manager],
            |r| r.get(0),
        )?;
        assert_eq!(count, if manager == "user" { 0 } else { 1 });
        assert_eq!(
            store
                .inbox(true)?
                .iter()
                .filter(|i| i.source == "workflow")
                .count(),
            1
        );
    }
    Ok(())
}

struct GateFixture {
    store: Rc<Store>,
    cfg: Config,
    git: WfGit,
    hc: WfHc,
    gate: FakeGate,
    engine: Engine,
    now: i64,
    _root: tempfile::TempDir,
}

impl GateFixture {
    fn new(tier: &str, app: &str) -> Result<Self> {
        Self::with_brief(tier, app, None)
    }

    fn with_brief(tier: &str, app: &str, brief: Option<&str>) -> Result<Self> {
        let root = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let cfg = Config::builtin();
        let git = WfGit::default();
        let hc = WfHc {
            apps: HashMap::from([(format!("worker-{tier}"), app.into())]),
            ..Default::default()
        };
        if let Some(brief) = brief {
            task_file(root.path(), brief);
        }
        let mut row = queued(&store, &cfg, &git, root.path(), "abc")?;
        row.tier = tier.into();
        assert!(store.cas_task_run(&row, "queued")?);
        let gate = FakeGate::default();
        let mut f = Self {
            store: Rc::new(store),
            cfg,
            git,
            hc,
            engine: Engine::new(Box::new(gate.clone())),
            gate,
            now: 10,
            _root: root,
        };
        f.tick()?;
        assert_eq!(f.row()?.state, "working");
        Ok(f)
    }

    fn tick(&mut self) -> Result<()> {
        self.now += 1;
        self.engine
            .tick(&self.store, &self.cfg, &self.hc, &self.git, self.now)
    }

    fn row(&self) -> Result<TaskRun> {
        Ok(self.store.task_run("abc")?.unwrap())
    }

    fn enter_gate(&mut self) -> Result<()> {
        report(&self.store, "t1", "BÁO CÁO")?;
        self.tick()?;
        assert_eq!(self.row()?.state, "gate_checking");
        Ok(())
    }

    fn pass_gate(&mut self) -> Result<()> {
        self.enter_gate()?;
        self.gate.queue(true, "ok");
        self.tick()
    }

    fn enter_docs(&mut self) -> Result<()> {
        let mut row = self.row()?;
        row.docs_tpl = Some("docs".into());
        assert!(self.store.cas_task_run(&row, "working")?);
        self.pass_gate()?;
        report(&self.store, "t2", "ĐẠT")?;
        self.tick()?;
        assert_eq!(self.row()?.state, "docs_updating");
        Ok(())
    }

    fn fail_twice(&mut self) -> Result<()> {
        for error in ["first failure", "second failure"] {
            self.enter_gate()?;
            self.gate.queue(false, error);
            self.tick()?;
        }
        Ok(())
    }
}

#[test]
fn gate_pass_stores_receipt_and_exports_json_to_main_repo() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    f.git
        .files_at_head
        .borrow_mut()
        .insert("Cargo.toml".into(), "config".into());
    f.pass_gate()?;
    let row = f.row()?;
    let receipt = f.store.audit_receipt("abc")?.expect("passing gate receipt");
    assert_eq!(receipt.head_sha, *f.git.head.borrow());
    assert_eq!(receipt.base_sha, row.base_sha);
    assert_eq!(
        receipt.config_hash,
        agmag::workflow::receipt::config_hash([("Cargo.toml", "config")])
    );
    assert!(receipt.guard_ok);
    assert_eq!(receipt.gate_exit, 0);
    assert_eq!(receipt.finished_ms, f.now);
    let export = Path::new(&row.repo_cwd).join(".agents/.runtime/audit/abc.json");
    let mut json: Value = serde_json::from_str(&std::fs::read_to_string(export)?)?;
    assert_eq!(
        json.as_object_mut().unwrap().remove("gate_sha"),
        Some(json!(receipt.head_sha))
    );
    assert_eq!(json, serde_json::to_value(receipt)?);
    assert!(
        !Path::new(&row.worktree_path)
            .join(".agents/.runtime/audit/abc.json")
            .exists()
    );
    Ok(())
}

#[test]
fn lost_cas_stores_no_receipt_and_no_export() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    let store = Rc::clone(&f.store);
    f.git.on_files_at_rev = Some(Box::new(move || {
        assert!(store.conn().is_autocommit());
        let mut row = store.task_run("abc")?.unwrap();
        row.state = "cancelled".into();
        assert!(store.cas_task_run(&row, "gate_checking")?);
        Ok(())
    }));
    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "cancelled");
    assert_eq!(row.attempt, 0, "passing gate must lose the run CAS");
    assert_eq!(f.gate.starts(), 1);
    assert_eq!(f.store.audit_receipt("abc")?, None);
    let actions: i64 = f.store.conn().query_row(
        "SELECT count(*) FROM actions WHERE kind IN ('workflow_gate', 'workflow_error')",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(actions, 0);
    for cwd in [&row.repo_cwd, &row.worktree_path] {
        assert!(
            !Path::new(cwd)
                .join(".agents/.runtime/audit/abc.json")
                .exists()
        );
    }
    Ok(())
}

#[test]
fn receipt_export_failure_still_advances_gate_and_persists_receipt() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let export = Path::new(&f.row()?.repo_cwd).join(".agents/.runtime/audit/abc.json");
    std::fs::create_dir_all(&export)?;
    f.pass_gate()?;
    assert_eq!(f.row()?.state, "reviewing");
    let receipt = f.store.audit_receipt("abc")?.expect("passing gate receipt");
    assert_eq!(receipt.head_sha, *f.git.head.borrow());
    assert_eq!(receipt.finished_ms, f.now);
    let action_ok: bool = f.store.conn().query_row(
        "SELECT ok FROM actions WHERE kind = 'workflow_gate' AND target = 'abc'",
        [],
        |row| row.get(0),
    )?;
    assert!(action_ok);
    assert!(export.is_dir());
    Ok(())
}

#[test]
fn gate_pass_with_dirty_worktree_pauses_before_spawning_reviewer() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    f.tick()?;
    let spawns = f.hc.runs.borrow().len();
    f.git.clean.set(false);
    f.gate
        .0
        .sender
        .borrow_mut()
        .take()
        .unwrap()
        .send(GateOutcome {
            ok: true,
            output: "ok".into(),
        })?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("gate_checking"));
    assert_eq!(f.hc.runs.borrow().len(), spawns);
    assert_eq!(f.store.audit_receipt("abc")?, None);
    assert!(
        !Path::new(&row.repo_cwd)
            .join(".agents/.runtime/audit/abc.json")
            .exists()
    );
    Ok(())
}

#[test]
fn failed_gate_or_guard_does_not_issue_receipt() -> Result<()> {
    for guard_failure in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.enter_gate()?;
        if guard_failure {
            f.git.diff.replace(LINT_BYPASS_DIFF.into());
        }
        f.gate.queue(false, "failed");
        f.tick()?;
        assert_eq!(f.store.audit_receipt("abc")?, None);
        assert!(
            !Path::new(&f.row()?.repo_cwd)
                .join(".agents/.runtime/audit/abc.json")
                .exists()
        );
    }
    Ok(())
}

#[test]
fn engine_passes_gate_shell_to_job() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let mut row = f.row()?;
    row.gate_shell = Some("pwsh".into());
    assert!(f.store.cas_task_run(&row, "working")?);
    f.enter_gate()?;
    f.tick()?;
    assert_eq!(*f.gate.0.shells.borrow(), [GateShell::Pwsh]);
    Ok(())
}

fn report(store: &Store, from: &str, kind: &str) -> Result<i64> {
    stage_message(store, from, kind, "")
}

fn stage_message(store: &Store, from: &str, kind: &str, text: &str) -> Result<i64> {
    store.add_message(&MessageRow {
        from: from.into(),
        to: "user".into(),
        kind: kind.into(),
        task: Some("abc".into()),
        text: text.into(),
        status: "inbox".into(),
        ..Default::default()
    })
}

const LINT_BYPASS_DIFF: &str = "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n+// eslint-disable-next-line";

#[test]
fn report_moves_to_gate_and_pass_spawns_reviewer() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    *f.git.head.borrow_mut() = "abcdef0123456789abcdef0123456789abcdef01".into();
    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.attempt, 1);
    assert_eq!(row.head_sha.as_ref(), Some(&*f.git.head.borrow()));
    assert_eq!(row.state, "reviewing");
    assert_eq!(row.stage_terminal.as_deref(), Some("t2"));
    let runs = f.hc.runs.borrow();
    assert_eq!(runs[1].name.as_deref(), Some("wf-abc-r2"));
    assert_eq!(runs[1].labels["agm.role"], "reviewer");
    Ok(())
}

#[test]
fn worker_report_in_english_moves_to_gate() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    report(&f.store, "t1", "REPORT")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "gate_checking");
    *f.git.head.borrow_mut() = "abcdef0123456789abcdef0123456789abcdef01".into();
    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.attempt, 1);
    assert_eq!(row.head_sha.as_ref(), Some(&*f.git.head.borrow()));
    assert_eq!(row.state, "reviewing");
    assert_eq!(row.stage_terminal.as_deref(), Some("t2"));
    let runs = f.hc.runs.borrow();
    assert_eq!(runs[1].name.as_deref(), Some("wf-abc-r2"));
    assert_eq!(runs[1].labels["agm.role"], "reviewer");
    Ok(())
}

#[test]
fn finished_worker_goes_to_gate() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.store.finish_terminal("t1", None, f.now)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "gate_checking");
    f.gate.queue(true, "ok");
    f.tick()?;
    assert_eq!(f.row()?.attempt, 1);
    assert_eq!(f.row()?.state, "reviewing");
    Ok(())
}

#[test]
fn dirty_worktree_fails_gate_without_running_it() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.git.clean.set(false);
    f.enter_gate()?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(f.gate.starts(), 0);
    assert!(row.last_error.unwrap().contains("uncommitted"));
    assert_eq!(row.tier_failures, 1);
    Ok(())
}

#[test]
fn eslint_disable_blocked_with_zero_llm_tokens() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.git.diff.replace(LINT_BYPASS_DIFF.into());
    f.enter_gate()?;
    f.tick()?;
    assert_eq!(f.gate.starts(), 0);
    assert!(
        f.hc.runs
            .borrow()
            .iter()
            .all(|r| r.labels["agm.role"] != "reviewer")
    );
    assert!(f.row()?.last_error.unwrap().contains("eslint-disable"));
    let ok: bool = f.store.conn().query_row(
        "SELECT ok FROM actions WHERE kind = 'workflow_gate' AND target = 'abc'",
        [],
        |r| r.get(0),
    )?;
    assert!(!ok);
    Ok(())
}

#[test]
fn block_lint_bypass_false_skips_scan() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    assert_eq!(f.row()?.files_allowed, None);
    f.cfg.workflow.block_lint_bypass = false;
    f.cfg.workflow.require_commit_prefix = true;
    f.git.diff.replace(LINT_BYPASS_DIFF.into());
    f.git
        .subjects
        .borrow_mut()
        .push(("bad".into(), "no prefix".into(), false));
    f.enter_gate()?;
    f.gate.queue(true, "ok");
    f.tick()?;
    assert_eq!(f.gate.starts(), 1);
    assert_eq!(f.row()?.state, "reviewing");
    assert!(!f.store.audit_receipt("abc")?.unwrap().guard_ok);
    Ok(())
}

#[test]
fn gate_blocks_paths_outside_submitted_scope_even_without_lint_guard() -> Result<()> {
    for guard_enabled in [true, false] {
        let mut f = GateFixture::with_brief("fast", "opencode", Some("files_allowed: src/a.rs"))?;
        f.cfg.workflow.block_lint_bypass = guard_enabled;
        assert_eq!(f.row()?.files_allowed.as_deref(), Some("src/a.rs"));
        std::fs::write(
            f.row()?.task_file.unwrap(),
            "files_allowed: src/a.rs, src/b.rs",
        )?;
        f.git
            .diff
            .replace("diff --git a/src/b.rs b/src/b.rs\n".into());
        f.enter_gate()?;
        f.tick()?;
        assert_eq!(f.gate.starts(), 0);
        assert_eq!(
            f.row()?.last_error.as_deref(),
            Some("files outside files_allowed:\nsrc/b.rs"),
        );
        assert!(f.store.audit_receipt("abc")?.is_none());
    }
    Ok(())
}

#[test]
fn gate_runs_command_for_paths_inside_submitted_scope() -> Result<()> {
    let mut f = GateFixture::with_brief(
        "fast",
        "opencode",
        Some("files_allowed: src/a.rs, , docs/,"),
    )?;
    assert_eq!(f.row()?.files_allowed.as_deref(), Some("src/a.rs, docs/"));
    f.git
        .diff
        .replace("diff --git a/src/a.rs b/src/a.rs\n".into());
    f.pass_gate()?;
    assert_eq!(f.gate.starts(), 1);
    assert_eq!(f.row()?.state, "reviewing");
    Ok(())
}

#[test]
fn submit_rejects_invalid_files_allowed_without_writing_run() -> Result<()> {
    for pattern in ["../a.rs", ",", "C:src/a.rs"] {
        let root = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let cfg = Config::builtin();
        let git = WfGit::default();
        task_file(root.path(), &format!("files_allowed: {pattern}"));
        let err = queued(&store, &cfg, &git, root.path(), "abc").unwrap_err();
        assert!(err.to_string().contains("files_allowed"), "{err:#}");
        assert!(store.task_run("abc")?.is_none());
    }
    Ok(())
}

#[test]
fn receipt_records_whether_guard_ran_before_pending_gate() -> Result<()> {
    for guard_enabled in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.cfg.workflow.block_lint_bypass = guard_enabled;
        f.enter_gate()?;
        f.tick()?;
        f.cfg.workflow.block_lint_bypass = !guard_enabled;
        f.gate
            .0
            .sender
            .borrow_mut()
            .take()
            .unwrap()
            .send(GateOutcome {
                ok: true,
                output: "ok".into(),
            })?;
        f.tick()?;
        assert_eq!(
            f.store.audit_receipt("abc")?.unwrap().guard_ok,
            guard_enabled
        );
    }
    Ok(())
}

#[test]
fn config_tampering_and_bad_commit_prefix_stop_before_the_gate_command() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.require_commit_prefix = true;
    f.git.diff.replace(
        "diff --git a/Cargo.toml b/Cargo.toml\n--- a/Cargo.toml\n+++ b/Cargo.toml\n@@ -2 +2 @@\n-dead_code = 'deny'\n+dead_code = 'allow'\n".into(),
    );
    f.git.files_at_base.borrow_mut().insert(
        "Cargo.toml".into(),
        "[lints.rust]\ndead_code = 'deny'\n".into(),
    );
    f.git.files_at_head.borrow_mut().insert(
        "Cargo.toml".into(),
        "[lints.rust]\ndead_code = 'allow'\n".into(),
    );
    f.git
        .subjects
        .borrow_mut()
        .push(("bad".into(), "no prefix".into(), false));
    f.enter_gate()?;
    f.tick()?;
    assert_eq!(f.gate.starts(), 0);
    let error = f.row()?.last_error.unwrap();
    assert!(error.contains("lint bypass blocked:"), "{error}");
    assert!(
        error.contains("Cargo.toml: lint/CI config changed"),
        "{error}"
    );
    assert!(
        error.contains("commit bad: subject must start with 'abc:'"),
        "{error}"
    );
    Ok(())
}

#[test]
fn valid_prefix_and_agents_only_commits_pass_the_gate() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.require_commit_prefix = true;
    f.git.subjects.replace(vec![
        ("code".into(), "abc: code change".into(), false),
        ("review".into(), "review evidence".into(), true),
    ]);
    f.enter_gate()?;
    f.gate.queue(true, "ok");
    f.tick()?;
    assert_eq!(f.gate.starts(), 1);
    assert_eq!(f.row()?.state, "reviewing");
    Ok(())
}

#[test]
fn first_failure_sends_error_to_live_worker() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    let seen = f.store.max_message_id()?;
    f.hc.calls.borrow_mut().clear();
    f.gate.queue(false, "broken check");
    f.tick()?;
    assert!(f.hc.calls.borrow().iter().any(|call| {
        call.starts_with("send t1 ")
            && call.contains("[FAIL] [ID abc]")
            && call.contains("broken check")
    }));
    let feedback = f.store.messages(1)?.pop().unwrap();
    assert_eq!(feedback.status, "sent");
    assert_eq!(feedback.id, seen + 1);
    assert_eq!(f.hc.calls.borrow().len(), 1);
    assert_eq!(f.row()?.state, "working");
    assert_eq!(f.row()?.msg_seen_id, seen);
    assert_eq!(f.hc.runs.borrow().len(), 1);
    Ok(())
}

#[test]
fn gate_feedback_is_dropped_when_cancel_wins_the_cas() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    let seen = f.store.max_message_id()?;
    f.hc.calls.borrow_mut().clear();
    f.store.conn().execute_batch(
        "CREATE TRIGGER winning_cancel BEFORE UPDATE ON task_runs
         WHEN OLD.state = 'gate_checking' AND NEW.state != 'cancelled'
         BEGIN
           UPDATE task_runs SET state = 'cancelled' WHERE task_id = OLD.task_id;
           SELECT RAISE(IGNORE);
         END;",
    )?;
    f.gate.queue(false, "broken check");
    f.tick()?;
    assert_eq!(f.row()?.attempt, 0);
    assert_eq!(
        f.store.max_message_id()?,
        seen,
        "feedback message was recorded"
    );
    assert!(!f.hc.calls.borrow().iter().any(|c| c.starts_with("send ")));
    Ok(())
}

#[test]
fn first_failure_with_dead_worker_respawns_same_tier() -> Result<()> {
    let mut f = GateFixture::new("mid", "opencode")?;
    f.store.finish_terminal("t1", None, f.now)?;
    f.hc.terminals.borrow_mut()[0]["state"] = json!("finished");
    f.tick()?;
    f.gate.queue(false, "broken check");
    f.tick()?;
    assert_eq!(f.row()?.state, "queued");
    assert!(
        !f.hc
            .calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("send t1 "))
    );
    f.tick()?;
    let runs = f.hc.runs.borrow();
    assert_eq!(runs[1].name.as_deref(), Some("wf-abc-w2"));
    assert_eq!(runs[1].argv[0], "worker-mid");
    assert!(runs[1].argv[1].contains("Previous attempt failed:"));
    assert!(runs[1].argv[1].contains("broken check"));
    Ok(())
}

#[test]
fn two_failures_escalate_tier() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.fail_twice()?;
    let row = f.row()?;
    assert_eq!(row.tier, "mid");
    assert_eq!(row.tier_failures, 0);
    assert_eq!(row.state, "queued");
    f.tick()?;
    assert_eq!(f.hc.runs.borrow()[1].argv[0], "worker-mid");
    let detail: String = f.store.conn().query_row(
        "SELECT detail FROM actions WHERE kind = 'workflow_escalate'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(detail, "fast → mid");
    Ok(())
}

#[test]
fn strong_exhausted_needs_attention() -> Result<()> {
    let mut f = GateFixture::new("strong", "opencode")?;
    f.fail_twice()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("queued"));
    assert_eq!(row.brief_extra.as_deref(), Some("second failure"));
    assert!(f.store.inbox(true)?.iter().any(|i| {
        i.source == "workflow" && i.text.contains("abc") && i.text.contains("resume")
    }));
    f.tick()?;
    assert_eq!(f.hc.runs.borrow().len(), 1);
    Ok(())
}

#[test]
fn retire_kills_only_opencode() -> Result<()> {
    for (app, killed) in [("opencode", true), ("claude-code", false), ("codex", false)] {
        let mut f = GateFixture::new("fast", app)?;
        f.fail_twice()?;
        f.tick()?;
        let calls = f.hc.calls.borrow();
        assert_eq!(calls.iter().any(|c| c == "kill t1"), killed);
        assert!(!calls.iter().any(|c| c.starts_with("interrupt")));
        assert_eq!(
            f.store.terminal("t1")?.unwrap().state,
            if killed { "finished" } else { "live" }
        );
        assert!(f.store.inbox(true)?.iter().all(|i| i.source != "request"));
    }
    Ok(())
}

#[test]
fn retire_disabled_never_kills() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.retire_workers = false;
    f.fail_twice()?;
    f.tick()?;
    assert_eq!(f.row()?.state, "needs_attention");
    assert_eq!(f.hc.runs.borrow().len(), 1);
    assert!(!f.hc.calls.borrow().iter().any(|c| c.starts_with("kill")));
    Ok(())
}

#[test]
fn retirement_requires_fresh_opencode_status() -> Result<()> {
    for fresh_app in [None, Some("codex"), Some("opencode")] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.fail_twice()?;
        let before = f.store.terminal("t1")?.unwrap();
        let mut live = f.hc.terminals.borrow_mut();
        if let Some(app) = fresh_app {
            live[0]["status"]["app"] = json!(app);
        } else {
            live[0]["address"] = json!("unrelated");
        }
        drop(live);
        f.tick()?;
        let killed = fresh_app == Some("opencode");
        assert_eq!(f.hc.calls.borrow().iter().any(|c| c == "kill t1"), killed);
        let after = f.store.terminal("t1")?.unwrap();
        if killed {
            assert_eq!(after.state, "finished");
        } else {
            assert_eq!(after, before);
            let detail: String = f.store.conn().query_row(
                "SELECT detail FROM actions WHERE kind = 'retire_skipped' AND target = 't1'",
                [],
                |r| r.get(0),
            )?;
            assert!(detail.contains(fresh_app.unwrap_or("missing t1")));
        }
    }
    Ok(())
}

#[test]
fn head_moving_during_gate_cannot_receive_a_passing_receipt() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    f.tick()?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    f.gate
        .0
        .sender
        .borrow_mut()
        .take()
        .unwrap()
        .send(GateOutcome {
            ok: true,
            output: "ok".into(),
        })?;
    f.tick()?;
    assert_eq!(f.store.audit_receipt("abc")?, None);
    assert!(f.row()?.last_error.unwrap().contains("HEAD"));
    Ok(())
}

#[test]
fn pending_gate_waits() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    for _ in 0..2 {
        f.tick()?;
        assert_eq!(f.row()?.state, "gate_checking");
        assert_eq!(f.row()?.attempt, 0);
        assert_eq!(f.gate.starts(), 1);
    }
    Ok(())
}

#[test]
fn gate_restarted_after_engine_restart() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    f.tick()?;
    assert_eq!(f.gate.starts(), 1);
    f.engine = Engine::new(Box::new(f.gate.clone()));
    f.tick()?;
    assert_eq!(f.gate.starts(), 2);
    assert_eq!(f.row()?.attempt, 0);
    f.gate
        .0
        .sender
        .borrow_mut()
        .take()
        .unwrap()
        .send(GateOutcome {
            ok: true,
            output: "ok".into(),
        })?;
    f.tick()?;
    assert_eq!(f.row()?.attempt, 1);
    assert_eq!(f.row()?.state, "reviewing");
    assert_eq!(f.gate.starts(), 2);
    Ok(())
}

#[test]
fn review_pass_without_docs_goes_ready() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let mut row = f.row()?;
    row.manager = Some("ceo".into());
    assert!(f.store.cas_task_run(&row, "working")?);
    f.pass_gate()?;
    report(&f.store, "t2", "ĐẠT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.head_sha.as_ref(), Some(&*f.git.head.borrow()));
    assert!(f.store.inbox(true)?.iter().any(|i| {
        i.source == "workflow"
            && i.kind.as_deref() == Some("ready")
            && i.text.contains("abc")
            && i.text.contains("0123456789ab ")
    }));
    assert!(action_kinds(&f.store).contains(&"workflow_ready".into()));
    let calls = f.hc.calls.borrow();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("send ceo ") && c.contains("[PASS] [ID abc]"))
    );
    assert!(calls.iter().any(|c| c == "kill t2"));
    assert!(calls.iter().any(|c| c == "kill t1"));
    Ok(())
}

fn complete_branch_review(f: &mut GateFixture, committed: bool) -> Result<String> {
    f.pass_gate()?;
    let gated = f.row()?.head_sha.unwrap();
    if committed {
        f.git
            .head
            .replace("abcdef0123456789abcdef0123456789abcdef01".into());
        *f.git.outside.borrow_mut() = Ok(vec![]);
        f.git.files_at_head.borrow_mut().insert(
            ".agents/reviews/abc-1.md".into(),
            format!("verdict: PASS\nreview of {}", &gated[..12]),
        );
    }
    report(&f.store, "t2", "ĐẠT")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "ready");
    Ok(gated)
}

fn branch_notice(store: &Store) -> Result<String> {
    Ok(store
        .inbox(true)?
        .into_iter()
        .find(|i| i.source == "workflow" && i.kind.as_deref() == Some("branch"))
        .expect("open workflow branch inbox item")
        .text)
}

#[test]
fn ready_updates_branches_when_enabled() -> Result<()> {
    for explicit in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.cfg.workflow.update_branches = true;
        let mut row = f.row()?;
        let file = Path::new(&row.repo_cwd).join("BRANCHES.md");
        std::fs::write(&file, "# BRANCHES\n")?;
        if explicit {
            row.branch_entry = Some("custom/entry".into());
            assert!(f.store.cas_task_run(&row, "working")?);
        }
        let entry = row
            .branch_entry
            .unwrap_or_else(|| agmag::workflow::default_branch_entry(&row.repo_cwd, &row.task_id));
        let gated = complete_branch_review(&mut f, true)?;
        let head = f.git.head.borrow().clone();
        let fields = agmag::branches::get(&file, &entry)?.expect("branch entry was published");
        for (key, value) in [
            ("status", "ready".into()),
            ("head", head),
            ("review", format!(".agents/reviews/abc-1.md@{gated}")),
        ] {
            assert!(fields.contains(&(key.into(), value)), "{fields:?}");
        }
        for kind in ["workflow_branch", "branch"] {
            let ok = f.store.conn().query_row(
                "SELECT ok FROM actions WHERE kind = ?1 AND actor = 'agm-workflow'",
                [kind],
                |r| r.get::<_, bool>(0),
            )?;
            assert!(ok, "{kind}");
        }
    }
    Ok(())
}

#[test]
fn branches_refusal_leaves_run_ready_and_opens_inbox() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.update_branches = true;
    let row = f.row()?;
    let file = Path::new(&row.repo_cwd).join("BRANCHES.md");
    std::fs::write(&file, "# BRANCHES\n")?;
    *f.git.outside.borrow_mut() = Ok(vec![]);
    let gated = complete_branch_review(&mut f, false)?;
    let notice = branch_notice(&f.store)?;
    assert!(notice.contains("BRANCHES.md was not updated"), "{notice}");
    assert!(notice.contains("agm branch set "), "{notice}");
    assert!(
        notice.contains(&format!(
            "status=ready head={gated} review=.agents/reviews/abc-1.md@{gated}"
        )),
        "{notice}"
    );
    assert_eq!(std::fs::read_to_string(file)?, "# BRANCHES\n");
    let ok = f.store.conn().query_row(
        "SELECT ok FROM actions WHERE kind = 'workflow_branch'",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    assert!(!ok);
    Ok(())
}

#[test]
fn branches_missing_file_or_no_review_stage() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.update_branches = true;
    let file = Path::new(&f.row()?.repo_cwd).join("BRANCHES.md");
    complete_branch_review(&mut f, true)?;
    let notice = branch_notice(&f.store)?;
    assert!(notice.contains("not found"), "{notice}");
    assert!(!file.exists());

    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.update_branches = true;
    let mut row = f.row()?;
    row.review_tpl = None;
    let file = Path::new(&row.repo_cwd).join("BRANCHES.md");
    std::fs::write(&file, "# BRANCHES\n")?;
    assert!(f.store.cas_task_run(&row, "working")?);
    f.pass_gate()?;
    assert_eq!(f.row()?.state, "ready");
    let notice = branch_notice(&f.store)?;
    assert!(notice.contains("no review record"), "{notice}");
    assert!(
        notice.contains("review=.agents/reviews/<id>-<n>.md@<sha>"),
        "{notice}"
    );
    assert_eq!(std::fs::read_to_string(file)?, "# BRANCHES\n");
    Ok(())
}

#[test]
fn branches_untouched_when_disabled() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let file = Path::new(&f.row()?.repo_cwd).join("BRANCHES.md");
    std::fs::write(&file, "# BRANCHES\n")?;
    complete_branch_review(&mut f, true)?;
    assert_eq!(std::fs::read_to_string(file)?, "# BRANCHES\n");
    assert!(!action_kinds(&f.store).contains(&"workflow_branch".into()));
    Ok(())
}

#[test]
fn review_pass_with_moved_head_regates() -> Result<()> {
    for moves_during_finalization in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.pass_gate()?;
        let gated_head = f.row()?.head_sha;
        let head = "abcdef0123456789abcdef0123456789abcdef01".into();
        if moves_during_finalization {
            f.git.head_on_clean_check.replace(Some(head));
        } else {
            f.git.head.replace(head);
        }
        report(&f.store, "wf-abc-r2", "ĐẠT")?;
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "gate_checking");
        assert_eq!(row.head_sha, gated_head);
        assert!(!action_kinds(&f.store).contains(&"workflow_ready".into()));
    }
    Ok(())
}

#[test]
fn review_commit_inside_agents_does_not_regate() -> Result<()> {
    for with_docs in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        if with_docs {
            let mut row = f.row()?;
            row.docs_tpl = Some("docs".into());
            assert!(f.store.cas_task_run(&row, "working")?);
        }
        f.pass_gate()?;
        let gated = f.row()?.head_sha.unwrap();
        let head = "abcdef0123456789abcdef0123456789abcdef01";
        f.git.head.replace(head.into());
        *f.git.outside.borrow_mut() = Ok(vec![]);
        report(&f.store, "t2", "ĐẠT")?;
        f.tick()?;
        if with_docs {
            assert_eq!(f.row()?.state, "docs_updating");
            assert_eq!(f.row()?.head_sha.as_deref(), Some(gated.as_str()));
            report(&f.store, "t3", "BÁO CÁO")?;
            f.tick()?;
        }
        let row = f.row()?;
        assert_eq!(row.state, "ready");
        assert_eq!(
            row.review_ref,
            Some(format!(".agents/reviews/abc-1.md@{gated}"))
        );
        assert_eq!(row.head_sha.as_deref(), Some(head));
        assert_eq!(f.gate.starts(), 1);
    }
    Ok(())
}

#[test]
fn review_head_check_error_regates() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    let gated = f.row()?.head_sha.unwrap();
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    *f.git.outside.borrow_mut() = Err("boom".into());
    report(&f.store, "t2", "ĐẠT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "gate_checking");
    assert_eq!(
        row.review_ref,
        Some(format!(".agents/reviews/abc-1.md@{gated}"))
    );
    Ok(())
}

#[test]
fn second_round_review_record_number() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix first")?;
    f.tick()?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    f.pass_gate()?;
    report(&f.store, "t3", "ĐẠT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(
        row.review_ref.as_deref(),
        Some(".agents/reviews/abc-2.md@abcdef0123456789abcdef0123456789abcdef01")
    );
    Ok(())
}

#[test]
fn reviewer_fail_in_english_requeues_worker() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    stage_message(&f.store, "t2", "FAIL", "fix first")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "working");
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    f.pass_gate()?;
    report(&f.store, "t3", "PASS")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(
        row.review_ref.as_deref(),
        Some(".agents/reviews/abc-2.md@abcdef0123456789abcdef0123456789abcdef01")
    );
    Ok(())
}

#[test]
fn review_pass_with_docs_spawns_docs_then_ready() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.regate_after_docs = false;
    f.enter_docs()?;
    {
        let runs = f.hc.runs.borrow();
        assert_eq!(runs[2].name.as_deref(), Some("wf-abc-d3"));
        assert_eq!(runs[2].argv[0], "docs");
        assert_eq!(runs[2].labels["agm.role"], "docs");
    }
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    *f.git.outside.borrow_mut() = Ok(vec![]);
    report(&f.store, "t3", "BÁO CÁO")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "ready");
    assert_eq!(f.row()?.head_sha.as_ref(), Some(&*f.git.head.borrow()));
    Ok(())
}

#[test]
fn docs_commit_regates_then_ready() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let spawns = f.hc.runs.borrow().len();
    let docs_head = "abcdef0123456789abcdef0123456789abcdef01";
    f.git.head.replace(docs_head.into());
    report(&f.store, "t3", "BÁO CÁO")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "gate_checking");
    assert!(row.docs_done);
    assert!(
        action_kinds(&f.store)
            .iter()
            .any(|kind| kind == "workflow_docs")
    );

    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.head_sha.as_deref(), Some(docs_head));
    assert_eq!(row.gate_sha.as_deref(), Some(docs_head));
    assert_eq!(row.attempt, 2);
    assert_eq!(f.hc.runs.borrow().len(), spawns);
    assert_eq!(f.gate.starts(), 2);
    Ok(())
}

#[test]
fn docs_regate_failure_needs_attention_without_escalation() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let mut before = f.row()?;
    before.tier_failures = 1;
    before.brief_extra = Some("earlier feedback".into());
    assert!(f.store.cas_task_run(&before, "docs_updating")?);
    let spawns = f.hc.runs.borrow().len();
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    report(&f.store, "t3", "BÁO CÁO")?;
    f.tick()?;

    let output = "compile failed\nsee compiler output";
    f.gate.queue(false, output);
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("gate_checking"));
    assert_eq!(row.attempt, before.attempt + 1);
    assert_eq!(row.last_error.as_deref(), Some(output));
    assert_eq!(row.tier, before.tier);
    assert_eq!(row.tier_failures, before.tier_failures);
    assert_eq!(row.brief_extra, before.brief_extra);
    assert!(
        !f.hc
            .calls
            .borrow()
            .iter()
            .any(|call| { call.starts_with("send t1 ") && call.contains("Gate attempt") })
    );
    assert_eq!(f.hc.runs.borrow().len(), spawns);

    let resumed = resume(&f.store, "abc", "ceo", false, f.now)?;
    assert_eq!(resumed.state, "gate_checking");
    assert!(resumed.docs_done);
    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.last_error, None);
    assert_eq!(f.hc.runs.borrow().len(), spawns);
    Ok(())
}

#[test]
fn docs_without_code_change_goes_ready() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let docs_head = "abcdef0123456789abcdef0123456789abcdef01";
    f.git.head.replace(docs_head.into());
    *f.git.outside.borrow_mut() = Ok(vec![]);
    report(&f.store, "t3", "ĐẠT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.head_sha.as_deref(), Some(docs_head));
    assert_eq!(f.gate.starts(), 1);
    Ok(())
}

#[test]
fn agents_only_docs_commit_keeps_gate_sha() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let gated = f.git.head.borrow().clone();
    let docs_head = "abcdef0123456789abcdef0123456789abcdef01";
    f.git.head.replace(docs_head.into());
    *f.git.outside.borrow_mut() = Ok(vec![]);
    report(&f.store, "t3", "REPORT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.gate_sha.as_deref(), Some(gated.as_str()));
    assert_eq!(row.head_sha.as_deref(), Some(docs_head));
    assert_eq!(f.gate.starts(), 1);
    let receipt = f.store.audit_receipt("abc")?.expect("passing gate receipt");
    assert_eq!(receipt.head_sha, gated);
    let export = Path::new(&row.repo_cwd).join(".agents/.runtime/audit/abc.json");
    let json: Value = serde_json::from_str(&std::fs::read_to_string(export)?)?;
    assert_eq!(json["head_sha"], docs_head);
    assert_eq!(json["gate_sha"], gated);
    assert_eq!(json["gate_scope"], ".agents/-only diff");
    Ok(())
}

#[test]
fn pre_v12_run_with_moved_head_regates() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let mut row = f.row()?;
    row.gate_sha = None;
    assert!(f.store.cas_task_run(&row, "docs_updating")?);
    f.engine = Engine::new(Box::new(f.gate.clone()));
    let docs_head = "abcdef0123456789abcdef0123456789abcdef01";
    f.git.head.replace(docs_head.into());
    *f.git.outside.borrow_mut() = Ok(vec![]);
    report(&f.store, "t3", "REPORT")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "gate_checking");
    assert!(f.row()?.docs_done);

    f.gate.queue(true, "ok");
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "ready");
    assert_eq!(row.gate_sha.as_deref(), Some(docs_head));
    assert_eq!(f.gate.starts(), 2);
    Ok(())
}

#[test]
fn gate_sha_check_error_regates() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.regate_after_docs = false;
    f.enter_docs()?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    *f.git.outside.borrow_mut() = Err("boom".into());
    report(&f.store, "t3", "REPORT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "gate_checking");
    assert!(row.docs_done);
    assert_eq!(f.gate.starts(), 1);
    Ok(())
}

#[test]
fn docs_terminal_exit_also_regates() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    f.store.finish_terminal("t3", None, f.now)?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "gate_checking");
    assert!(row.docs_done);
    Ok(())
}

#[test]
fn docs_regate_pass_with_dirty_worktree_needs_attention() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_docs()?;
    let prior_receipt = f.store.audit_receipt("abc")?.expect("initial gate receipt");
    let spawns = f.hc.runs.borrow().len();
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    report(&f.store, "t3", "BÁO CÁO")?;
    f.tick()?;
    f.tick()?;
    assert_eq!(f.gate.starts(), 2);
    f.git.clean.set(false);
    f.gate
        .0
        .sender
        .borrow_mut()
        .take()
        .unwrap()
        .send(GateOutcome {
            ok: true,
            output: "ok".into(),
        })?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("gate_checking"));
    assert_eq!(
        row.last_error.as_deref(),
        Some("uncommitted changes after gate")
    );
    assert_eq!(f.hc.runs.borrow().len(), spawns);
    assert_eq!(f.store.audit_receipt("abc")?, Some(prior_receipt));
    Ok(())
}

#[test]
fn review_fail_feeds_back_and_caps_rounds() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.max_review_rounds = 2;
    f.pass_gate()?;
    stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix first")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "working");
    assert_eq!(row.review_rounds, 1);
    assert!(f.hc.calls.borrow().iter().any(|c| {
        c.starts_with("send t1 ") && c.contains("[FAIL] [ID abc]") && c.contains("fix first")
    }));
    f.pass_gate()?;
    stage_message(&f.store, "t3", "CHƯA ĐẠT", "fix again")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.review_rounds, 2);
    assert_eq!(row.paused_from.as_deref(), Some("queued"));
    assert_eq!(row.brief_extra.as_deref(), Some("fix again"));
    Ok(())
}

#[test]
fn resume_past_review_cap_requires_extra_round() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.max_review_rounds = 2;
    for reviewer in ["t2", "t3"] {
        f.pass_gate()?;
        stage_message(&f.store, reviewer, "FAIL", "fix again")?;
        f.tick()?;
    }
    let capped = f.row()?;
    assert_eq!(capped.review_rounds, 2);
    assert_eq!(capped.state, "needs_attention");
    let actions = action_kinds(&f.store);
    let err = resume(&f.store, "abc", "ceo", false, f.now).unwrap_err();
    assert_eq!(
        err.to_string(),
        "abc stopped at the review round limit; pass --extra-round to grant one more round"
    );
    assert_eq!(f.row()?, capped);
    assert_eq!(action_kinds(&f.store), actions);
    assert!(
        f.store
            .inbox(true)?
            .iter()
            .any(|item| item.text.contains("agm workflow resume abc --extra-round"))
    );

    let resumed = resume(&f.store, "abc", "ceo", true, f.now)?;
    assert_eq!(resumed.state, "queued");
    assert_eq!(resumed.review_cap_extra, 1);
    assert_eq!(f.row()?, resumed);
    let (actor, target): (String, String) = f.store.conn().query_row(
        "SELECT actor, target FROM actions WHERE kind = 'workflow_resume_extra_round'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!((actor.as_str(), target.as_str()), ("ceo", "abc"));

    f.tick()?;
    assert_eq!(f.row()?.state, "working");
    f.pass_gate()?;
    stage_message(&f.store, "t4", "FAIL", "still failing")?;
    f.tick()?;
    let capped_again = f.row()?;
    assert_eq!(capped_again.review_rounds, 3);
    assert_eq!(capped_again.state, "needs_attention");
    assert!(resume(&f.store, "abc", "ceo", false, f.now).is_err());
    assert_eq!(f.row()?, capped_again);
    Ok(())
}

#[test]
fn review_cap_includes_stored_extra_round() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.max_review_rounds = 2;
    let mut row = f.row()?;
    row.review_cap_extra = 1;
    assert!(f.store.cas_task_run(&row, "working")?);
    for reviewer in ["t2", "t3"] {
        f.pass_gate()?;
        stage_message(&f.store, reviewer, "FAIL", "fix again")?;
        f.tick()?;
    }
    assert_eq!(f.row()?.review_rounds, 2);
    assert_eq!(f.row()?.state, "working");
    f.pass_gate()?;
    stage_message(&f.store, "t4", "FAIL", "still failing")?;
    f.tick()?;
    assert_eq!(f.row()?.review_rounds, 3);
    assert_eq!(f.row()?.state, "needs_attention");
    Ok(())
}

#[test]
fn resume_other_attention_needs_no_flag() -> Result<()> {
    for extra_round in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.cfg.workflow.stage_timeout_min = 1;
        f.now = f.row()?.stage_ms + 60_001;
        f.tick()?;
        assert_eq!(f.row()?.state, "needs_attention");
        let resumed = resume(&f.store, "abc", "ceo", extra_round, f.now)?;
        assert_eq!(resumed.state, "working");
        assert_eq!(resumed.review_cap_extra, 0);
        assert_eq!(f.row()?, resumed);
        assert_eq!(action_kinds(&f.store).last().unwrap(), "workflow_resume");
    }
    Ok(())
}

#[test]
fn attention_is_a_user_stop_with_inbox_item() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.stage_timeout_min = 1;
    f.now = f.row()?.stage_ms + 60_001;
    f.tick()?;
    assert_eq!(f.row()?.state, "needs_attention");
    // L3: restarts and fair ticks cannot replace an explicit user decision.
    for _ in 0..3 {
        f.engine = Engine::new(Box::new(f.gate.clone()));
        f.tick()?;
    }
    assert_eq!(f.row()?.state, "needs_attention");
    let items = f.store.inbox(true)?;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].source, "workflow");
    assert_eq!(items[0].kind.as_deref(), Some("needs_attention"));
    assert!(items[0].text.contains("abc"), "{}", items[0].text);
    Ok(())
}

#[test]
fn crash_before_reviewer_retirement_retires_on_restart() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    f.git
        .head
        .replace("abcdef0123456789abcdef0123456789abcdef01".into());
    let verdict = stage_message(&f.store, "t2", "PASS", "review passed")?;
    let mut row = f.row()?;
    // Crash snapshot: regate_review saved gate_checking, before draining retirement.
    row.state = "gate_checking".into();
    row.retire_pending = row.stage_terminal.clone();
    row.msg_seen_id = verdict;
    row.review_ref = Some(format!(
        ".agents/reviews/abc-1.md@{}",
        row.head_sha.as_deref().unwrap()
    ));
    row.stage_ms = f.now;
    row.updated_ms = f.now;
    assert!(f.store.cas_task_run(&row, "reviewing")?);
    f.engine = Engine::new(Box::new(f.gate.clone()));
    f.gate.queue(true, "ok");
    f.tick()?;
    assert_eq!(f.row()?.stage_terminal.as_deref(), Some("t3"));
    assert_eq!(f.store.terminal("t3")?.unwrap().state, "live");
    assert_eq!(f.store.terminal("t2")?.unwrap().state, "finished");
    assert_eq!(f.row()?.retire_pending, None);
    let calls = f.hc.calls.borrow();
    let kill = calls.iter().position(|call| call == "kill t2").unwrap();
    let spawn = calls
        .iter()
        .position(|call| call.contains("wf-abc-r3"))
        .unwrap();
    assert!(kill < spawn);
    Ok(())
}

#[test]
fn drain_retire_twice_kills_once() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    stage_message(&f.store, "t2", "PASS", "review passed")?;
    // Interrupt reconciliation after the host kill and before the local terminal update.
    f.store.conn().execute_batch(
        "CREATE TEMP TRIGGER crash_retire BEFORE UPDATE OF state ON terminals
         WHEN NEW.address = 't2' AND NEW.state = 'finished'
         BEGIN SELECT RAISE(ABORT, 'interrupted retirement'); END;",
    )?;
    f.tick()?;
    assert_eq!(f.row()?.state, "ready");
    assert_eq!(f.row()?.retire_pending.as_deref(), Some("t2"));

    f.engine = Engine::new(Box::new(f.gate.clone()));
    f.tick()?;
    assert_eq!(f.row()?.retire_pending.as_deref(), Some("t2"));

    f.store.conn().execute_batch("DROP TRIGGER crash_retire;")?;
    f.engine = Engine::new(Box::new(f.gate.clone()));
    f.tick()?;
    assert_eq!(f.store.terminal("t2")?.unwrap().state, "finished");
    assert_eq!(f.row()?.retire_pending, None);
    assert_eq!(
        f.hc.calls
            .borrow()
            .iter()
            .filter(|call| *call == "kill t2")
            .count(),
        1
    );
    Ok(())
}

fn retire_manual_items(store: &Store) -> Result<Vec<agmag::store::InboxRow>> {
    Ok(store
        .inbox(true)?
        .into_iter()
        .filter(|item| item.kind.as_deref() == Some("retire_manual"))
        .collect())
}

#[test]
fn failed_retirement_opens_inbox_then_clears_intent() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    stage_message(&f.store, "t2", "PASS", "review passed")?;
    // The fresh `hc get` that must confirm the reviewer before a kill fails once.
    f.hc.fail_get.set(true);
    f.tick()?;
    f.tick()?;

    assert_eq!(f.row()?.state, "ready");
    assert_eq!(f.row()?.retire_pending, None);
    assert_eq!(f.store.terminal("t2")?.unwrap().state, "live");
    assert!(f.hc.calls.borrow().iter().all(|call| call != "kill t2"));
    let items = retire_manual_items(&f.store)?;
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].text.contains("abc") && items[0].text.contains("t2"));
    assert!(items[0].text.contains("failed"), "{}", items[0].text);
    Ok(())
}

#[test]
fn retire_workers_off_claude_reviewer_opens_no_inbox() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.retire_workers = false;
    f.hc.apps.insert("reviewer".into(), "claude-code".into());
    f.pass_gate()?;
    stage_message(&f.store, "t2", "PASS", "review passed")?;
    f.tick()?;

    assert_eq!(f.row()?.state, "ready");
    assert_eq!(f.row()?.retire_pending, None);
    assert!(retire_manual_items(&f.store)?.is_empty());
    assert!(f.hc.calls.borrow().iter().all(|call| call != "kill t2"));
    Ok(())
}

#[test]
fn retire_pending_claude_reviewer_opens_inbox_not_kill() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.hc.apps.insert("reviewer".into(), "claude-code".into());
    f.pass_gate()?;
    let mut row = f.row()?;
    row.state = "ready".into();
    row.retire_pending = row.stage_terminal.clone();
    assert!(f.store.cas_task_run(&row, "reviewing")?);
    // A crash after opening the inbox item but before clearing the intent must be safe to replay.
    f.store.conn().execute_batch(
        "CREATE TEMP TRIGGER crash_retire BEFORE UPDATE OF retire_pending ON task_runs
         WHEN OLD.retire_pending IS NOT NULL AND NEW.retire_pending IS NULL
         BEGIN SELECT RAISE(ABORT, 'interrupted retirement'); END;",
    )?;
    f.tick()?;
    assert_eq!(f.row()?.retire_pending.as_deref(), Some("t2"));
    let manual_id = f
        .store
        .inbox(true)?
        .into_iter()
        .find(|item| item.kind.as_deref() == Some("retire_manual"))
        .expect("manual retirement was published before clearing the intent")
        .id;
    f.store.conn().execute_batch("DROP TRIGGER crash_retire;")?;
    f.engine = Engine::new(Box::new(f.gate.clone()));
    f.tick()?;

    assert_eq!(f.row()?.retire_pending, None);
    assert_eq!(f.store.terminal("t2")?.unwrap().state, "live");
    assert!(
        f.hc.calls
            .borrow()
            .iter()
            .all(|call| !call.starts_with("kill "))
    );
    let items: Vec<_> = f
        .store
        .inbox(true)?
        .into_iter()
        .filter(|item| item.kind.as_deref() == Some("retire_manual"))
        .collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, manual_id);
    assert_eq!(items[0].source, "workflow");
    assert_eq!(items[0].terminal, None);
    assert!(items[0].text.contains("abc") && items[0].text.contains("t2"));
    Ok(())
}

#[test]
fn reviewer_exit_without_verdict_needs_attention() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    f.store.finish_terminal("t2", None, f.now)?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("spawning"));
    assert_eq!(row.spawn_role.as_deref(), Some("reviewer"));
    assert_eq!(f.hc.runs.borrow().len(), 2);
    resume(&f.store, "abc", "ceo", false, f.now)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "reviewing");
    assert_eq!(f.row()?.stage_terminal.as_deref(), Some("t3"));
    assert_eq!(f.hc.runs.borrow()[2].name.as_deref(), Some("wf-abc-r3"));
    Ok(())
}

#[test]
fn question_pauses_and_resume_continues() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let question = stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "paused");
    assert_eq!(row.paused_from.as_deref(), Some("working"));
    assert_eq!(row.msg_seen_id, question);
    assert!(action_kinds(&f.store).contains(&"workflow_pause".into()));
    assert!(f.store.inbox(true)?.iter().all(|i| i.source != "workflow"));
    report(&f.store, "t1", "BÁO CÁO")?;
    f.tick()?;
    assert_eq!(f.row()?, row);
    resume(&f.store, "abc", "ceo", false, f.now)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "gate_checking");
    Ok(())
}

#[test]
fn auto_resume_off_keeps_paused() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    answer(&f.store, "ceo", "t1", "use the new one")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    Ok(())
}

/// The validator accepts " Answered " (trimmed, case-insensitive); the engine must agree.
fn auto_resume_answered_by_message_normalised() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = " Answered ".into();
    f.cfg.workflow.validate()?;
    stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    answer(&f.store, "ceo", "t1", "use the new one")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "working");
    Ok(())
}

#[test]
fn auto_resume_answered_by_message() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    answer(&f.store, "ceo", "t1", "use the new one")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "working");
    auto_resume_answered_by_message_normalised()?;
    assert_eq!(row.paused_from, None);
    let (actor, detail): (String, String) = f.store.conn().query_row(
        "SELECT actor, detail FROM actions WHERE kind = 'workflow_resume'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(actor, "agm-workflow");
    assert!(detail.contains("auto"), "{detail}");
    Ok(())
}

#[test]
fn auto_resume_answered_by_reply() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    f.store
        .set_terminal_status("t1", Some("blocked"), None, None, 0, f.now)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    f.store
        .set_terminal_status("t1", Some("idle"), None, None, 0, f.now)?;
    f.store
        .log_action("user", "reply", "t1", "yes", true, f.now + 1)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "working");

    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    f.store
        .set_terminal_status("t1", Some("blocked"), None, None, 0, f.now)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    f.store
        .set_terminal_status("t1", Some("idle"), None, None, 0, f.now)?;
    f.store
        .log_action("user", "reply", "t1", "no", false, f.now + 1)?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    Ok(())
}

#[test]
fn auto_resume_requires_live_unblocked_terminal() -> Result<()> {
    // Finished terminal.
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    f.store.finish_terminal("t1", None, f.now)?;
    answer(&f.store, "ceo", "t1", "use the new one")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");

    // Still blocked.
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    stage_message(&f.store, "t1", "HỎI", "which API?")?;
    f.tick()?;
    f.store
        .set_terminal_status("t1", Some("blocked"), None, None, 0, f.now)?;
    answer(&f.store, "ceo", "t1", "use the new one")?;
    f.tick()?;
    assert_eq!(f.row()?.state, "paused");
    Ok(())
}

#[test]
fn needs_attention_never_auto_resumes() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.auto_resume = "answered".into();
    f.cfg.workflow.stage_timeout_min = 1;
    f.now = f.row()?.stage_ms + 60_001;
    f.tick()?;
    let attention = f.row()?;
    assert_eq!(attention.state, "needs_attention");
    answer(&f.store, "ceo", "t1", "are you there?")?;
    f.tick()?;
    assert_eq!(f.row()?, attention);
    Ok(())
}

fn answer(store: &Store, from: &str, to: &str, text: &str) -> Result<i64> {
    store.add_message(&MessageRow {
        from: from.into(),
        to: to.into(),
        kind: "BÁO CÁO".into(),
        task: Some("abc".into()),
        text: text.into(),
        status: "sent".into(),
        ..Default::default()
    })
}

#[test]
fn blocked_status_pauses() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.store
        .set_terminal_status("t1", Some("blocked"), None, None, 0, f.now)?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "paused");
    assert_eq!(row.paused_from.as_deref(), Some("working"));
    Ok(())
}

#[test]
fn stage_timeout_needs_attention() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.stage_timeout_min = 1;
    f.now = f.row()?.stage_ms + 60_000 - 1;
    f.tick()?;
    assert_eq!(f.row()?.state, "working");
    f.now += 999;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("working"));
    assert!(!f.hc.calls.borrow().iter().any(|c| c.starts_with("kill ")));
    Ok(())
}

#[test]
fn ready_requires_clean_worktree() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    f.git.clean.set(false);
    report(&f.store, "t2", "ĐẠT")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("gate_checking"));
    assert!(
        f.store
            .inbox(true)?
            .iter()
            .all(|i| i.kind.as_deref() != Some("ready"))
    );
    assert!(!f.hc.calls.borrow().iter().any(|c| c == "kill t1"));
    Ok(())
}

#[test]
fn cancel_during_gate_drops_pending_job() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.enter_gate()?;
    f.tick()?;
    assert_eq!(f.gate.starts(), 1);
    let tx = f.gate.0.sender.borrow_mut().take().unwrap();
    cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    f.tick()?;
    assert!(
        tx.send(GateOutcome {
            ok: true,
            output: "ok".into()
        })
        .is_err()
    );
    assert_eq!(f.row()?.state, "cancelled");
    assert_eq!(f.row()?.attempt, 0);
    assert_eq!(f.hc.runs.borrow().len(), 1);
    assert!(f.hc.calls.borrow().iter().any(|c| c == "kill t1"));
    Ok(())
}

#[test]
fn cancelling_retires_worker_and_reviewer_as_workflow_agent() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    for address in ["t1", "t2"] {
        assert!(f.hc.calls.borrow().contains(&format!("kill {address}")));
        assert_eq!(f.store.terminal(address)?.unwrap().state, "finished");
        let actor: String = f.store.conn().query_row(
            "SELECT actor FROM actions WHERE kind = 'kill' AND target = ? AND ok = 1",
            [address],
            |r| r.get(0),
        )?;
        assert_eq!(actor, "agm-workflow");
    }
    Ok(())
}

#[test]
fn cancelling_docs_retires_only_a_confirmed_opencode_stage() -> Result<()> {
    for app in ["opencode", "codex"] {
        let mut f = GateFixture::new("fast", "opencode")?;
        let mut row = f.row()?;
        row.review_tpl = None;
        row.docs_tpl = Some("docs".into());
        assert!(f.store.cas_task_run(&row, "working")?);
        f.pass_gate()?;
        let row = f.row()?;
        assert_eq!(row.state, "docs_updating");
        assert_eq!(row.stage_terminal.as_deref(), Some("t2"));
        let before = f.store.terminal("t2")?.unwrap();
        assert_eq!(before.app.as_deref(), Some("opencode"));
        f.hc.terminals.borrow_mut()[1]["status"]["app"] = json!(app);

        let cancelled = cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
        assert_eq!(cancelled.state, "cancelled");
        let calls = f.hc.calls.borrow();
        assert!(calls.iter().any(|c| c == "kill t1"));
        assert_eq!(calls.iter().any(|c| c == "kill t2"), app == "opencode");
        let after = f.store.terminal("t2")?.unwrap();
        if app == "opencode" {
            assert_eq!(after.state, "finished");
        } else {
            assert_eq!(after, before);
            assert!(action_kinds(&f.store).contains(&"retire_skipped".into()));
        }
    }
    Ok(())
}

#[test]
fn resubmit_refuses_cancelled_run_with_live_worker() -> Result<()> {
    let f = GateFixture::new("fast", "codex")?;
    assert_cancelled_resubmit_refused(&f, "t1")
}

#[test]
fn resubmit_refuses_cancelled_run_with_live_stage() -> Result<()> {
    for role in ["reviewer", "docs"] {
        let mut f = GateFixture::new("fast", "opencode")?;
        if role == "docs" {
            let mut row = f.row()?;
            row.review_tpl = None;
            row.docs_tpl = Some("docs".into());
            assert!(f.store.cas_task_run(&row, "working")?);
        }
        f.pass_gate()?;
        assert_eq!(f.row()?.stage_terminal.as_deref(), Some("t2"));
        f.hc.terminals.borrow_mut()[1]["status"]["app"] = json!("claude-code");
        assert_cancelled_resubmit_refused(&f, "t2")?;
    }
    Ok(())
}

#[test]
fn resubmit_refuses_live_worker_with_retirement_disabled() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.cfg.workflow.retire_workers = false;
    assert_cancelled_resubmit_refused(&f, "t1")
}

fn assert_cancelled_resubmit_refused(f: &GateFixture, address: &str) -> Result<()> {
    let cancelled = cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    assert_eq!(cancelled.state, "cancelled");
    let terminal = f.store.terminal(address)?.unwrap();
    assert_eq!(terminal.state, "live");
    let actions = action_kinds(&f.store);
    let calls = f.hc.calls.borrow().clone();
    let err = queued(&f.store, &f.cfg, &f.git, f._root.path(), "abc").unwrap_err();
    assert_eq!(
        err.to_string(),
        format!("abc still has live terminal {address}; stop it or wait before resubmitting")
    );
    assert_eq!(f.row()?, cancelled);
    assert_eq!(f.store.terminal(address)?, Some(terminal));
    assert_eq!(action_kinds(&f.store), actions);
    assert_eq!(*f.hc.calls.borrow(), calls);
    Ok(())
}

#[test]
fn resubmit_accepts_finished_worker_and_carries_spawn_sequence() -> Result<()> {
    let f = GateFixture::new("fast", "codex")?;
    let cancelled = cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    f.store.finish_terminal("t1", None, f.now)?;

    let row = queued(&f.store, &f.cfg, &f.git, f._root.path(), "abc")?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.spawn_seq, cancelled.spawn_seq);
    assert_eq!(row.terminal, None);
    Ok(())
}

#[test]
fn resubmit_accepts_terminal_confirmed_missing_by_hc() -> Result<()> {
    let f = GateFixture::new("fast", "codex")?;
    let cancelled = cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    assert_eq!(f.store.terminal("t1")?.unwrap().state, "live");
    f.hc.terminals.borrow_mut().clear();

    let row = submit_with_hc(
        &f.store,
        &f.cfg,
        Some(&f.hc),
        &f.git,
        &request(f._root.path()),
        &USER,
        "ceo",
        f.now + 1,
    )?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.spawn_seq, cancelled.spawn_seq);
    Ok(())
}

#[test]
fn resubmitting_spawns_a_new_name_without_adopting_old_terminal() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    assert_eq!(f.hc.runs.borrow()[0].name.as_deref(), Some("wf-abc-w1"));
    cancel(&f.store, &f.cfg, &f.hc, "abc", "ceo", f.now)?;
    // The fake still lists the old terminal, even after a successful retirement.
    let row = queued(&f.store, &f.cfg, &f.git, f._root.path(), "abc")?;
    assert_eq!(row.spawn_seq, 1);
    f.tick()?;
    assert_eq!(f.hc.runs.borrow()[1].name.as_deref(), Some("wf-abc-w2"));
    assert_eq!(f.row()?.terminal.as_deref(), Some("t2"));
    Ok(())
}

#[test]
fn review_fail_with_finished_worker_queues_verdict() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    f.store.finish_terminal("t1", None, f.now)?;
    stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix review issue")?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "queued");
    assert_eq!(row.brief_extra.as_deref(), Some("fix review issue"));
    assert!(
        !f.hc
            .calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("send t1 "))
    );
    Ok(())
}

#[test]
fn queued_review_feedback_reaches_live_worker_once_after_restart() -> Result<()> {
    let mut f = queued_review_feedback()?;
    let before = f.row()?;
    let seen = f.store.max_message_id()?;

    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "working");
    assert_eq!(row.terminal, before.terminal);
    assert_eq!(row.spawn_seq, before.spawn_seq);
    assert_eq!(row.review_rounds, before.review_rounds);
    assert_eq!(row.brief_extra, None);
    assert_eq!(row.msg_seen_id, seen);

    f.tick()?;
    let calls = f.hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send t1 "));
    let feedback = f.store.messages(1)?.pop().unwrap();
    assert_eq!(feedback.id, seen + 1);
    assert_eq!(feedback.kind, "FAIL");
    assert_eq!(feedback.text, "fix review issue");
    assert_eq!(feedback.status, "sent");
    Ok(())
}

#[test]
fn queued_review_feedback_survives_an_earlier_reviewer_pause() -> Result<()> {
    let mut f = queued_review_feedback()?;
    let mut row = f.row()?;
    // Resuming a paused reviewer leaves its last_error on the run.
    row.last_error = Some("reviewer asked: confirm the scope".into());
    assert!(f.store.cas_task_run(&row, "queued")?);

    f.tick()?;
    assert_eq!(f.row()?.terminal.as_deref(), Some("t1"));
    assert_eq!(f.row()?.brief_extra, None);
    let calls = f.hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send t1 "));
    Ok(())
}

#[test]
fn queued_review_verdict_accepts_english_fail() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    let verdict_id = stage_message(&f.store, "t2", "FAIL", "fix review issue")?;
    let mut row = f.row()?;
    row.state = "queued".into();
    row.review_rounds = 1;
    row.brief_extra = Some("fix review issue".into());
    row.msg_seen_id = verdict_id;
    // A previous reviewer pause forces the queued verdict check to read the message.
    row.last_error = Some("reviewer asked: confirm the scope".into());
    assert!(f.store.cas_task_run(&row, "reviewing")?);
    f.store.finish_terminal("t2", None, f.now)?;
    f.hc.terminals.borrow_mut()[1]["state"] = json!("finished");
    f.hc.calls.borrow_mut().clear();
    f.engine = engine();

    f.tick()?;
    assert_eq!(f.row()?.terminal.as_deref(), Some("t1"));
    assert_eq!(f.row()?.brief_extra, None);
    let calls = f.hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send t1 "));
    Ok(())
}

#[test]
fn queued_review_feedback_pauses_if_old_worker_is_unverified() -> Result<()> {
    for reason in ["get failed for t1", "reported app codex"] {
        let mut f = queued_review_feedback()?;
        if reason == "get failed for t1" {
            f.hc.fail_get.set(true);
        } else {
            f.hc.terminals.borrow_mut()[0]["status"]["app"] = json!("codex");
        }
        let inbox_before = f.store.inbox(true)?.len();
        f.tick()?;
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "needs_attention", "{reason}");
        assert_eq!(row.paused_from.as_deref(), Some("queued"));
        assert_eq!(row.terminal.as_deref(), Some("t1"));
        assert_eq!(row.brief_extra.as_deref(), Some("fix review issue"));
        let error = row.last_error.as_deref().unwrap();
        assert!(error.starts_with("old worker t1 unverified: "), "{error}");
        assert!(error.contains(reason), "{error}");
        let inbox = f.store.inbox(true)?;
        assert_eq!(inbox.len(), inbox_before + 1);
        assert!(inbox.iter().any(|item| item.text.contains(error)));
        assert_eq!(f.hc.runs.borrow().len(), 2);
        assert!(f.hc.calls.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn stored_finished_worker_is_not_trusted_when_herdr_reports_a_live_terminal() -> Result<()> {
    // herdr can reuse an address: the store says t1 finished but t1 now hosts a live Codex.
    let mut f = queued_review_feedback()?;
    f.store.finish_terminal("t1", None, f.now)?;
    f.hc.terminals.borrow_mut()[0]["status"]["app"] = json!("codex");
    f.tick()?;
    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "needs_attention");
    assert!(
        row.last_error
            .as_deref()
            .unwrap()
            .starts_with("old worker t1 unverified: ")
    );
    assert_eq!(f.hc.runs.borrow().len(), 2);
    assert!(f.hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn queued_review_feedback_briefs_replacement_if_worker_is_confirmed_gone() -> Result<()> {
    for state in [None, Some("finished"), Some("removed")] {
        let mut f = queued_review_feedback()?;
        f.cfg.policy.max_workers = 1;
        if let Some(state) = state {
            f.hc.terminals.borrow_mut()[0]["state"] = json!(state);
        } else {
            // Store and herdr agree; a store-only `finished` is not enough (address reuse).
            f.store.finish_terminal("t1", None, f.now)?;
            f.hc.terminals.borrow_mut()[0]["state"] = json!("finished");
        }
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "working");
        assert_ne!(row.terminal.as_deref(), Some("t1"));
        assert_eq!(row.brief_extra, None);
        let runs = f.hc.runs.borrow();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[2].name.as_deref(), Some("wf-abc-w3"));
        assert!(runs[2].argv[1].contains("fix review issue"));
        assert!(
            f.hc.calls
                .borrow()
                .iter()
                .all(|call| { !call.starts_with("send t1 ") && call != "kill t1" })
        );
    }
    Ok(())
}

#[test]
fn queued_review_feedback_briefs_replacement_if_send_fails() -> Result<()> {
    let mut f = queued_review_feedback()?;
    f.hc.fail_send = true;

    f.tick()?;
    let calls = f.hc.calls.borrow();
    assert!(calls[0].starts_with("send t1 "));
    assert_eq!(calls[1], "kill t1");
    let runs = f.hc.runs.borrow();
    assert_eq!(runs.len(), 3);
    assert!(runs[2].argv[1].contains("fix review issue"));
    Ok(())
}

fn queued_review_feedback() -> Result<GateFixture> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    let verdict_id = stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix review issue")?;
    let mut row = f.row()?;
    row.state = "queued".into();
    row.review_rounds = 1;
    row.brief_extra = Some("fix review issue".into());
    row.msg_seen_id = verdict_id;
    assert!(f.store.cas_task_run(&row, "reviewing")?);
    f.store.finish_terminal("t2", None, f.now)?;
    f.hc.terminals.borrow_mut()[1]["state"] = json!("finished");
    f.hc.calls.borrow_mut().clear();
    f.engine = engine();
    Ok(f)
}

#[test]
fn review_feedback_is_dropped_when_cancel_wins_after_review_transition() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    f.pass_gate()?;
    let seen = stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix review issue")?;
    f.hc.calls.borrow_mut().clear();
    // Simulate cancellation after the review CAS, while it retires the reviewer.
    f.store.conn().execute_batch(
        "CREATE TRIGGER cancel_before_feedback AFTER UPDATE OF state ON terminals
         WHEN NEW.address = 't2' AND NEW.state = 'finished'
         BEGIN
           UPDATE task_runs SET state = 'cancelled' WHERE task_id = 'abc' AND state = 'queued';
         END;",
    )?;

    f.tick()?;
    let row = f.row()?;
    assert_eq!(row.state, "cancelled");
    assert_eq!(row.review_rounds, 1);
    let calls = f.hc.calls.borrow();
    assert!(
        calls.iter().all(|call| !call.starts_with("send ")),
        "feedback reached hc: {calls:?}"
    );
    assert_eq!(f.store.max_message_id()?, seen, "feedback was recorded");
    Ok(())
}

#[test]
fn review_fail_with_undelivered_feedback_queues_verdict() -> Result<()> {
    for fail_message_insert in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.pass_gate()?;
        stage_message(&f.store, "t2", "CHƯA ĐẠT", "fix review issue")?;
        if fail_message_insert {
            f.store.conn().execute_batch(
                "CREATE TRIGGER fail_feedback BEFORE INSERT ON messages
                 WHEN NEW.to_t = 't1'
                 BEGIN SELECT RAISE(ABORT, 'test feedback error'); END;",
            )?;
        } else {
            f.hc.fail_send = true;
        }
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "queued");
        assert_eq!(row.brief_extra.as_deref(), Some("fix review issue"));
    }
    Ok(())
}

#[test]
fn gate_without_reviewer_goes_to_docs_or_ready() -> Result<()> {
    for with_docs in [false, true] {
        let mut f = GateFixture::new("fast", "opencode")?;
        let mut row = f.row()?;
        row.review_tpl = None;
        row.docs_tpl = with_docs.then(|| "docs".into());
        assert!(f.store.cas_task_run(&row, "working")?);
        f.pass_gate()?;
        if with_docs {
            assert_eq!(f.row()?.state, "docs_updating");
            f.store.finish_terminal("t2", None, f.now)?;
            f.tick()?;
        }
        assert_eq!(f.row()?.state, "ready");
    }
    Ok(())
}

#[test]
fn reviewer_and_docs_can_pause_and_time_out() -> Result<()> {
    for stage in ["reviewing", "docs_updating"] {
        let mut f = GateFixture::new("fast", "opencode")?;
        f.cfg.workflow.stage_timeout_min = 1;
        if stage == "docs_updating" {
            let mut row = f.row()?;
            row.review_tpl = None;
            row.docs_tpl = Some("docs".into());
            assert!(f.store.cas_task_run(&row, "working")?);
        }
        f.pass_gate()?;
        assert_eq!(f.row()?.state, stage);
        report(&f.store, "t2", "CHẶN")?;
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "paused");
        assert_eq!(row.paused_from.as_deref(), Some(stage));
        resume(&f.store, "abc", "ceo", false, f.now)?;
        f.now += 61_000;
        f.tick()?;
        let row = f.row()?;
        assert_eq!(row.state, "needs_attention");
        assert_eq!(row.paused_from.as_deref(), Some(stage));
        assert!(!f.hc.calls.borrow().iter().any(|c| c.starts_with("kill ")));
    }
    Ok(())
}

#[test]
fn daemon_loop_ticks_workflow_after_rotation() {
    let src = include_str!("../src/ops.rs");
    let rotation = src.find("rotation::tick(").expect("rotation tick");
    let workflow = src.find("workflow.tick(").expect("workflow tick");
    assert!(rotation < workflow);
    assert!(src.contains("ShellGate"));
}

#[test]
fn workflow_source_has_no_direct_kill() {
    for source in [
        include_str!("../src/workflow/mod.rs"),
        include_str!("../src/workflow/engine.rs"),
        include_str!("../src/workflow/gate.rs"),
        include_str!("../src/workflow/meta.rs"),
    ] {
        for forbidden in [
            "hc.kill(",
            "hc.interrupt(",
            "actions::interrupt",
            "Caller::User",
        ] {
            assert!(!source.contains(forbidden), "{forbidden}");
        }
    }
}

#[test]
fn workflow_waits_once_per_run_and_retries_after_health_recovers() -> Result<()> {
    for initial_state in ["queued", "spawning"] {
        let root = tempfile::tempdir()?;
        let store = Store::open_in_memory()?;
        let cfg = Config::builtin();
        let git = WfGit::default();
        let hc = WfHc::default();
        hc.health
            .borrow_mut()
            .busy
            .push("disk C: 3 GB free < 5 GB".into());
        let mut row = queued(&store, &cfg, &git, root.path(), "abc")?;
        if initial_state == "spawning" {
            row.state = initial_state.into();
            row.spawn_name = Some("wf-abc-w01".into());
            row.spawn_role = Some("worker".into());
            row.spawn_seq = 1;
            assert!(store.cas_task_run(&row, "queued")?);
        }
        for now in [10, 11] {
            // The action history also deduplicates waits after a daemon restart.
            engine().tick(&store, &cfg, &hc, &git, now)?;
            let current = store.task_run("abc")?.unwrap();
            assert_eq!(current.state, initial_state);
            assert_eq!(current.tier, row.tier);
            assert_eq!(current.spawn_seq, row.spawn_seq);
            assert_eq!(current.tier_failures, 0);
            assert!(hc.calls.borrow().is_empty());
        }
        let count: i64 = store.conn().query_row(
            "SELECT COUNT(*) FROM actions WHERE kind = 'resource_wait' AND target = 'abc'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 1);
        hc.health.borrow_mut().busy.clear();
        engine().tick(&store, &cfg, &hc, &git, 12)?;
        assert_eq!(store.task_run("abc")?.unwrap().state, "working");
        assert_eq!(hc.runs.borrow().len(), 1);
    }
    Ok(())
}

#[test]
fn queued_run_waits_while_provider_blocked() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = common::provider_block_config();
    let git = WfGit::default();
    let hc = WfHc {
        fail_ls: true,
        ..Default::default()
    };
    let mut row = queued(&store, &cfg, &git, root.path(), "abc")?;
    row.tier = "mid".into();
    assert!(store.cas_task_run(&row, "queued")?);
    common::seed_provider_block(&store, 10)?;

    for now in [10, 11] {
        engine().tick(&store, &cfg, &hc, &git, now)?;
        let row = store.task_run("abc")?.unwrap();
        assert_eq!(row.state, "spawning");
        assert!(row.last_error.unwrap().contains(common::PROVIDER_SCOPE));
        assert!(hc.runs.borrow().is_empty());
        assert_eq!(
            action_kinds(&store)
                .iter()
                .filter(|kind| *kind == "workflow_wait")
                .count(),
            1
        );
        assert!(store.inbox(true)?.is_empty());
    }
    Ok(())
}

#[test]
fn spawning_provider_wait_past_deadline_needs_attention() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (store, cfg, git) = provider_deadline_workflow(root.path())?;
    let hc = WfHc::default();
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    engine.tick(&store, &cfg, &hc, &git, 60_011)?;

    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("spawning"));
    assert!(
        row.last_error
            .unwrap()
            .starts_with("provider blocked for more than 1 min: ")
    );
    assert_eq!(row.provider_wait_ms, None);
    let inbox = store.inbox(true)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].kind.as_deref(), Some("needs_attention"));
    let calls = hc.calls.borrow();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("send manager [ERROR] [ID abc] "));
    assert!(calls[0].ends_with(&inbox[0].text));
    assert!(hc.runs.borrow().is_empty());
    Ok(())
}

#[test]
fn spawning_provider_wait_at_deadline_keeps_waiting() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (store, cfg, git) = provider_deadline_workflow(root.path())?;
    let hc = WfHc::default();
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    engine.tick(&store, &cfg, &hc, &git, 60_010)?;

    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "spawning");
    assert_eq!(row.provider_wait_ms, Some(10));
    assert_eq!(
        action_kinds(&store)
            .iter()
            .filter(|kind| *kind == "workflow_wait")
            .count(),
        1
    );
    assert!(store.inbox(true)?.is_empty());
    assert!(hc.calls.borrow().is_empty());
    Ok(())
}

#[test]
fn resume_after_provider_deadline_waits_again() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (store, cfg, git) = provider_deadline_workflow(root.path())?;
    let hc = WfHc::default();
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    engine.tick(&store, &cfg, &hc, &git, 60_011)?;
    let row = resume(&store, "abc", "user", false, 60_012)?;
    assert_eq!(row.state, "spawning");
    assert_eq!(row.provider_wait_ms, None);

    engine.tick(&store, &cfg, &hc, &git, 60_013)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "spawning");
    assert_eq!(row.provider_wait_ms, Some(60_013));
    assert!(hc.runs.borrow().is_empty());
    Ok(())
}

fn provider_deadline_workflow(root: &Path) -> Result<(Store, Config, WfGit)> {
    let store = Store::open_in_memory()?;
    let mut cfg = common::provider_block_config();
    cfg.policy.provider_wait_max_min = 1;
    let git = WfGit::default();
    task_file(root, "tier: mid\n");
    let mut row = queued(&store, &cfg, &git, root, "abc")?;
    row.manager = Some("manager".into());
    spawning(&store, row, "worker", "wf-abc-w1")?;
    common::seed_provider_block(&store, 10)?;
    Ok((store, cfg, git))
}

#[test]
fn stale_quota_wait_logs_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let mut cfg = common::provider_block_config();
    cfg.policy.block_on_stale_quota = true;
    cfg.policy.quota_stale_min = 2;
    let git = WfGit::default();
    let hc = WfHc::default();
    task_file(root.path(), "tier: mid\n");
    let row = queued(&store, &cfg, &git, root.path(), "abc")?;
    spawning(&store, row, "worker", "wf-abc-w1")?;
    common::seed_provider_block(&store, 60_000)?;
    common::insert_provider_quota(&store, 60_001, 10.0)?;

    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 240_000)?;
    let first = store.task_run("abc")?.unwrap();
    assert_eq!(first.state, "spawning");
    let reason = first.last_error.expect("stale quota must record a wait");
    assert!(reason.contains("stale or missing"), "{reason}");

    engine.tick(&store, &cfg, &hc, &git, 300_000)?;
    let second = store.task_run("abc")?.unwrap();
    assert_eq!(second.state, "spawning");
    assert_eq!(second.last_error.as_deref(), Some(reason.as_str()));
    assert!(hc.runs.borrow().is_empty());
    assert_eq!(
        action_kinds(&store)
            .iter()
            .filter(|kind| *kind == "workflow_wait")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn run_spawns_after_block_lifts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let cfg = common::provider_block_config();
    let git = WfGit::default();
    let hc = WfHc::default();
    task_file(root.path(), "tier: mid\n");
    queued(&store, &cfg, &git, root.path(), "abc")?;
    common::seed_provider_block(&store, 10)?;
    let mut engine = engine();
    engine.tick(&store, &cfg, &hc, &git, 10)?;
    assert_eq!(store.task_run("abc")?.unwrap().state, "spawning");
    assert!(hc.runs.borrow().is_empty());

    common::insert_provider_quota(&store, 11, 10.0)?;
    hc.health.borrow_mut().busy.push("disk full".into());
    engine.tick(&store, &cfg, &hc, &git, 11)?;
    assert_eq!(store.task_run("abc")?.unwrap().state, "spawning");
    assert!(hc.runs.borrow().is_empty());
    assert!(
        action_kinds(&store)
            .iter()
            .any(|kind| kind == "resource_wait")
    );

    hc.health.borrow_mut().busy.clear();
    engine.tick(&store, &cfg, &hc, &git, 12)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(hc.runs.borrow().len(), 1);
    assert_eq!(row.state, "working");
    assert_eq!(row.last_error, None);
    Ok(())
}

#[test]
fn reviewer_spawn_also_waits() -> Result<()> {
    let mut f = GateFixture::new("fast", "opencode")?;
    let cfg = common::provider_block_config();
    f.cfg
        .templates
        .insert("reviewer".into(), cfg.templates["worker-mid"].clone());
    common::seed_provider_block(&f.store, f.now)?;

    f.pass_gate()?;
    let row = f.row()?;
    assert_eq!(row.state, "spawning");
    assert_eq!(row.spawn_role.as_deref(), Some("reviewer"));
    assert!(row.last_error.unwrap().contains(common::PROVIDER_SCOPE));
    assert_eq!(f.hc.runs.borrow().len(), 1);
    assert!(
        action_kinds(&f.store)
            .iter()
            .any(|kind| kind == "workflow_wait")
    );
    Ok(())
}

#[test]
fn provider_block_detected_by_spawn_precheck_also_waits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Rc::new(Store::open_in_memory()?);
    let cfg = common::provider_block_config();
    let git = WfGit::default();
    let quota_store = Rc::clone(&store);
    let hc = WfHc {
        on_ls: Some(Box::new(move || {
            common::seed_provider_block(&quota_store, 10)
        })),
        ..Default::default()
    };
    task_file(root.path(), "tier: mid\n");
    queued(&store, &cfg, &git, root.path(), "abc")?;

    engine().tick(&store, &cfg, &hc, &git, 10)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "spawning");
    assert_eq!(row.provider_wait_ms, Some(10));
    assert!(row.last_error.unwrap().contains(common::PROVIDER_SCOPE));
    assert!(hc.runs.borrow().is_empty());
    assert!(
        action_kinds(&store)
            .iter()
            .any(|kind| kind == "workflow_wait")
    );
    Ok(())
}

#[test]
fn provider_block_detected_by_spawn_precheck_past_deadline_needs_attention() -> Result<()> {
    let store = provider_wait_during_spawn_precheck(60_011)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.paused_from.as_deref(), Some("spawning"));
    assert_eq!(row.provider_wait_ms, None);
    assert!(
        row.last_error
            .unwrap()
            .starts_with("provider blocked for more than 1 min: ")
    );
    Ok(())
}

#[test]
fn provider_block_detected_by_spawn_precheck_at_deadline_keeps_waiting() -> Result<()> {
    let store = provider_wait_during_spawn_precheck(60_010)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "spawning");
    assert_eq!(row.provider_wait_ms, Some(10));
    assert!(store.inbox(true)?.is_empty());
    Ok(())
}

fn provider_wait_during_spawn_precheck(now: i64) -> Result<Rc<Store>> {
    let root = tempfile::tempdir()?;
    let (store, cfg, git) = provider_deadline_workflow(root.path())?;
    let mut engine = engine();
    engine.tick(&store, &cfg, &WfHc::default(), &git, 10)?;
    assert_eq!(store.task_run("abc")?.unwrap().provider_wait_ms, Some(10));
    common::insert_provider_quota(&store, 11, 10.0)?;
    assert!(agmag::policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", now)?.is_none());

    let store = Rc::new(store);
    let quota_store = Rc::clone(&store);
    let hc = WfHc {
        on_ls: Some(Box::new(move || {
            common::insert_provider_quota(&quota_store, now, 97.0)
        })),
        ..Default::default()
    };
    engine.tick(&store, &cfg, &hc, &git, now)?;
    assert!(agmag::policy::spawn_blocked_by_provider(&store, &cfg, "worker-mid", now)?.is_some());
    assert!(hc.runs.borrow().is_empty());
    Ok(store)
}
