//! Can thiệp có ghi lại: gửi/trả lời tin, sinh agent có hạn mức, kill/interrupt có bảo vệ.
//! Quy tắc của người dùng (2026-11-18): Codex và Claude chỉ bị kill/ngắt khi **người dùng** ra lệnh;
//! agent (vd Codex quản lý) chỉ được kill/ngắt thợ không phải Codex/Claude (thực tế là OpenCode).

use anyhow::{Context, Result, anyhow, bail};

use crate::config::{Config, HARD_PROHIBITED_ACTIONS};
use crate::hc::{Hc, RunSpec, terminal_row_from};
use crate::launch::LaunchSpec;
use crate::runs;
use crate::store::{ApprovalGrant, MessageRow, Store, TerminalRow};

pub const KINDS: [&str; 7] = [
    "ASSIGN", "REPORT", "ERROR", "QUESTION", "BLOCKED", "PASS", "FAIL",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    Allowed,
    RequiresHuman,
    HardProhibited,
}

impl ApprovalDecision {
    /// Tên trong JSON/CLI và MCP (`allowed`, `requires_human`, `hard_prohibited`).
    pub fn as_str(self) -> &'static str {
        match self {
            ApprovalDecision::Allowed => "allowed",
            ApprovalDecision::RequiresHuman => "requires_human",
            ApprovalDecision::HardProhibited => "hard_prohibited",
        }
    }
}

/// Dạng chuẩn của tên hành động: bỏ khoảng trắng hai đầu rồi chuyển thường (ASCII).
/// Mọi nơi so sánh/lưu action đều dùng hàm này để tránh `PUSH` lọt qua danh sách cấm.
pub fn normalize_action(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// Dạng chuẩn của lane/task: chỉ bỏ khoảng trắng hai đầu, giữ nguyên chữ hoa/thường.
pub fn normalize_key(s: &str) -> String {
    s.trim().to_string()
}

/// Hành động luôn cần người dù whitelist toàn cục hay grant còn hiệu lực có ghi.
pub fn is_hard_prohibited(action: &str) -> bool {
    let action = normalize_action(action);
    HARD_PROHIBITED_ACTIONS.contains(&action.as_str())
}

/// Kết quả một lần kiểm quyền: quyết định + nguồn (`hard`, `global`, `grant:<id>`, `none`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub decision: ApprovalDecision,
    pub source: String,
}

impl Decision {
    /// JSON chung cho `agm approval check` và MCP `agm_approval_check` (action đã trim ở phía gọi).
    pub fn to_json(
        &self,
        action: &str,
        lane: Option<&str>,
        task: Option<&str>,
    ) -> serde_json::Value {
        serde_json::json!({
            "decision": self.decision.as_str(),
            "action": action,
            "lane": lane,
            "task": task,
            "source": self.source,
        })
    }

    /// Một dòng cho người dùng ở TTY.
    pub fn human_line(&self, action: &str, lane: Option<&str>, task: Option<&str>) -> String {
        let mut line = format!(
            "{}: {action} (source: {})",
            self.decision.as_str(),
            self.source
        );
        if let Some(lane) = lane {
            line.push_str(&format!(" lane={lane}"));
        }
        if let Some(task) = task {
            line.push_str(&format!(" task={task}"));
        }
        line
    }
}

/// Luật BOT-CEO §2.1: hard-prohibited luôn thắng; rồi whitelist toàn cục; rồi grant lane+task còn hiệu lực;
/// còn lại cần người. Mọi đầu vào (kể cả từng `delegated_actions`) đều đưa về dạng chuẩn trước khi so khớp.
pub fn decide(
    store: &Store,
    cfg: &Config,
    action: &str,
    lane: Option<&str>,
    task: Option<&str>,
    now: i64,
) -> Result<Decision> {
    let action = normalize_action(action);
    if action.is_empty() {
        bail!("action không được rỗng");
    }
    let lane = lane.map(normalize_key);
    let task = task.map(normalize_key);
    let decision = |decision, source: &str| Decision {
        decision,
        source: source.to_string(),
    };
    if is_hard_prohibited(&action) {
        return Ok(decision(ApprovalDecision::HardProhibited, "hard"));
    }
    if cfg
        .policy
        .delegated_actions
        .iter()
        .any(|a| normalize_action(a) == action)
    {
        return Ok(decision(ApprovalDecision::Allowed, "global"));
    }
    if let (Some(lane), Some(task)) = (lane.as_deref(), task.as_deref())
        && let Some(grant) = store.approval_grant(lane, task, &action, now)?
    {
        return Ok(decision(
            ApprovalDecision::Allowed,
            &format!("grant:{}", grant.id),
        ));
    }
    Ok(decision(ApprovalDecision::RequiresHuman, "none"))
}

/// Lane/task/action của một grant đã được kiểm và đưa về dạng chuẩn để lưu vào CSDL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedGrant {
    pub lane: String,
    pub task: String,
    pub action: String,
}

/// Kiểm đầu vào `agm approval add`: lane/task/action không rỗng và action không hard-prohibited.
/// Trả cả ba trường đã chuẩn hóa để lưu. Chỉ kiểm tra, không ghi gì.
pub fn validate_new_grant(lane: &str, task: &str, action: &str) -> Result<ValidatedGrant> {
    let lane = normalize_key(lane);
    let task = normalize_key(task);
    let action = normalize_action(action);
    if lane.is_empty() {
        bail!("lane không được rỗng");
    }
    if task.is_empty() {
        bail!("task không được rỗng");
    }
    if action.is_empty() {
        bail!("action không được rỗng");
    }
    if is_hard_prohibited(&action) {
        bail!("hành động '{action}' là hard-prohibited: luôn cần người duyệt, không thể tạo grant");
    }
    Ok(ValidatedGrant { lane, task, action })
}

/// Một dòng dễ đọc cho `agm approval ls` khi chạy trên TTY (không dùng `--json`).
pub fn grant_human_line(g: &ApprovalGrant, now: i64) -> String {
    let scope = match (&g.lane, &g.task) {
        (Some(lane), Some(task)) => format!("{lane}/{task}"),
        (Some(lane), None) => lane.clone(),
        (None, Some(task)) => task.clone(),
        (None, None) => "*/*".into(),
    };
    let expiry = match g.expires_ms {
        Some(ms) => format!("expires={ms}"),
        None => "no expiry".into(),
    };
    let state = if g.revoked_ms.is_some() {
        "revoked"
    } else if g.expires_ms.is_some_and(|ms| ms <= now) {
        "expired"
    } else {
        "active"
    };
    format!(
        "#{} {scope}: {} | {expiry} | {state} | {}",
        g.id, g.action, g.reason
    )
}

/// `--expires-ms` là mốc tuyệt đối (epoch ms), không phải TTL; phải lớn hơn `now`.
pub fn validate_expires_ms(expires_ms: Option<i64>, now: i64) -> Result<()> {
    if let Some(expires) = expires_ms
        && expires <= now
    {
        bail!(
            "--expires-ms phải là mốc thời gian tuyệt đối (epoch ms) ở tương lai, nhận {expires} (now = {now})"
        );
    }
    Ok(())
}

