use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use agmag::config::Config;
use agmag::gate_cmd::{GateRunReport, GateRunReq, run_gate};
use agmag::git::{Git, GitCli};
use agmag::store::Store;
use agmag::workflow::gate::{GateExec, GateJob, GateOutcome};
use agmag::workflow::meta::GateShell;
use agmag::workflow::receipt::config_hash;

const ENTRY: &str = "repo/lane";
const NOW: i64 = 123;

fn git(dir: &str, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn commit(dir: &str, path: &str, text: &str, subject: &str) {
    fs::write(Path::new(dir).join(path), text).unwrap();
    git(dir, &["add", "--", path]);
    git(dir, &["commit", "-qm", subject]);
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: Store,
    cfg: Config,
    req: GateRunReq,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().to_str().unwrap().to_owned();
        git(&worktree, &["init", "-q"]);
        git(&worktree, &["config", "user.name", "Gate Test"]);
        git(&worktree, &["config", "user.email", "gate@example.invalid"]);
        commit(&worktree, "a.ts", "const x = 1;\n", "init");
        Self {
            _dir: dir,
            store: Store::open_in_memory().unwrap(),
            cfg: Config::builtin(),
            req: GateRunReq {
                caller_terminal: None,
                base: GitCli.head(&worktree).unwrap(),
                worktree,
                gates: "git --version".into(),
                shell: None,
                entry: Some(ENTRY.into()),
                task: None,
            },
        }
    }

    fn run(&self, exec: &StubGate) -> anyhow::Result<GateRunReport> {
        run_gate(&self.store, &self.cfg, &GitCli, exec, &self.req, NOW)
    }
}

struct StubGate {
    ok: bool,
    calls: Cell<usize>,
    job: RefCell<Option<GateJob>>,
    during_gate: Option<fn(&GateJob)>,
}

impl StubGate {
    fn new(ok: bool) -> Self {
        Self {
            ok,
            calls: Cell::new(0),
            job: RefCell::new(None),
            during_gate: None,
        }
    }
}

impl GateExec for StubGate {
    fn start(&self, job: GateJob) -> Receiver<GateOutcome> {
        self.calls.set(self.calls.get() + 1);
        if let Some(during_gate) = self.during_gate {
            during_gate(&job);
        }
        self.job.replace(Some(job));
        let (tx, rx) = mpsc::channel();
        tx.send(GateOutcome {
            ok: self.ok,
            output: "gate output".into(),
        })
        .unwrap();
        rx
    }
}

#[test]
fn passing_gate_saves_receipt_for_head() {
    let mut f = Fixture::new();
    f.req.task = Some("T2".into());
    commit(&f.req.worktree, "a.ts", "const x = 2;\n", "change");
    let head = GitCli.head(&f.req.worktree).unwrap();
    let report = f.run(&StubGate::new(true)).unwrap();
    assert!(report.ok && report.guard_ok && report.receipt_saved);
    assert_eq!(report.head_sha, head);
    assert_eq!(report.base_sha, f.req.base);
    assert_eq!(report.entry.as_deref(), Some(ENTRY));
    assert_eq!(report.output, "gate output");

    let receipt = f.store.lane_receipt(ENTRY).unwrap().unwrap();
    assert_eq!(receipt.head_sha, head);
    assert_eq!(receipt.base_sha, f.req.base);
    assert_eq!(receipt.task_id.as_deref(), Some("T2"));
    assert_eq!(receipt.worktree, f.req.worktree);
    assert_eq!(receipt.gate_cmd, f.req.gates);
    assert_eq!(receipt.config_hash, "cbf29ce484222325");
    assert!(receipt.guard_ok);
    assert_eq!(receipt.gate_exit, 0);
    assert_eq!(receipt.finished_ms, NOW);
    let (actor, detail): (String, String) = f
        .store
        .conn()
        .query_row(
            "SELECT actor, detail FROM actions WHERE kind = 'lane_gate' AND ok = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(actor, "user");
    assert_eq!(detail, format!("entry={ENTRY} head={head} ok=true"));
}

#[test]
fn failing_gate_saves_failing_receipt() {
    let f = Fixture::new();
    assert!(f.run(&StubGate::new(true)).unwrap().ok);
    let report = f.run(&StubGate::new(false)).unwrap();
    assert!(!report.ok);
    assert!(report.guard_ok && report.receipt_saved);
    assert_eq!(report.gate_exit, 1);
    assert_eq!(f.store.lane_receipt(ENTRY).unwrap().unwrap().gate_exit, 1);
}

#[test]
fn dirty_worktree_is_refused_without_gate_or_receipt() {
    let f = Fixture::new();
    fs::write(Path::new(&f.req.worktree).join("untracked"), "dirty").unwrap();
    let gate = StubGate::new(true);
    let err = f.run(&gate).err().unwrap();
    assert!(err.to_string().contains("worktree is dirty"), "{err:#}");
    assert_eq!(gate.calls.get(), 0);
    assert!(f.store.lane_receipt(ENTRY).unwrap().is_none());
}

fn add_lint_suppression(dir: &str) {
    commit(
        dir,
        "a.ts",
        "// eslint-disable-next-line\nconst x = 1;\n",
        "suppress lint",
    );
}

#[test]
fn lint_bypass_in_diff_blocks_before_gate() {
    let f = Fixture::new();
    add_lint_suppression(&f.req.worktree);
    let gate = StubGate::new(true);
    let report = f.run(&gate).unwrap();
    assert!(!report.ok && !report.guard_ok);
    assert_eq!(report.gate_exit, 1);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.contains("eslint-disable"))
    );
    assert_eq!(gate.calls.get(), 0);
    let receipt = f.store.lane_receipt(ENTRY).unwrap().unwrap();
    assert!(!receipt.guard_ok);
    assert_eq!(receipt.gate_exit, 1);
}

