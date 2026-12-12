//! Policy: ngân sách (spec §5.7) và cảnh báo ngữ cảnh theo app (`Policy::ctx_thresholds`); xoay vòng
//! phiên nằm ở `rotation.rs` (§5.9).
//! Mọi hành động tự động tắt được bằng `agm policy off` (setting `policy = off`).

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};

use crate::actions::{self, Caller};
use crate::config::{Config, context_pct};
use crate::hc::Hc;
use crate::model::Source;
use crate::store::{BudgetRow, Store, TerminalRow};

pub const POLICY_ACTOR: &str = "agm-policy";

/// Kiểm tra phạm vi, ngưỡng và hành động của ngân sách; trả về đơn vị của phạm vi.
pub fn validate_budget(scope: &str, soft: f64, hard: f64, action: &str) -> Result<&'static str> {
    let unit = match scope.split(':').collect::<Vec<_>>().as_slice() {
        ["task", id] if !id.is_empty() => "tokens",
        ["provider", p, w] if !p.is_empty() && w.parse::<u32>().is_ok() => "percent",
        _ => bail!(
            "phạm vi '{scope}' không hợp lệ: dùng task:<ID> hoặc provider:<tên>:<phút cửa sổ> (vd provider:codex:10080)"
        ),
    };
    if !soft.is_finite() || !hard.is_finite() || soft < 0.0 || hard < 0.0 {
        bail!("ngưỡng phải là số hữu hạn ≥ 0");
    }
    if soft > hard {
        bail!("ngưỡng mềm ({soft}) phải ≤ ngưỡng cứng ({hard})");
    }
    if !matches!(action, "notify" | "interrupt" | "kill" | "block") {
        bail!("hành động '{action}' không hợp lệ: notify | interrupt | kill | block");
    }
    if action == "block" && unit != "percent" {
        bail!("hành động block chỉ hợp lệ cho phạm vi provider:<tên>:<phút>");
    }
    Ok(unit)
}

pub fn enabled(store: &Store) -> Result<bool> {
    Ok(store.setting("policy")?.as_deref() != Some("off"))
}

/// Tổng token (input + cache + output) của mọi phiên gắn với terminal thuộc đầu việc.
pub fn task_tokens(store: &Store, task: &str) -> Result<u64> {
    let n: i64 = store.conn().query_row(
        "SELECT COALESCE(SUM(u.input_uncached + u.cache_read + u.cache_write + u.output), 0) FROM usage u
         WHERE u.session IN (SELECT session FROM terminals WHERE task = ?1 AND session IS NOT NULL)",
        params![task],
        |r| r.get(0),
    )?;
    Ok(n.max(0) as u64)
}

#[derive(Debug, PartialEq)]
pub enum ProviderQuota {
    Fresh(f64),
    Stale,
    Missing,
}