/// Thu hồi grant (đã chuẩn hóa đầu vào); báo lỗi nếu không có dòng nào khớp để CLI không báo thành công giả.
pub fn revoke_grant(store: &Store, lane: &str, task: &str, action: &str, now: i64) -> Result<()> {
    let revoked = store.revoke_approval_grant(
        &normalize_key(lane),
        &normalize_key(task),
        &normalize_action(action),
        now,
    )?;
    if revoked == 0 {
        bail!("không có grant còn hiệu lực cho {lane}/{task}:{action} để thu hồi");
    }
    Ok(())
}

/// Canonical English message kinds paired with their legacy Vietnamese codes.
pub const LEGACY_KINDS: [(&str, &str); 7] = [
    ("ASSIGN", "GIAO"),
    ("REPORT", "BÁO CÁO"),
    ("ERROR", "LỖI"),
    ("QUESTION", "HỎI"),
    ("BLOCKED", "CHẶN"),
    ("PASS", "ĐẠT"),
    ("FAIL", "CHƯA ĐẠT"),
];

/// Resolve an English or Vietnamese message kind to its canonical English name.
pub fn canonical_kind(input: &str) -> Option<&'static str> {
    let input = input.trim();
    let uppercase = input.to_uppercase();
    LEGACY_KINDS.into_iter().find_map(|(en, vi)| {
        (en.eq_ignore_ascii_case(input) || vi == input || vi == uppercase).then_some(en)
    })
}

/// Stored spellings for a canonical kind, English first.
pub fn kind_aliases(canonical: &str) -> Vec<&'static str> {
    LEGACY_KINDS
        .into_iter()
        .find_map(|(en, vi)| (en == canonical).then(|| vec![en, vi]))
        .unwrap_or_default()
}

/// English name of a stored code for display; unknown codes are returned unchanged.
pub fn kind_to_english(stored: &str) -> &str {
    canonical_kind(stored).unwrap_or(stored)
}

const PROTECTED_APPS: [&str; 2] = ["codex", "claude-code"];

#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    /// Lệnh gõ từ terminal của người; `confirmed` = đã trả lời y hoặc `--yes` nếu lệnh cho phép (cleanup luôn hỏi).
    User { confirmed: bool },
    /// Lệnh do một agent (hoặc script không TTY) gọi; kèm terminal gọi nếu biết.
    Agent(Option<String>),
}

/// `hc_terminal`: `HC_TERMINAL_ID` của tiến trình gọi; `terminal_is_agent`: terminal đó đã tự báo 7501.
pub fn classify_caller(
    hc_terminal: Option<&str>,
    terminal_is_agent: bool,
    tty: bool,
    confirmed: bool,
) -> Caller {
    if tty && !terminal_is_agent {
        Caller::User { confirmed }
    } else {
        Caller::Agent(hc_terminal.map(String::from))
    }
}

/// Các app được coi là agent (tự báo 7501 hoặc nhận ra từ argv).
const AGENT_APPS: [&str; 4] = ["claude-code", "codex", "opencode", "antigravity"];
/// Agent và hành động tự động chỉ được dừng những app này (danh sách trắng).
const AGENT_KILLABLE_APPS: [&str; 1] = ["opencode"];
/// Tên tiến trình shell tương tác (sau khi bỏ đuôi `.exe`, chữ thường).
const SHELL_NAMES: [&str; 8] = [
    "pwsh",
    "powershell",
    "cmd",
    "bash",
    "sh",
    "zsh",
    "fish",
    "nu",
];

fn is_interactive_shell(name: &str) -> bool {
    let base = name.trim().to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    SHELL_NAMES.contains(&base)
}

/// `hc get` cho thấy tiến trình nền là shell tương tác và không còn trạng thái nào đang sống
/// (`status` null/vắng). Các cờ `reported`/app trong CSDL có thể còn sót lại từ agent đã thoát.
fn idle_shell_foreground(v: &serde_json::Value) -> bool {
    let Some(name) = v["foreground"]["name"].as_str() else {
        return false;
    };
    is_interactive_shell(name) && v["status"].is_null()
}

/// App mới nhất theo `hc get`; None nếu lệnh lỗi hoặc terminal không báo app. Không đọc CSDL.
fn fresh_app(hc: &dyn Hc, terminal: &str) -> Option<String> {
    hc.get(terminal)
        .ok()
        .map(|v| terminal_row_from(&v))
        .and_then(|r| r.app)
}

/// App đã lưu trong CSDL (có thể cũ) — chỉ dùng cho hiển thị và đường người dùng.
fn stored_app(store: &Store, terminal: &str) -> Option<String> {
    store.terminal(terminal).ok().flatten().and_then(|t| t.app)
}

/// Xác định ai đang gọi — không chắc thì coi là agent (fail-closed):
/// có `HC_TERMINAL_ID` mà `hc get` lỗi, hoặc terminal gọi đang chạy một app agent → agent.
pub fn detect_caller(
    store: &Store,
    hc: &dyn Hc,
    hc_terminal: Option<&str>,
    tty: bool,
    confirmed: bool,
) -> Caller {
    let is_agent = match hc_terminal {
        None => false,
        Some(t) => match hc.get(t) {
            Err(_) => true,
            Ok(v) => {
                if idle_shell_foreground(&v) {
                    // Agent đã thoát, shell của người dùng hiện lại: bỏ qua cờ reported/CSDL cũ.
                    false
                } else {
                    let row = terminal_row_from(&v);
                    let app = row
                        .app
                        .or_else(|| store.terminal(t).ok().flatten().and_then(|r| r.app));
                    row.reported || app.as_deref().is_some_and(|a| AGENT_APPS.contains(&a))
                }
            }
        },
    };
    classify_caller(hc_terminal, is_agent, tty, confirmed)
}

