#![cfg(windows)]

use std::cell::Cell;

use agmag::config::Config;
use agmag::hc::{Hc, HcFailure, RunSpec};
use agmag::store::{Store, TaskRun};
use agmag::workflow::Engine;
use agmag::workflow::gate::{GateExec, GateJob, GateOutcome};
use anyhow::{Result, bail};
use serde_json::{Value, json};

struct NoGate;

impl GateExec for NoGate {
    fn start(&self, _: GateJob) -> std::sync::mpsc::Receiver<GateOutcome> {
        panic!("no gate expected");
    }
}

#[derive(Default)]
struct FallbackHc {
    runs: Cell<usize>,
}

impl agmag::sysmon::HealthProbe for FallbackHc {
    fn check(&self, _: &agmag::config::Policy) -> agmag::sysmon::Health {
        agmag::sysmon::Health::default()
    }
}

impl Hc for FallbackHc {
    fn health_probe(&self) -> &dyn agmag::sysmon::HealthProbe {
        self
    }

    fn templates(&self) -> Result<Vec<Value>> {
        Ok(vec![json!({"name": "worker-fast"})])
    }
    fn ls(&self, _: bool) -> Result<Vec<Value>> {
        Ok(vec![])
    }
    fn get(&self, _: &str) -> Result<Value> {
        Ok(json!({"state": "finished"}))
    }
    fn run(&self, spec: &RunSpec) -> Result<Value> {
        self.runs.set(self.runs.get() + 1);
        if spec.argv[0] == "worker-fast" {
            return Err(HcFailure {
                kind: "spawn_failed".into(),
                message: "cannot start \"sh\": sh: not found on PATH".into(),
            }
            .into());
        }
        assert_eq!(spec.argv, ["opencode", "--model", "test"]);
        Ok(json!({
            "address": "t5", "name": spec.name, "argv": spec.argv,
            "state": "live", "status": {"app": "opencode"}
        }))
    }
    fn send(&self, _: &str, _: &str, _: bool, _: bool) -> Result<Value> {
        bail!("must not send to a finished terminal")
    }
    fn kill(&self, _: &str) -> Result<()> {
        panic!("must not kill")
    }
    fn interrupt(&self, _: &str) -> Result<()> {
        panic!("must not interrupt")
    }
}

#[test]
fn brief_undelivered_is_recorded_not_respawned() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("worker-fast.md"),
        "---\ncommand: opencode --model test\n---\nWorker brief.\n",
    )?;
    let out = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "brief_undelivered_child", "--nocapture"])
        .env("AGM_HC_TEMPLATES", dir.path())
        .env("AGM_WORKFLOW_FALLBACK_CHILD", "1")
        .output()?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn brief_undelivered_child() -> Result<()> {
    if std::env::var_os("AGM_WORKFLOW_FALLBACK_CHILD").is_none() {
        return Ok(());
    }
    let store = Store::open_in_memory()?;
    let dir = tempfile::tempdir()?;
    store.insert_task_run(&TaskRun {
        task_id: "abc".into(),
        state: "spawning".into(),
        tier: "fast".into(),
        spawn_role: Some("worker".into()),
        spawn_name: Some("wf-abc-w1".into()),
        spawn_seq: 1,
        worktree_path: dir.path().to_str().unwrap().into(),
        ..Default::default()
    })?;
    let hc = FallbackHc::default();
    let mut engine = Engine::new(Box::new(NoGate));
    engine.tick(&store, &Config::builtin(), &hc, &agmag::git::GitCli, 10)?;
    let row = store.task_run("abc")?.unwrap();
    assert_eq!(row.state, "needs_attention");
    assert_eq!(row.terminal.as_deref(), Some("t5"));
    assert_eq!(row.paused_from.as_deref(), Some("working"));
    assert_eq!(hc.runs.get(), 2);
    engine.tick(&store, &Config::builtin(), &hc, &agmag::git::GitCli, 11)?;
    assert_eq!(hc.runs.get(), 2);
    Ok(())
}