#[test]
fn lint_bypass_before_base_is_ignored() {
    let mut f = Fixture::new();
    add_lint_suppression(&f.req.worktree);
    f.req.base = GitCli.head(&f.req.worktree).unwrap();
    commit(&f.req.worktree, "b.ts", "const y = 1;\n", "change");
    assert!(f.run(&StubGate::new(true)).unwrap().ok);
}

#[test]
fn lint_config_change_is_checked_against_committed_base() {
    let mut f = Fixture::new();
    commit(
        &f.req.worktree,
        "Cargo.toml",
        "[lints.rust]\nunsafe_code = 'forbid'\n",
        "add lint rules",
    );
    f.req.base = GitCli.head(&f.req.worktree).unwrap();
    commit(
        &f.req.worktree,
        "Cargo.toml",
        "[lints.rust]\nunsafe_code = 'forbid' # comment\n",
        "comment only",
    );
    let gate = StubGate::new(true);
    assert!(f.run(&gate).unwrap().ok);
    commit(
        &f.req.worktree,
        "Cargo.toml",
        "[lints.rust]\nunsafe_code = 'allow'\n",
        "weaken lint rules",
    );
    let report = f.run(&gate).unwrap();
    assert!(!report.ok && !report.guard_ok);
    assert!(report.violations.iter().any(|v| v.contains("Cargo.toml")));
    assert_eq!(gate.calls.get(), 1);
}

#[test]
fn python_typechecker_config_edits_and_deletions_are_blocked() {
    for (path, before, after) in [
        (
            ".mypy.ini",
            "[mypy]\nstrict = True\n",
            "[mypy]\nstrict = False\n",
        ),
        (
            "pyrightconfig.json",
            "{\"typeCheckingMode\":\"strict\"}\n",
            "{\"typeCheckingMode\":\"off\"}\n",
        ),
    ] {
        let mut f = Fixture::new();
        let wt = &f.req.worktree;
        let gate = StubGate::new(true);
        commit(wt, path, before, "add typechecker config");
        f.req.base = GitCli.head(wt).unwrap();

        commit(wt, path, after, "edit typechecker config");
        let edit = f.run(&gate).unwrap();
        assert_eq!(edit.violations, [format!("{path}: lint/CI config changed")]);
        assert_eq!(
            f.store.lane_receipt(ENTRY).unwrap().unwrap().config_hash,
            config_hash([(path, after)])
        );
        f.req.base = GitCli.head(wt).unwrap();

        git(wt, &["rm", "--", path]);
        git(wt, &["commit", "-qm", "delete typechecker config"]);
        let delete = f.run(&gate).unwrap();
        assert_eq!(
            delete.violations,
            [format!("{path}: lint/CI config changed")]
        );
        assert_eq!(
            f.store.lane_receipt(ENTRY).unwrap().unwrap().config_hash,
            "cbf29ce484222325"
        );
        assert_eq!(gate.calls.get(), 0);
    }
}

#[test]
fn python_typechecker_config_backups_are_unprotected() {
    let mut f = Fixture::new();
    for path in [".mypy.ini.bak", "pyrightconfig.json.bak"] {
        commit(&f.req.worktree, path, "old backup\n", "add backup");
    }
    f.req.base = GitCli.head(&f.req.worktree).unwrap();
    for path in [".mypy.ini.bak", "pyrightconfig.json.bak"] {
        commit(&f.req.worktree, path, "new backup\n", "update backup");
    }
    let report = f.run(&StubGate::new(true)).unwrap();
    assert!(report.ok && report.violations.is_empty());
    assert_eq!(
        f.store.lane_receipt(ENTRY).unwrap().unwrap().config_hash,
        "cbf29ce484222325"
    );
}