/// Từ chối nếu người gọi không phải người dùng ở terminal tương tác (cùng luật `detect_caller` với `agm board`).
/// `tty` = stdin và stdout đều là terminal; `denied_message` là lời báo lỗi riêng của từng lệnh.
pub fn require_human(
    store: &Store,
    hc: &dyn Hc,
    hc_terminal: Option<&str>,
    tty: bool,
    denied_message: &str,
) -> Result<()> {
    if !matches!(
        detect_caller(store, hc, hc_terminal, tty, false),
        Caller::User { .. }
    ) {
        bail!("{denied_message}");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneSelectorParse {
    pub ids: Vec<i64>,
    pub legacy_single: bool,
}

fn is_plain_single_id(s: &str) -> bool {
    !s.is_empty() && !s.contains(',') && !s.contains('-') && s.chars().all(|c| c.is_ascii_digit())
}

fn parse_id_token(token: &str) -> Result<i64> {
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_digit()) {
        bail!("invalid id selector: {token:?}");
    }
    token
        .parse::<i64>()
        .map_err(|_| anyhow::anyhow!("invalid id selector: {token:?}"))
}

fn parse_selector_arg(arg: &str, out: &mut Vec<i64>) -> Result<()> {
    if arg.is_empty() {
        bail!("invalid id selector: empty");
    }
    for part in arg.split(',') {
        if part.is_empty() {
            bail!("invalid id selector: empty token");
        }
        if let Some((a, b)) = part.split_once('-') {
            if b.contains('-') {
                bail!("invalid id selector: {part:?}");
            }
            let start = parse_id_token(a)?;
            let end = parse_id_token(b)?;
            if end < start {
                bail!("invalid id range: {part}");
            }
            // `end - start` cannot overflow (both are non-negative); `+ 1` could at i64::MAX.
            if end - start >= 10_000 {
                bail!("id range too large: {part}");
            }
            for id in start..=end {
                out.push(id);
            }
        } else {
            out.push(parse_id_token(part)?);
        }
    }
    Ok(())
}

/// Parse selectors for `agm done`: each arg is `N`, `N-M`, or `N,M-K`.
pub fn parse_done_selectors(args: &[String]) -> Result<DoneSelectorParse> {
    if args.is_empty() {
        bail!("no id selectors");
    }
    let legacy_single = args.len() == 1 && is_plain_single_id(&args[0]);
    let mut ids = Vec::new();
    for arg in args {
        parse_selector_arg(arg, &mut ids)?;
    }
    if ids.is_empty() {
        bail!("no id selectors");
    }
    Ok(DoneSelectorParse { ids, legacy_single })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoneFilters {
    /// Canonical message kind (e.g. "REPORT"), if specified.
    pub kind: Option<String>,
    pub terminal: Option<String>,
    /// One of "message", "context", "rotation", "blocked".
    pub source: Option<String>,
}

impl DoneFilters {
    pub fn is_empty(&self) -> bool {
        self.kind.is_none() && self.terminal.is_none() && self.source.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DoneSkip {
    pub id: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DoneReport {
    pub done: Vec<i64>,
    pub skipped: Vec<DoneSkip>,
}

/// Normalize a `--kind` filter value to the canonical English name.
pub fn normalize_done_kind(input: &str) -> Option<String> {
    canonical_kind(input).map(String::from)
}

/// Validate and normalize a `--source` filter value.
pub fn normalize_done_source(input: &str) -> Option<String> {
    match input.to_ascii_lowercase().as_str() {
        "message" | "context" | "rotation" | "blocked" | "workflow" => {
            Some(input.to_ascii_lowercase())
        }
        _ => None,
    }
}

fn done_item_matches_filters(item: &crate::store::InboxRow, filters: &DoneFilters) -> bool {
    if let Some(ref kind) = filters.kind {
        let expected = kind_to_english(kind);
        let ok = item
            .kind
            .as_deref()
            .map(kind_to_english)
            .is_some_and(|k| k.eq_ignore_ascii_case(expected));
        if !ok {
            return false;
        }
    }
    if filters
        .terminal
        .as_ref()
        .is_some_and(|term| item.terminal.as_deref() != Some(term.as_str()))
    {
        return false;
    }
    if filters
        .source
        .as_ref()
        .is_some_and(|source| &item.source != source)
    {
        return false;
    }
    true
}

/// Bulk dismiss inbox items by explicit IDs and/or filters.
///
/// - `legacy_single`: plain legacy form (`agm done <N>` with no filters).
/// - `explicit_source_blocked`: user explicitly selected `source=blocked`.
pub fn dismiss_done(
    store: &Store,
    ids: Vec<i64>,
    filters: DoneFilters,
    explicit_source_blocked: bool,
    legacy_single: bool,
    now: i64,
) -> Result<DoneReport> {
    if ids.is_empty() && filters.is_empty() {
        bail!("usage: agm done <ID...> [--kind K] [--terminal T] [--source S]");
    }

    let mut report = DoneReport {
        done: Vec::new(),
        skipped: Vec::new(),
    };

    if !ids.is_empty() {
        for id in ids {
            let item = store.inbox_item(id)?;
            let Some(item) = item else {
                if legacy_single {
                    bail!("không có mục hộp thư #{id}");
                }
                report.skipped.push(DoneSkip {
                    id,
                    reason: "missing".into(),
                });
                continue;
            };
            if item.resolved_ms.is_some() {
                // Legacy single-ID behavior only errors on missing; resolving again is idempotent.
                if !legacy_single {
                    report.skipped.push(DoneSkip {
                        id,
                        reason: "already done".into(),
                    });
                    continue;
                }
            }
            if !done_item_matches_filters(&item, &filters) {
                if legacy_single {
                    // legacy path with filter is not expected, but be safe
                    bail!("không có mục hộp thư #{id}");
                }
                report.skipped.push(DoneSkip {
                    id,
                    reason: "missing".into(),
                });
                continue;
            }
            if item.source == "blocked" && !explicit_source_blocked && !legacy_single {
                report.skipped.push(DoneSkip {
                    id,
                    reason: "blocked (use --source blocked)".into(),
                });
                continue;
            }
            report.done.push(id);
        }
    } else {
        for item in store.inbox(true)? {
            if !done_item_matches_filters(&item, &filters) {
                continue;
            }
            if item.source == "blocked" && !explicit_source_blocked {
                report.skipped.push(DoneSkip {
                    id: item.id,
                    reason: "blocked (use --source blocked)".into(),
                });
                continue;
            }
            report.done.push(item.id);
        }
    }

    store.resolve_inbox_many(&report.done, now)?;
    Ok(report)
}

/// Dóng một mục hộp thư mà không gõ gì vào terminal nào (hành vi đơn lẻ cũ).
pub fn dismiss(store: &Store, id: i64, now: i64) -> Result<()> {
    if store.inbox_item(id)?.is_none() {
        bail!("không có mục hộp thư #{id}");
    }
    store.resolve_inbox(id, None, now)
}

fn caller_name(c: &Caller) -> String {
    match c {
        Caller::User { .. } => "user".into(),
        Caller::Agent(t) => t.clone().unwrap_or_else(|| "agent".into()),
    }
}

pub fn format_message(
    from: &str,
    kind: &str,
    task: Option<&str>,
    text: &str,
    to_user: bool,
) -> String {
    let id = task.map(|t| format!(" [ID {t}]")).unwrap_or_default();
    if to_user {
        format!("[{kind}]{id} {text}")
    } else {
        format!("[{kind}]{id} từ {from}: {text}")
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "message fields stay explicit alongside the store, hc client and timestamp"
)]
/// Gửi một tin theo mẫu §3.2. Đích `user` → hộp thư. Tin luôn được ghi lại, kể cả khi gửi thất bại.
/// Tin từ hoặc đến headless run được ghi qua `runs`.
pub fn send(
    store: &Store,
    hc: &dyn Hc,
    from: &str,
    to: &str,
    kind: &str,
    task: Option<&str>,
    text: &str,
    now: i64,
) -> Result<MessageRow> {
    let Some(kind) = canonical_kind(kind) else {
        bail!(
            "loại tin '{kind}' không hợp lệ; dùng một trong: {}",
            KINDS.join(", ")
        );
    };
    if from.starts_with("run:") {
        let id =
            runs::parse_run_party(from).ok_or_else(|| anyhow!("invalid run sender '{from}'"))?;
        return runs::send_from_run(store, id, to, kind, task, text, now);
    }
    if to == "parent" {
        bail!("'parent' only works inside a headless run");
    }
    if let Some(id) = runs::parse_run_party(to) {
        return runs::record_to_run(store, from, id, kind, task, text, now);
    }
    let to_user = to == "user";
    let body = format_message(from, kind, task, text, to_user);
    let mut m = MessageRow {
        ts_ms: now,
        from: from.into(),
        to: to.into(),
        kind: kind.into(),
        task: task.map(String::from),
        text: text.into(),
        status: "queued".into(),
        ..Default::default()
    };
    m.id = store.add_message(&m)?;
    if to_user {
        let from_t = (from != "user").then_some(from);
        store.open_inbox(from_t, "message", Some(kind), &body, now)?;
        m.status = "inbox".into();
    } else {
        // `hc send --if` chỉ nhận đúng `idle`/`working`; agent vừa xong lượt (`done`) không còn làm việc nên
        // gõ vào là an toàn, nhưng `--if idle` lại từ chối. Đọc trạng thái mới: `done` → gửi không kèm chốt;
        // mọi trạng thái khác (working, blocked, idle) hoặc đọc lỗi → giữ chốt `--if idle` như cũ.
        let done = hc.get(to).ok().is_some_and(|v| {
            v["state"].as_str() == Some("live") && v["status"]["state"].as_str() == Some("done")
        });
        match hc.send(to, &body, !done, false) {
            Ok(v) => {
                m.status = "sent".into();
                m.detail = v["turn"].as_i64().map(|t| format!("turn {t}"));
            }
            Err(e) => {
                m.status = "failed".into();
                m.detail = Some(format!("{e:#}"));
            }
        }
    }
    store.set_message_status(m.id, &m.status, m.detail.as_deref())?;
    Ok(m)
}

/// Trả lời một mục hộp thư bằng cách gõ vào terminal liên quan. Mục `blocked` dùng `force` (trả lời hộp thoại).
pub fn reply(store: &Store, hc: &dyn Hc, inbox_id: i64, text: &str, now: i64) -> Result<()> {
    let Some(item) = store.inbox_item(inbox_id)? else {
        bail!("không có mục hộp thư #{inbox_id}")
    };
    // Chỉ trả lời được câu hỏi/chặn của agent hoặc tin agent gửi cho người dùng; các mục khác chỉ để đóng.
    if !matches!(item.source.as_str(), "blocked" | "message") {
        bail!(
            "mục #{inbox_id} ({}) không phải câu hỏi của agent — dùng `agm done {inbox_id}` để đóng",
            item.source
        );
    }
    if item.resolved_ms.is_some() {
        bail!("mục #{inbox_id} đã được xử lý");
    }
    let Some(term) = item.terminal.as_deref() else {
        bail!("mục #{inbox_id} không gắn với terminal nào để trả lời")
    };
    if term.starts_with("run:") {
        let Some(id) = runs::parse_run_party(term) else {
            bail!("headless run '{term}' cannot read replies");
        };
        bail!(
            "{term} is a headless run and cannot read replies; re-dispatch it with your answer: {} --note \"…\"",
            runs::retake_hint(id)
        );
    }
    if term == "agent" {
        bail!(
            "mục #{inbox_id} do một agent không rõ terminal gửi qua MCP — không có terminal để trả lời; dùng `agm done {inbox_id}` để đóng"
        );
    }
    let res = hc.send(term, text, false, item.source == "blocked");
    store.log_action("user", "reply", term, text, res.is_ok(), now)?;
    res?;
    store.resolve_inbox(inbox_id, Some(text), now)?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct SpawnReq {
    pub account: Option<String>,
    pub template: String,
    pub task: String,
    /// worker | audit | research | … (nhãn agm.role).
    pub role: String,
    pub name: Option<String>,
    pub cwd: Option<String>,
    pub text: Vec<String>,
}

impl SpawnReq {
    fn account_name<'a>(&'a self, cfg: &'a Config) -> &'a str {
        self.account
            .as_deref()
            .or_else(|| cfg.templates.get(&self.template)?.account.as_deref())
            .unwrap_or(crate::config::DEFAULT_ACCOUNT)
    }
}

fn normalize_role(role: &str) -> Result<String> {
    let r = role.trim().to_ascii_lowercase();
    if r.is_empty() {
        bail!("vai trò (role) không được rỗng");
    }
    Ok(r)
}

fn valid_name(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Mọi điều kiện để `spawn` thành công, kiểm trước (không gọi hc). `replacing`: terminal sắp được thay
/// (xoay vòng) — không tính vào max_workers. Trả tên terminal sẽ dùng.
pub fn spawn_precheck(
    store: &Store,
    cfg: &Config,
    req: &SpawnReq,
    replacing: Option<&str>,
    now: i64,
) -> Result<String> {
    if !valid_name(&req.task) {
        bail!(
            "mã việc '{}' không hợp lệ: chỉ a-z 0-9 - _ (tối đa 32)",
            req.task
        );
    }
    if req.template.trim().is_empty() {
        bail!("thiếu template");
    }
    let role = normalize_role(&req.role)?;
    if role == "worker" {
        let workers = store
            .terminals(true)?
            .iter()
            .filter(|t| {
                t.role
                    .as_deref()
                    .map(|r| r.trim().to_ascii_lowercase())
                    .as_deref()
                    == Some("worker")
                    && Some(t.address.as_str()) != replacing
            })
            .count();
        if workers as u32 >= cfg.policy.max_workers {
            bail!(
                "đã có {workers} thợ đang chạy (max_workers = {}); chờ một thợ xong hoặc tăng [policy].max_workers",
                cfg.policy.max_workers
            );
        }
    }
    if let Some(reason) = crate::policy::spawn_blocked_by_budget(store, &req.task)? {
        bail!("{reason}");
    }
    let account = req.account_name(cfg);
    if account != crate::config::DEFAULT_ACCOUNT && !cfg.accounts.contains_key(account) {
        bail!("unknown account: {account}");
    }
    if let Some(reason) =
        crate::policy::spawn_blocked_for_account(store, cfg, &req.template, account, now)?
    {
        return Err(ProviderBlocked(reason).into());
    }
    let name = match &req.name {
        Some(n) => n.clone(),
        None => {
            let prefix = format!("w-{}-", req.task);
            let used = store
                .terminals(false)?
                .iter()
                .filter(|t| t.name.as_deref().is_some_and(|n| n.starts_with(&prefix)))
                .count();
            format!("{prefix}{}", used + 1)
        }
    };
    if !valid_name(&name) {
        bail!(
            "tên terminal '{name}' không hợp lệ (1–32 ký tự a-z 0-9 - _); dùng mã việc ngắn hơn hoặc --name"
        );
    }
    Ok(name)
}

/// Kiểm tra điều kiện mở phiên kế nhiệm cho Claude/Codex (không đòi hỏi `task` hay `template` như OpenCode worker).
#[expect(
    clippy::too_many_arguments,
    reason = "explicit rotation context and policy inputs"
)]
pub fn spawn_successor_precheck(
    store: &Store,
    cfg: &Config,
    task: Option<&str>,
    old_name: Option<&str>,
    old_addr: &str,
    rot_id: i64,
    spec: &LaunchSpec,
    now: i64,
) -> Result<String> {
    if !std::path::Path::new(&spec.cwd).is_dir() {
        bail!("thư mục làm việc '{}' không còn tồn tại", spec.cwd);
    }
    if let Some(task_id) = task
        && let Some(reason) = crate::policy::spawn_blocked_by_budget(store, task_id)?
    {
        bail!("{reason}");
    }
    let old = store.terminal(old_addr)?;
    let account = old
        .as_ref()
        .map_or(crate::config::DEFAULT_ACCOUNT, |t| t.account());
    if let Some(reason) =
        crate::policy::successor_blocked_for_account(store, cfg, &spec.app, account, now)?
    {
        return Err(ProviderBlocked(reason).into());
    }
    let live_names: std::collections::HashSet<String> = store
        .terminals(true)?
        .into_iter()
        .filter_map(|t| t.name)
        .collect();
    let app_tag = if spec.app == "claude-code" {
        "claude"
    } else {
        "codex"
    };
    let base_raw = old_name
        .filter(|n| !n.is_empty())
        .map(|n| n.split("-r").next().unwrap_or(n))
        .unwrap_or(old_addr);
    let sanitized: String = base_raw
        .bytes()
        .map(|b| {
            if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
                b as char
            } else {
                '-'
            }
        })
        .collect();
    let prefix = if sanitized.is_empty() {
        format!("rot-{app_tag}")
    } else {
        sanitized
    };
    for n in 1..=99u32 {
        let suffix = format!("-r{n}");
        let max_prefix = 32usize.saturating_sub(suffix.len());
        let p: String = prefix.chars().take(max_prefix).collect();
        let candidate = format!("{p}{suffix}");
        if valid_name(&candidate) && !live_names.contains(&candidate) {
            return Ok(candidate);
        }
    }
    let fallback = format!("rot-{app_tag}-{rot_id}");
    if valid_name(&fallback) && !live_names.contains(&fallback) {
        return Ok(fallback);
    }
    bail!("không tạo được tên terminal kế nhiệm duy nhất")
}

/// `created_ms` thật của herdr (> 0) cho terminal, đọc qua `hc get`.
fn herdr_created_ms(hc: &dyn Hc, address: &str) -> Option<i64> {
    hc.get(address)
        .ok()
        .map(|v| terminal_row_from(&v).created_ms)
        .filter(|ms| *ms > 0)
}

/// `hc run` không trả `created_ms`: lấy giờ herdr tạo terminal thay vì giờ tick agm (lấy trước khi gọi hc).
/// Chỉ khi `hc get` lỗi hoặc không có giá trị mới dùng `now`.
pub fn stamp_created_ms(hc: &dyn Hc, row: &mut TerminalRow, now: i64) {
    if row.created_ms == 0 {
        row.created_ms = herdr_created_ms(hc, &row.address).unwrap_or(now);
    }
}

/// Nhánh phục hồi sau crash: hàng có thể đến từ store với `created_ms` sai, nên ưu tiên herdr.
pub fn refresh_created_ms(hc: &dyn Hc, row: &mut TerminalRow, now: i64) {
    row.created_ms = herdr_created_ms(hc, &row.address).unwrap_or(if row.created_ms > 0 {
        row.created_ms
    } else {
        now
    });
}

/// Sinh agent qua `hc run --bg --outlive-parent` sau khi kiểm hạn mức. Trả địa chỉ terminal mới.
pub fn spawn(store: &Store, hc: &dyn Hc, cfg: &Config, req: &SpawnReq, now: i64) -> Result<String> {
    Ok(spawn_as(store, hc, cfg, req, &Caller::Agent(None), false, now)?.address)
}

#[derive(Debug)]
pub struct SpawnResult {
    pub address: String,
    pub warnings: Vec<String>,
}

pub fn spawn_as(
    store: &Store,
    hc: &dyn Hc,
    cfg: &Config,
    req: &SpawnReq,
    caller: &Caller,
    ignore_health: bool,
    now: i64,
) -> Result<SpawnResult> {
    let health = check_spawn_health(store, hc, cfg, caller, ignore_health, &req.task, now)?;
    spawn_checked(store, hc, cfg, req, health, now)
}

#[derive(Debug, thiserror::Error)]
#[error("machine busy: {0}")]
pub struct MachineBusy(String);

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct ProviderBlocked(pub(crate) String);

pub(crate) struct SpawnHealth {
    actor: String,
    warnings: Vec<String>,
}

impl SpawnHealth {
    pub(crate) fn record_warnings(&self, store: &Store, target: &str, now: i64) -> Result<()> {
        if !self.warnings.is_empty() {
            store.log_action(
                &self.actor,
                "spawn_cpu_warn",
                target,
                &self.warnings.join(", "),
                true,
                now,
            )?;
        }
        Ok(())
    }

    pub(crate) fn detail(&self, mut detail: String) -> String {
        if !self.warnings.is_empty() {
            detail.push_str("; warn: ");
            detail.push_str(&self.warnings.join(", "));
        }
        detail
    }
}

pub(crate) fn check_spawn_health(
    store: &Store,
    hc: &dyn Hc,
    cfg: &Config,
    caller: &Caller,
    ignore_health: bool,
    target: &str,
    now: i64,
) -> Result<SpawnHealth> {
    let health = hc.health_probe().check(&cfg.policy);
    let actor = caller_name(caller);
    if health.is_busy() && !(ignore_health && matches!(caller, Caller::User { .. })) {
        let error = MachineBusy(health.busy.join(", "));
        store.log_action(&actor, "spawn_busy", target, &error.to_string(), false, now)?;
        return Err(error.into());
    }
    Ok(SpawnHealth {
        actor,
        warnings: health.warnings,
    })
}

pub(crate) fn apply_run_account(spec: &mut RunSpec, cfg: &Config, account: &str) -> Result<()> {
    if account == crate::config::DEFAULT_ACCOUNT {
        return Ok(());
    }
    let acct = cfg
        .accounts
        .get(account)
        .with_context(|| format!("unknown account: {account}"))?;
    spec.labels.insert("agm.account".into(), account.into());
    if acct.env == crate::config::AccountEnv::Wsl {
        let distro = acct.distro.as_deref().context("missing WSL distro")?;
        if let Some(app) = crate::hc::app_from_argv(&spec.argv) {
            spec.labels.insert("agm.app".into(), app);
        }
        let cwd = crate::wsl::win_to_wsl_path(spec.cwd.as_deref().unwrap_or("/tmp"))
            .context("invalid WSL working directory")?;
        if cfg!(windows) {
            spec.cwd = crate::wsl::wsl_to_win_path(distro, &cwd);
            anyhow::ensure!(spec.cwd.is_some(), "invalid WSL working directory");
        }
        spec.argv = crate::wsl::build_wsl_spawn_argv(
            &std::env::current_exe()?.to_string_lossy(),
            distro,
            &cwd,
            account,
            std::mem::take(&mut spec.argv),
        );
    }
    Ok(())
}

pub(crate) fn spawn_checked(
    store: &Store,
    hc: &dyn Hc,
    cfg: &Config,
    req: &SpawnReq,
    health: SpawnHealth,
    now: i64,
) -> Result<SpawnResult> {
    let name = spawn_precheck(store, cfg, req, None, now)?;
    let role = normalize_role(&req.role)?;
    let listed = hc
        .templates()
        .map(|ts| ts.iter().any(|t| t["name"].as_str() == Some(&req.template)))
        .unwrap_or(false);
    let on_disk = crate::hc::load_template(&req.template).is_ok();
    let is_template = listed || on_disk;
    let mut argv = vec![req.template.clone()];
    if is_template {
        if !req.text.is_empty() {
            argv.push(req.text.join(" "));
        }
    } else {
        argv.extend(req.text.iter().cloned());
    }
    let mut spec = RunSpec {
        argv,
        name: Some(name.clone()),
        cwd: req.cwd.clone(),
        labels: [
            ("agm.task".to_string(), req.task.clone()),
            ("agm.role".to_string(), role.clone()),
        ]
        .into(),
    };
    let mut brief = None;
    let account = req.account_name(cfg);
    let wsl = cfg
        .accounts
        .get(account)
        .is_some_and(|a| a.env == crate::config::AccountEnv::Wsl);
    if wsl && is_template {
        let template = crate::hc::load_template(&req.template)?;
        spec.argv = template.argv;
        brief = Some((
            format!("{}\n\n{}", template.body, req.text.join(" ")),
            crate::hc::app_from_argv(&spec.argv),
        ));
    }
    apply_run_account(&mut spec, cfg, account)?;
    let res = match hc.run(&spec) {
        Err(e) if !wsl && cfg!(windows) && is_template && crate::hc::is_missing_sh(&e) => {
            let template = crate::hc::load_template(&req.template)?;
            let direct = RunSpec {
                argv: template.argv,
                ..spec.clone()
            };
            brief = Some((
                format!("{}\n\n{}", template.body, req.text.join(" ")),
                crate::hc::app_from_argv(&direct.argv),
            ));
            hc.run(&direct)
        }
        other => other,
    };
    store.log_action(
        "agm",
        "spawn",
        &name,
        &health.detail(format!("{} task={} role={role}", req.template, req.task)),
        res.is_ok(),
        now,
    )?;
    health.record_warnings(store, &name, now)?;
    let v = res?;
    let mut row = terminal_row_from(&v);
    if row.address.is_empty() {
        bail!("hc run không trả địa chỉ terminal: {v}");
    }
    row.labels.extend(spec.labels);
    row.template = Some(req.template.clone());
    row.task.get_or_insert(req.task.clone());
    row.role.get_or_insert(role);
    stamp_created_ms(hc, &mut row, now);
    store.upsert_terminal(&row)?;
    if let Some((brief, app)) = brief {
        send_spawn_brief(store, hc, &row.address, &brief, app.as_deref(), now)?;
    }
    Ok(SpawnResult {
        address: row.address,
        warnings: health.warnings,
    })
}

/// Verify a successor's brief transport before rotation is allowed to kill anything.
/// Unknown programs fail closed; OpenCode accepts an explicit --prompt argument.
pub fn prepare_rotation_spawn(hc: &dyn Hc, req: &mut SpawnReq) -> Result<()> {
    let listed = hc
        .templates()
        .map(|ts| ts.iter().any(|t| t["name"].as_str() == Some(&req.template)))
        .unwrap_or(false);
    if listed {
        if cfg!(windows) {
            // `hc run <template>` cần đường dự phòng `sh` trên Windows, nên phải đọc được command:.
            crate::hc::load_template(&req.template)?;
        }
        return Ok(());
    }
    // Đường dự phòng: template có trên đĩa và parse được command:.
    if crate::hc::load_template(&req.template).is_ok() {
        return Ok(());
    }
    if crate::hc::app_from_argv(std::slice::from_ref(&req.template)).as_deref() == Some("opencode")
    {
        req.text = vec!["--prompt".into(), req.text.join(" ")];
        return Ok(());
    }
    bail!(
        "không xác minh được template hoặc cách nhận brief của '{}'",
        req.template
    )
}

/// Mã thoát CLI khi terminal đã mở nhưng brief chưa tới: script giao việc không được
/// dọn worktree (thợ đang chạy trong đó) và cũng không được spawn lại (sẽ sinh trùng thợ).
pub const EXIT_BRIEF_UNDELIVERED: u8 = 3;

/// `agm spawn` đã mở terminal nhưng không gửi được brief template; brief nằm trong hộp thư.
#[derive(Debug)]
pub struct BriefUndelivered {
    pub address: String,
    pub detail: String,
}

impl std::fmt::Display for BriefUndelivered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "đã mở terminal {} nhưng chưa gửi được brief ({}); terminal vẫn chạy — gửi brief trong mục hộp thư brief_failed, không mở thêm phiên",
            self.address, self.detail
        )
    }
}

impl std::error::Error for BriefUndelivered {}

/// Mã thoát khi quyết định là `requires_human` / `hard_prohibited` (agent đọc mã, không đọc câu chữ).
pub const EXIT_APPROVAL_REQUIRES_HUMAN: u8 = 5;
pub const EXIT_APPROVAL_HARD_PROHIBITED: u8 = 6;

/// `agm approval check` đã in JSON nhưng hành động không được tự duyệt; `exit_code` ánh xạ 5/6.
#[derive(Debug)]
pub struct ApprovalRefused {
    pub decision: ApprovalDecision,
    pub action: String,
    pub source: String,
}

impl std::fmt::Display for ApprovalRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.decision {
            ApprovalDecision::HardProhibited => write!(
                f,
                "hành động {} bị cấm (hard-prohibited), luôn cần người",
                self.action
            ),
            _ => write!(
                f,
                "cần người duyệt hành động {} (nguồn: {})",
                self.action, self.source
            ),
        }
    }
}

