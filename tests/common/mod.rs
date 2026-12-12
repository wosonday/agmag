#![allow(
    dead_code,
    reason = "each integration test crate uses a different subset of these shared helpers"
)]
use std::cell::RefCell;

use agmag::config::{Config, TemplateCfg};
use agmag::hc::{Hc, RunSpec};
use agmag::model::{QuotaSnapshot, QuotaWindow};
use agmag::store::{BudgetRow, Store};
use anyhow::{Result, bail};
use serde_json::{Value, json};

pub const PROVIDER_SCOPE: &str = "provider:opencode-go:300";

pub fn provider_block_config() -> Config {
    let mut cfg = Config::builtin();
    cfg.templates.insert(
        "worker-mid".into(),
        TemplateCfg {
            provider: Some("opencode-go".into()),
            account: None,
        },
    );
    cfg
}

pub fn insert_provider_quota(store: &Store, now: i64, used_percent: f64) -> Result<()> {
    store.insert_quota(&QuotaSnapshot {
        provider: "opencode-go".into(),
        ts_ms: now,
        windows: vec![QuotaWindow {
            window_minutes: 300,
            used_percent,
            resets_at_s: now / 1000 + 86_400,
        }],
    })
}

pub fn seed_provider_block(store: &Store, now: i64) -> Result<()> {
    store.set_budget(&BudgetRow {
        scope: PROVIDER_SCOPE.into(),
        unit: "percent".into(),
        soft: 80.0,
        hard: 95.0,
        action: "block".into(),
    })?;
    insert_provider_quota(store, now, 97.0)
}

/// hc giả: ghi lại mọi lệnh, `send` thất bại nếu `fail_send`.
#[derive(Default)]
pub struct FakeHc {
    pub calls: RefCell<Vec<String>>,
    pub health: RefCell<agmag::sysmon::Health>,
    pub fail_send: bool,
    /// app mà `hc get` báo cho từng terminal (status.app); thiếu → không có app.
    pub apps: Vec<(String, String)>,
    pub fail_get: bool,
    pub get_responses: std::collections::BTreeMap<String, Value>,
    /// `run` với template tên này trả lỗi `cannot start "sh"` (ép đường dự phòng Windows).
    pub missing_sh_for: Option<String>,
}

impl agmag::sysmon::HealthProbe for FakeHc {
    fn check(&self, _: &agmag::config::Policy) -> agmag::sysmon::Health {
        self.health.borrow().clone()
    }
}

impl Hc for FakeHc {
    fn health_probe(&self) -> &dyn agmag::sysmon::HealthProbe {
        self
    }

    fn templates(&self) -> Result<Vec<Value>> {
        Ok(vec![json!({"name":"worker-mid", "command":"opencode"})])
    }
    fn ls(&self, _all: bool) -> Result<Vec<Value>> {
        Ok(vec![])
    }
    fn get(&self, t: &str) -> Result<Value> {
        if self.fail_get {
            bail!("not_found");
        }
        if let Some(value) = self.get_responses.get(t) {
            return Ok(value.clone());
        }
        match self.apps.iter().find(|(a, _)| a == t) {
            Some((_, app)) => {
                Ok(json!({"address": t, "reported": true, "status": {"app": app, "state": "idle"}}))
            }
            None => Ok(json!({"address": t})),
        }
    }
    fn send(&self, t: &str, text: &str, if_idle: bool, force: bool) -> Result<Value> {
        self.calls
            .borrow_mut()
            .push(format!("send {t} if_idle={if_idle} force={force} {text}"));
        if self.fail_send {
            bail!("refused: working");
        }
        Ok(json!({"turn": 4}))
    }
    fn run(&self, spec: &RunSpec) -> Result<Value> {
        self.calls.borrow_mut().push(format!(
            "run {:?} {:?} {:?} {:?}",
            spec.argv, spec.name, spec.cwd, spec.labels
        ));
        if self.missing_sh_for.is_some()
            && self.missing_sh_for.as_deref() == spec.argv.first().map(String::as_str)
        {
            return Err(agmag::hc::HcFailure {
                kind: "spawn_failed".into(),
                message: "cannot start \"sh\": sh: not found on PATH".into(),
            }
            .into());
        }
        Ok(
            json!({"address": "t99", "name": spec.name, "argv": spec.argv, "cwd": spec.cwd, "labels": spec.labels, "state": "live"}),
        )
    }
    fn kill(&self, t: &str) -> Result<()> {
        self.calls.borrow_mut().push(format!("kill {t}"));
        Ok(())
    }
    fn interrupt(&self, t: &str) -> Result<()> {
        self.calls.borrow_mut().push(format!("interrupt {t}"));
        Ok(())
    }
}