#[test]
fn commit_prefix_guard_uses_task_when_provided() {
    let mut f = Fixture::new();
    f.cfg.workflow.require_commit_prefix = true;
    commit(&f.req.worktree, "a.ts", "const x = 2;\n", "T2: change");
    f.req.task = Some("T2".into());
    let gate = StubGate::new(true);
    assert!(f.run(&gate).unwrap().ok);
    f.req.task = Some("T3".into());
    let report = f.run(&gate).unwrap();
    assert!(!report.ok && !report.guard_ok);
    assert!(report.violations.iter().any(|v| v.contains("'T3:'")));
    assert_eq!(gate.calls.get(), 1);
    f.req.task = None;
    assert!(f.run(&gate).unwrap().ok);
}

#[test]
fn disabled_guard_does_not_claim_it_passed() {
    let mut f = Fixture::new();
    f.cfg.workflow.block_lint_bypass = false;
    add_lint_suppression(&f.req.worktree);
    let report = f.run(&StubGate::new(true)).unwrap();
    assert!(report.ok && !report.guard_ok);
    assert!(!f.store.lane_receipt(ENTRY).unwrap().unwrap().guard_ok);
}

#[test]
fn head_moved_during_gate_is_not_a_pass() {
    let f = Fixture::new();
    let gate = StubGate {
        during_gate: Some(|job| commit(&job.cwd, "a.ts", "const x = 2;\n", "change")),
        ..StubGate::new(true)
    };
    let report = f.run(&gate).unwrap();
    assert!(!report.ok);
    assert_eq!(report.gate_exit, 1);
    assert_eq!(report.head_sha, f.req.base);
    assert!(
        report
            .output
            .contains("HEAD moved or worktree dirty during gate")
    );
    assert!(report.output.contains("gate output"));
    let receipt = f.store.lane_receipt(ENTRY).unwrap().unwrap();
    assert_eq!(receipt.head_sha, f.req.base);
    assert_eq!(receipt.gate_exit, 1);
}

#[test]
fn gate_that_dirties_worktree_replaces_passing_receipt() {
    let f = Fixture::new();
    assert!(f.run(&StubGate::new(true)).unwrap().ok);
    let gate = StubGate {
        during_gate: Some(|job| fs::write(Path::new(&job.cwd).join("a.ts"), "dirty").unwrap()),
        ..StubGate::new(true)
    };
    let report = f.run(&gate).unwrap();
    assert!(!report.ok);
    assert_eq!(report.gate_exit, 1);
    assert!(
        report
            .output
            .contains("HEAD moved or worktree dirty during gate")
    );
    assert_eq!(f.store.lane_receipt(ENTRY).unwrap().unwrap().gate_exit, 1);
}

#[test]
fn no_entry_runs_guard_and_gate_but_saves_nothing() {
    let mut f = Fixture::new();
    f.req.entry = None;
    let gate = StubGate::new(true);
    add_lint_suppression(&f.req.worktree);
    assert!(!f.run(&gate).unwrap().ok);
    assert_eq!(gate.calls.get(), 0);
    f.req.base = "HEAD".into();
    let report = f.run(&gate).unwrap();
    assert!(report.ok && report.guard_ok && !report.receipt_saved);
    assert_eq!(gate.calls.get(), 1);
    let rows: i64 = f
        .store
        .conn()
        .query_row("SELECT count(*) FROM lane_receipts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn gate_job_uses_shell_precedence_and_configured_timeout() {
    let mut f = Fixture::new();
    f.cfg.workflow.gate_timeout_min = 2;
    let gate = StubGate::new(true);
    for (cli, config, expected) in [
        (None, "", GateShell::Platform),
        (None, "sh", GateShell::Sh),
        (Some("bash"), "sh", GateShell::Bash),
    ] {
        f.cfg.workflow.gate_shell = config.into();
        f.req.shell = cli.map(str::to_owned);
        assert!(f.run(&gate).unwrap().ok);
        let job = gate.job.take().unwrap();
        assert_eq!(job.shell, expected);
        assert_eq!(job.timeout, Duration::from_secs(120));
        assert_eq!(job.task_id, "lane");
        assert_eq!(job.cmd, f.req.gates);
        assert_eq!(job.cwd, f.req.worktree);
    }
}