impl std::error::Error for ApprovalRefused {}

/// Mã thoát cho lỗi CLI: `EXIT_BRIEF_UNDELIVERED` nếu là `BriefUndelivered` (kể cả đã bọc context),
/// 5/6 cho `ApprovalRefused`, còn lại 1.
pub fn exit_code(err: &anyhow::Error) -> u8 {
    if err.downcast_ref::<BriefUndelivered>().is_some() {
        return EXIT_BRIEF_UNDELIVERED;
    }
    if let Some(refused) = err.downcast_ref::<ApprovalRefused>() {
        return match refused.decision {
            // Err chứa `Allowed` là trường hợp bọc nhầm: không bao giờ được thoát 0 như lệnh thành công.
            ApprovalDecision::Allowed => 1,
            ApprovalDecision::RequiresHuman => EXIT_APPROVAL_REQUIRES_HUMAN,
            ApprovalDecision::HardProhibited => EXIT_APPROVAL_HARD_PROHIBITED,
        };
    }
    1
}

fn send_spawn_brief(
    store: &Store,
    hc: &dyn Hc,
    address: &str,
    brief: &str,
    app: Option<&str>,
    now: i64,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut detail = "agent chưa sẵn sàng".to_string();
    loop {
        match hc.get(address) {
            Ok(v)
                if v["state"].as_str() == Some("live")
                    && app.is_some_and(|a| v["status"]["app"].as_str() == Some(a))
                    && matches!(v["status"]["state"].as_str(), Some("idle" | "done")) =>
            {
                match hc.send(
                    address,
                    brief,
                    v["status"]["state"].as_str() != Some("done"),
                    false,
                ) {
                    Ok(_) => {
                        store.log_action(
                            "agm",
                            "spawn_brief",
                            address,
                            "đã gửi brief template",
                            true,
                            now,
                        )?;
                        return Ok(());
                    }
                    Err(e) => detail = format!("{e:#}"),
                }
            }
            Ok(v) if v["state"].as_str() == Some("finished") => {
                detail = "terminal đã kết thúc trước khi nhận brief".into();
                break;
            }
            Err(e) => detail = format!("{e:#}"),
            _ => {}
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    store.open_inbox(
        Some(address),
        "spawn",
        Some("brief_failed"),
        &format!("Chưa gửi được brief template: {detail}\n\n{brief}"),
        now,
    )?;
    store.log_action("agm", "spawn_brief", address, &detail, false, now)?;
    Err(BriefUndelivered {
        address: address.to_string(),
        detail,
    }
    .into())
}

/// Kiểm quyền kill/ngắt theo quy tắc của người dùng; từ chối thì ghi nhật ký và chuyển đề nghị vào hộp thư.
/// Agent/tự động: **danh sách trắng** — chỉ app OpenCode đã xác định; không rõ app → từ chối.
fn authorize(
    store: &Store,
    hc: &dyn Hc,
    caller: &Caller,
    target: &str,
    verb: &str,
    now: i64,
) -> Result<()> {
    let is_run = matches!(caller, Caller::Agent(Some(name)) if name.starts_with("run:"));
    let fresh = if is_run { None } else { fresh_app(hc, target) };
    let fresh_shown = fresh.as_deref().unwrap_or("không rõ app");
    let who = caller_name(caller);
    let refusal = match caller {
        Caller::User { confirmed: false } => Some("cần xác nhận (trả lời y)".to_string()),
        Caller::User { confirmed: true } => None,
        Caller::Agent(_) if is_run => Some(format!("headless runs may not {verb} any terminal")),
        // Agent: chỉ dựa vào phân loại mới từ `hc get`; app đã lưu không được cấp quyền.
        Caller::Agent(_) => match fresh.as_deref() {
            Some(a) if AGENT_KILLABLE_APPS.contains(&a) => None,
            Some(a) if PROTECTED_APPS.contains(&a) => {
                Some(format!("chỉ người dùng được {verb} phiên {fresh_shown}"))
            }
            Some(_) => Some(format!(
                "chỉ người dùng được {verb} {target} ({fresh_shown}); agent chỉ dừng được thợ OpenCode"
            )),
            None => Some(format!(
                "chỉ người dùng được {verb} {target} (không xác định được app hiện tại qua hc); agent chỉ dừng được thợ OpenCode"
            )),
        },
    };
    if let Some(reason) = refusal {
        store.log_action(
            &who,
            verb,
            target,
            &format!("từ chối: {reason}"),
            false,
            now,
        )?;
        if matches!(caller, Caller::Agent(_)) {
            let app = if is_run {
                None
            } else {
                fresh.or_else(|| stored_app(store, target))
            };
            let shown = app.as_deref().unwrap_or("không rõ app");
            store.open_inbox(
                Some(target),
                "request",
                Some(verb),
                &format!("{who} đề nghị {verb} {target} ({shown})"),
                now,
            )?;
        }
        bail!("{reason}");
    }
    Ok(())
}

/// Bật `managed=1` + lưu `LaunchSpec` sau khi kiểm tra nghiêm ngặt người gọi (chỉ User đã xác nhận `y`).
pub fn set_managed_launch(
    store: &Store,
    caller: &Caller,
    target: &str,
    spec: &LaunchSpec,
    now: i64,
) -> Result<()> {
    let who = caller_name(caller);
    let detail = format!(
        "exe={}, args={:?}, cwd={}",
        spec.executable, spec.argv, spec.cwd
    );
    match caller {
        Caller::User { confirmed: true } => {
            let json = spec.to_json()?;
            store.set_terminal_launch(target, true, Some(&json))?;
            store.log_action(&who, "manage", target, &detail, true, now)?;
            Ok(())
        }
        Caller::User { confirmed: false } => {
            store.log_action(&who, "manage", target, "chưa xác nhận", false, now)?;
            bail!("chưa xác nhận bật quản lý cho {target}");
        }
        Caller::Agent(_) => {
            let reason =
                format!("chỉ người dùng ở terminal mới được bật quản lý `agm manage` cho {target}");
            store.log_action(
                &who,
                "manage",
                target,
                &format!("từ chối: {reason}"),
                false,
                now,
            )?;
            store.open_inbox(
                Some(target),
                "request",
                Some("manage"),
                &format!("{who} đề nghị bật quản lý {target} ({detail})"),
                now,
            )?;
            bail!("{reason}");
        }
    }
}

pub fn kill(store: &Store, hc: &dyn Hc, caller: &Caller, target: &str, now: i64) -> Result<()> {
    authorize(store, hc, caller, target, "kill", now)?;
    let res = hc.kill(target);
    store.log_action(&caller_name(caller), "kill", target, "", res.is_ok(), now)?;
    res
}

pub fn interrupt(
    store: &Store,
    hc: &dyn Hc,
    caller: &Caller,
    target: &str,
    now: i64,
) -> Result<()> {
    authorize(store, hc, caller, target, "interrupt", now)?;
    let res = hc.interrupt(target);
    store.log_action(
        &caller_name(caller),
        "interrupt",
        target,
        "",
        res.is_ok(),
        now,
    )?;
    res
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CleanupCandidate {
    pub rotation_id: i64,
    pub old_terminal: String,
    pub old_name: Option<String>,
    pub old_app: Option<String>,
    pub old_live: bool,
    pub new_terminal: Option<String>,
    pub new_live: bool,
    pub handoff_path: Option<String>,
    pub old_created_ms: i64,
    pub new_created_ms: Option<i64>,
    pub old_session: Option<i64>,
    pub new_session: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct CleanupReport {
    pub done: usize,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
}

/// Danh sách phiên nguồn đã `handed_off` đủ điều kiện dọn thủ công:
/// 1) `old live` + phiên kế nhiệm đã `linked` & `live`, hoặc 2) `old` đã thoát (`finished`).
pub fn eligible_cleanups(store: &Store) -> Result<Vec<CleanupCandidate>> {
    let mut stmt = store.conn().prepare(
        "SELECT r.id, o.address, o.name, o.app, o.state, r.new_terminal, n.state, n.session, r.handoff_path,
                o.created_ms, n.created_ms, o.session
         FROM rotations r
         JOIN terminals o ON o.address = r.old_terminal
         LEFT JOIN terminals n ON n.address = r.new_terminal
         WHERE r.state = 'done'
           AND o.handoff_state = 'handed_off'
           AND o.state != 'removed'
         ORDER BY r.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let old_state: String = r.get(4)?;
            let new_state: Option<String> = r.get(6)?;
            let new_sess: Option<i64> = r.get(7)?;
            Ok((
                CleanupCandidate {
                    rotation_id: r.get(0)?,
                    old_terminal: r.get(1)?,
                    old_name: r.get(2)?,
                    old_app: r.get(3)?,
                    old_live: old_state == "live",
                    new_terminal: r.get(5)?,
                    new_live: new_state.as_deref() == Some("live") && new_sess.is_some(),
                    handoff_path: r.get(8)?,
                    old_created_ms: r.get(9)?,
                    new_created_ms: r.get(10)?,
                    old_session: r.get(11)?,
                    new_session: new_sess,
                },
                new_state,
                new_sess,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(c, _, _)| !c.old_live || c.new_live)
        .map(|(c, _, _)| c)
        .collect())
}

/// Require explicit live/finished state and the same known app, creation identity and cwd.
fn fresh_cleanup_terminal(
    hc: &dyn Hc,
    expected: &crate::store::TerminalRow,
) -> Result<crate::store::TerminalRow> {
    let value = hc.get(&expected.address)?;
    let fresh = terminal_row_from(&value);
    if !matches!(value["state"].as_str(), Some("live" | "finished"))
        || fresh.address != expected.address
        || expected.app.as_deref().is_none_or(str::is_empty)
        || fresh.app != expected.app
        || expected.created_ms <= 0
        || fresh.created_ms != expected.created_ms
        || expected.cwd.as_deref().is_some_and(|cwd| {
            fresh.cwd.as_deref().is_none_or(|current| {
                crate::correlate::norm_cwd(current) != crate::correlate::norm_cwd(cwd)
            })
        })
    {
        bail!(
            "không xác minh được danh tính hiện tại của {}",
            expected.address
        );
    }
    Ok(fresh)
}

fn record_cleanup(store: &Store, address: &str, detail: &str, now: i64) -> Result<()> {
    store.remove_terminal(address)?;
    store.resolve_inbox_for_terminal(address, "rotation", now)?;
    store.resolve_inbox_for_terminal(address, "context", now)?;
    store.log_action("user", "cleanup", address, detail, true, now)
}

/// Thực thi dọn dẹp cho danh sách đã đóng băng, chỉ chấp nhận `Caller::User { confirmed: true }`.
/// Kiểm tra lại từng mục sát lúc thao tác; luôn giữ lịch sử `sessions`/`usage`/`rotations` và tệp handoff.
pub fn execute_cleanup_batch(
    store: &Store,
    hc: &dyn Hc,
    caller: &Caller,
    items: &[CleanupCandidate],
    now: i64,
) -> Result<CleanupReport> {
    if !matches!(caller, Caller::User { confirmed: true }) {
        bail!("dọn dẹp phiên chỉ dành cho người dùng đã xác nhận");
    }
    let mut report = CleanupReport::default();
    for item in items {
        let unchanged: bool = store.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM rotations
             WHERE id = ?1 AND old_terminal = ?2 AND new_terminal IS ?3
               AND app IS ?4 AND state = 'done')",
            rusqlite::params![
                item.rotation_id,
                item.old_terminal,
                item.new_terminal,
                item.old_app
            ],
            |row| row.get(0),
        )?;
        if !unchanged || item.new_terminal.as_deref() == Some(&item.old_terminal) {
            report.skipped.push(format!(
                "{}: quan hệ bàn giao đã thay đổi",
                item.old_terminal
            ));
            continue;
        }
        let Some(old_row) = store.terminal(&item.old_terminal)? else {
            report
                .skipped
                .push(format!("{}: không còn thấy terminal", item.old_terminal));
            continue;
        };
        if old_row.handoff_state != "handed_off" || old_row.state == "removed" {
            report.skipped.push(format!(
                "{}: không còn ở trạng thái chờ dọn",
                item.old_terminal
            ));
            continue;
        }
        if old_row.created_ms != item.old_created_ms || old_row.session != item.old_session {
            report.skipped.push(format!(
                "{}: danh tính nguồn đã đổi từ lúc chọn",
                item.old_terminal
            ));
            continue;
        }
        if old_row.state == "live" {
            let successor = match item
                .new_terminal
                .as_deref()
                .map(|a| store.terminal(a))
                .transpose()?
                .flatten()
            {
                Some(nt)
                    if nt.state == "live"
                        && nt.session.is_some()
                        && nt.app == item.old_app
                        && Some(nt.created_ms) == item.new_created_ms
                        && nt.session == item.new_session =>
                {
                    nt
                }
                _ => {
                    report.skipped.push(format!(
                        "{}: phiên kế nhiệm không còn live hoặc chưa ghép",
                        item.old_terminal
                    ));
                    continue;
                }
            };
            if old_row.app != item.old_app {
                report
                    .skipped
                    .push(format!("{}: app nguồn đã thay đổi", item.old_terminal));
                continue;
            }
            match fresh_cleanup_terminal(hc, &successor) {
                Ok(fresh) if fresh.state == "live" => {}
                _ => {
                    report.skipped.push(format!(
                        "{}: không xác minh được phiên kế nhiệm còn live",
                        item.old_terminal
                    ));
                    continue;
                }
            }
            let fresh = match fresh_cleanup_terminal(hc, &old_row) {
                Ok(fresh) => fresh,
                Err(e) => {
                    report.skipped.push(format!("{}: {e:#}", item.old_terminal));
                    continue;
                }
            };
            if fresh.state == "finished" {
                let result = store
                    .finish_terminal(&item.old_terminal, fresh.exit_code, now)
                    .and_then(|()| {
                        record_cleanup(store, &item.old_terminal, "old freshly finished", now)
                    });
                match result {
                    Ok(()) => report.done += 1,
                    Err(e) => report.errors.push(format!("{}: {e:#}", item.old_terminal)),
                }
                continue;
            }
            // Caller was explicitly confirmed above; kill immediately after identity checks,
            // without a second lookup that could silently fall back to stale database state.
            let result = hc.kill(&item.old_terminal);
            if let Err(e) = store.log_action(
                "user",
                "kill",
                &item.old_terminal,
                "cleanup",
                result.is_ok(),
                now,
            ) {
                report.errors.push(format!(
                    "{}: lỗi ghi nhật ký kill: {e:#}",
                    item.old_terminal
                ));
            }
            match result {
                Ok(()) => {
                    let tracked = store
                        .finish_terminal(&item.old_terminal, None, now)
                        .and_then(|()| {
                            record_cleanup(
                                store,
                                &item.old_terminal,
                                "old killed after handoff",
                                now,
                            )
                        });
                    match tracked {
                        Ok(()) => report.done += 1,
                        Err(e) => report.errors.push(format!(
                            "{}: đã kill nhưng lỗi ghi nhận: {e:#}",
                            item.old_terminal
                        )),
                    }
                }
                Err(e) => report.errors.push(format!("{}: {e:#}", item.old_terminal)),
            }
        } else if old_row.state == "finished" {
            // Nhánh old exited: dọn bản ghi terminal và đóng inbox liên quan, không gọi hc.
            match record_cleanup(store, &item.old_terminal, "old exited", now) {
                Ok(()) => report.done += 1,
                Err(e) => report.errors.push(format!("{}: {e:#}", item.old_terminal)),
            }
        } else {
            report.skipped.push(format!(
                "{}: trạng thái nguồn không xác định",
                item.old_terminal
            ));
        }
    }
    Ok(report)
}