/// Read the current provider quota. A fresh reading for a reset window counts as 0% used.
pub fn provider_quota(
    store: &Store,
    cfg: &Config,
    provider: &str,
    window: u32,
    now_ms: i64,
) -> Result<ProviderQuota> {
    let row: Option<(f64, i64, i64)> = store
        .conn()
        .query_row(
            "SELECT used_percent, resets_at_s, ts_ms FROM quota WHERE provider = ?1 AND window_minutes = ?2 ORDER BY ts_ms DESC LIMIT 1",
            params![provider, window],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((used, resets_at_s, observed_ms)) = row else {
        return Ok(ProviderQuota::Missing);
    };
    if crate::report::quota_is_stale(store, cfg, provider, observed_ms, now_ms) {
        return Ok(ProviderQuota::Stale);
    }
    Ok(ProviderQuota::Fresh(crate::report::effective_used_percent(
        used,
        resets_at_s,
        now_ms / 1000,
    )))
}

/// Return the percent used for a fresh provider quota reading.
pub fn provider_percent(
    store: &Store,
    cfg: &Config,
    provider: &str,
    window: u32,
    now_ms: i64,
) -> Result<Option<f64>> {
    Ok(
        match provider_quota(store, cfg, provider, window, now_ms)? {
            ProviderQuota::Fresh(used) => Some(used),
            ProviderQuota::Stale | ProviderQuota::Missing => None,
        },
    )
}

/// Giá trị hiện tại của một ngân sách; None nếu chưa có số liệu.
pub fn budget_value(
    store: &Store,
    cfg: &Config,
    b: &BudgetRow,
    now_ms: i64,
) -> Result<Option<f64>> {
    let parts: Vec<&str> = b.scope.split(':').collect();
    match parts.as_slice() {
        ["task", task] => Ok(Some(task_tokens(store, task)? as f64)),
        ["provider", p, w] => match w.parse() {
            Ok(w) => provider_percent(store, cfg, p, w, now_ms),
            Err(_) => Ok(None),
        },
        _ => Ok(None),
    }
}

/// Lý do từ chối spawn nếu ngân sách cứng của đầu việc đã vượt.
pub fn spawn_blocked_by_budget(store: &Store, task: &str) -> Result<Option<String>> {
    let scope = format!("task:{task}");
    for b in store.budgets()?.into_iter().filter(|b| b.scope == scope) {
        // Ngân sách `task:` đếm token, không phụ thuộc thời điểm reset → now_ms không dùng.
        if let Some(v) = budget_value(store, &Config::builtin(), &b, 0)?
            && v >= b.hard
        {
            return Ok(Some(format!(
                "ngân sách {scope} đã vượt ngưỡng cứng: {v:.0} / {:.0} {}",
                b.hard, b.unit
            )));
        }
    }
    Ok(None)
}

pub fn provider_budget_scope(scope: &str) -> Option<(&str, u32)> {
    let (provider, window) = scope.strip_prefix("provider:")?.split_once(':')?;
    Some((provider, window.parse().ok()?))
}

/// Return the first hard block limit reached by fresh quota data for this provider.
pub fn provider_budget_exceeded(
    store: &Store,
    cfg: &Config,
    provider: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    for b in store.budgets()?.into_iter().filter(|b| b.action == "block") {
        if let Some((p, window)) = provider_budget_scope(&b.scope)
            && p == provider
            && let Some(v) = provider_percent(store, cfg, p, window, now_ms)?
            && v >= b.hard
        {
            return Ok(Some(format!(
                "provider budget {} exceeded the hard limit: {v:.0}% / {:.0}%",
                b.scope, b.hard
            )));
        }
    }
    Ok(None)
}

/// Return a stable block reason for the first budget with stale or missing quota.
pub fn provider_quota_unknown(
    store: &Store,
    cfg: &Config,
    provider: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    for b in store.budgets()?.into_iter().filter(|b| b.action == "block") {
        if let Some((p, window)) = provider_budget_scope(&b.scope)
            && p == provider
            && matches!(
                provider_quota(store, cfg, p, window, now_ms)?,
                ProviderQuota::Stale | ProviderQuota::Missing
            )
        {
            return Ok(Some(format!(
                "provider budget {}: quota data is stale or missing and [policy].block_on_stale_quota is on",
                b.scope
            )));
        }
    }
    Ok(None)
}

pub(crate) fn provider_wait_expired(cfg: &Config, since: Option<i64>, now: i64) -> bool {
    let max_min = cfg.policy.provider_wait_max_min;
    max_min > 0
        && since
            .is_some_and(|since| i128::from(now) - i128::from(since) > i128::from(max_min) * 60_000)
}

/// Return the reason a mapped provider budget blocks a template spawn.
pub fn spawn_blocked_by_provider(
    store: &Store,
    cfg: &Config,
    template: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    let account = cfg
        .templates
        .get(template)
        .and_then(|t| t.account.as_deref())
        .unwrap_or(crate::config::DEFAULT_ACCOUNT);
    spawn_blocked_for_account(store, cfg, template, account, now_ms)
}

pub(crate) fn spawn_blocked_for_account(
    store: &Store,
    cfg: &Config,
    template: &str,
    account: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    let Some(provider) = cfg
        .templates
        .get(template)
        .and_then(|template| template.provider.as_deref())
    else {
        return Ok(None);
    };
    let provider = Config::provider_for_account(provider, account);
    let mut reason = provider_budget_exceeded(store, cfg, &provider, now_ms)?;
    if reason.is_none() && cfg.policy.block_on_stale_quota {
        reason = provider_quota_unknown(store, cfg, &provider, now_ms)?;
    }
    Ok(reason.map(|reason| format!("{reason} (template {template} is blocked)")))
}

/// Return the provider budget block for a managed Claude Code or Codex successor.
pub fn successor_blocked(
    store: &Store,
    cfg: &Config,
    app: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    successor_blocked_for_account(store, cfg, app, crate::config::DEFAULT_ACCOUNT, now_ms)
}

pub(crate) fn successor_blocked_for_account(
    store: &Store,
    cfg: &Config,
    app: &str,
    account: &str,
    now_ms: i64,
) -> Result<Option<String>> {
    let provider = match app {
        "claude-code" => "claude",
        "codex" => "codex",
        _ => return Ok(None),
    };
    let provider = Config::provider_for_account(provider, account);
    Ok(provider_budget_exceeded(store, cfg, &provider, now_ms)?
        .map(|reason| format!("{reason} (successor session for {app} is blocked)")))
}

/// % ngữ cảnh của phiên: cửa sổ ghi trong CSDL (log/hook) hoặc theo cấu hình model.
pub fn session_context_pct(store: &Store, cfg: &Config, sid: i64) -> Result<Option<f64>> {
    type Row = (String, Option<i64>, Option<i64>, Option<String>);
    let row: Option<Row> = store
        .conn()
        .query_row(
            "SELECT source, ctx_used, ctx_window, model FROM sessions WHERE id = ?1",
            [sid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((source, Some(used), window, model)) = row else {
        return Ok(None);
    };
    let source = match source.as_str() {
        "codex" => Source::Codex,
        "claude" => Source::Claude,
        "opencode" => Source::OpenCode,
        "agy" => Source::Agy,
        _ => return Ok(None),
    };
    let window = window.map(|w| w as u64).or_else(|| {
        model
            .as_deref()
            .and_then(|m| cfg.context_window(&source, m))
    });
    Ok(context_pct(used.max(0) as u64, window))
}

fn notify(
    store: &Store,
    cfg: &Config,
    hc: &dyn Hc,
    level: &str,
    task: Option<&str>,
    text: &str,
    now: i64,
) -> Result<bool> {
    let opened = store
        .open_inbox(None, "budget", Some(level), text, now)?
        .is_some();
    // Delivery failures are recorded in messages, but the write itself can fail.
    if opened
        && let Some(mgr) = &cfg.policy.manager
        && let Err(err) = actions::send(store, hc, POLICY_ACTOR, mgr, "ERROR", task, text, now)
    {
        eprintln!("agm policy: failed to notify manager {mgr} of {level} budget: {err:#}");
    }
    Ok(opened)
}

fn task_terminals(store: &Store, task: &str) -> Result<Vec<TerminalRow>> {
    Ok(store
        .terminals(true)?
        .into_iter()
        .filter(|t| t.task.as_deref() == Some(task))
        .collect())
}

fn level_rank(level: &str) -> u8 {
    match level {
        "hard" => 2,
        "soft" => 1,
        _ => 0,
    }
}

fn warn_retired_budget(store: &Store, cfg: &Config, scope: &str, now: i64) -> Result<()> {
    let Some((provider, window)) = provider_budget_scope(scope) else {
        return Ok(());
    };
    // The views retire on whole seconds; reuse that same instant here.
    let now_s = now - now.rem_euclid(1000);
    let Some(cutoff_ms) = crate::report::quota_retire_cutoff_ms(cfg, now_s) else {
        return Ok(());
    };
    store.with_savepoint(|tx| {
        let observed_ms: Option<i64> = tx
            .query_row(
                "SELECT MAX(ts_ms) FROM quota WHERE provider = ?1 AND window_minutes = ?2
                 HAVING MAX(ts_ms) < ?3",
                params![provider, window, cutoff_ms],
                |r| r.get(0),
            )
            .optional()?;
        let Some(observed_ms) = observed_ms else {
            return Ok(());
        };
        let key = format!("quota_retired_warned:{scope}");
        let observed = observed_ms.to_string();
        if store.setting(&key)?.as_deref() == Some(observed.as_str()) {
            return Ok(());
        }
        let days = cfg.policy.quota_retire_days;
        let text = format!(
            "budget {scope} points at quota {provider} ({window} min) with no data for more than {days} days; remove it with agm budget rm {scope}"
        );
        // Mark the state only when the item is really open: a dismissed item must not
        // swallow the next newer row.
        if store
            .open_inbox(None, "quota", Some("retired_budget"), &text, now)?
            .is_some()
        {
            store.set_setting(&key, &observed)?;
        }
        Ok(())
    })
}

fn budgets_tick(store: &Store, cfg: &Config, hc: &dyn Hc, now: i64) -> Result<()> {
    for b in store.budgets()? {
        warn_retired_budget(store, cfg, &b.scope, now)?;
        let Some(v) = budget_value(store, cfg, &b, now)? else {
            continue;
        };
        let task = b.scope.strip_prefix("task:");
        // Mức đã kích hoạt được nhớ theo từng ngân sách: chỉ báo/hành động khi mức TĂNG, kể cả khi người dùng
        // đã đóng mục hộp thư; giá trị xuống dưới ngưỡng mềm (vd ngân sách được nâng) thì đặt lại.
        let key = format!("budget_level:{}", b.scope);
        let prev = store.setting(&key)?.unwrap_or_default();
        let level = if v >= b.hard {
            "hard"
        } else if v >= b.soft {
            "soft"
        } else {
            "none"
        };
        if level_rank(level) <= level_rank(&prev) {
            if level == "none" && !prev.is_empty() && prev != "none" {
                store.set_setting(&key, "none")?;
            }
            continue;
        }
        store.set_setting(&key, level)?;
        if level == "hard" {
            let mut text = format!(
                "Ngân sách {} đã vượt ngưỡng cứng ({:.0} {})",
                b.scope, b.hard, b.unit
            );
            if b.action == "block"
                && let Some((provider, _)) = provider_budget_scope(&b.scope)
            {
                text.push_str(&format!(
                    "; spawns of templates mapped to {provider} are blocked"
                ));
            }
            notify(store, cfg, hc, "hard", task, &text, now)?;
            if let (Some(task), "kill" | "interrupt") = (task, b.action.as_str()) {
                let caller = Caller::Agent(Some(POLICY_ACTOR.into()));
                for t in task_terminals(store, task)? {
                    // actions:: từ chối Codex/Claude và chuyển đề nghị cho người dùng.
                    let _ = if b.action == "kill" {
                        actions::kill(store, hc, &caller, &t.address, now)
                    } else {
                        actions::interrupt(store, hc, &caller, &t.address, now)
                    };
                }
            }
        } else {
            let text = format!(
                "Ngân sách {} đã vượt ngưỡng mềm ({:.0} {})",
                b.scope, b.soft, b.unit
            );
            notify(store, cfg, hc, "soft", task, &text, now)?;
        }
    }
    Ok(())
}

fn context_tick(store: &Store, cfg: &Config, now: i64) -> Result<()> {
    for t in store.terminals(true)? {
        let Some(sid) = t.session else { continue };
        let Some(pct) = session_context_pct(store, cfg, sid)? else {
            continue;
        };
        let (warn, _) = cfg.policy.ctx_thresholds(t.app.as_deref());
        if pct >= warn {
            let name = t.name.as_deref().unwrap_or(&t.address);
            let text = format!("{name} đã dùng từ {warn:.0}% ngữ cảnh trở lên");
            store.open_inbox(Some(&t.address), "context", Some("warn"), &text, now)?;
        }
    }
    Ok(())
}

/// Một vòng policy: ngân sách và cảnh báo ngữ cảnh (xoay vòng chạy ở `rotation::tick`).
pub fn tick(store: &Store, cfg: &Config, hc: &dyn Hc, now: i64) -> Result<()> {
    if !enabled(store)? {
        return Ok(());
    }
    budgets_tick(store, cfg, hc, now)?;
    context_tick(store, cfg, now)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_message_write_failure_preserves_budget_notification() -> Result<()> {
        let store = Store::open_in_memory()?;
        store.conn().execute_batch(
            "CREATE TEMP TRIGGER reject_message BEFORE INSERT ON messages
             BEGIN SELECT RAISE(ABORT, 'message write failed'); END;",
        )?;
        let mut cfg = Config::builtin();
        cfg.policy.manager = Some("user".into());
        let hc = crate::hc::HcCli::default();
        assert!(notify(&store, &cfg, &hc, "hard", None, "over budget", 1)?);
        let inbox = store.inbox(true)?;
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].text, "over budget");
        Ok(())
    }
}
