use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::{Source, Usage};

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Billing {
    Subscription,
    Api,
}

#[derive(Deserialize, Debug)]
pub struct ProviderCfg {
    pub billing: Billing,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
}

impl Price {
    pub const FREE: Price = Price {
        input: 0.0,
        cache_read: 0.0,
        cache_write: 0.0,
        output: 0.0,
    };
}

/// Reasoning-effort levels; agy appends one to its model ids (`gemini-4-argon-high`).
pub const EFFORT_LEVELS: [&str; 7] = [
    "minimal", "low", "medium", "high", "xhigh", "max", "thinking",
];

#[derive(Deserialize)]
struct PriceTable {
    prices: BTreeMap<String, Price>,
}

/// Built-in list prices (`assets/prices.toml`), always available even when the user has a providers.toml.
pub fn builtin_prices() -> &'static BTreeMap<String, Price> {
    static TABLE: std::sync::OnceLock<BTreeMap<String, Price>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        match toml::from_str::<PriceTable>(include_str!("../assets/prices.toml")) {
            Ok(table) => table.prices,
            Err(err) => {
                // Unknown prices stay unknown. Explicit user prices still take precedence.
                eprintln!("agm: invalid embedded prices.toml, list prices unavailable: {err}");
                BTreeMap::new()
            }
        }
    })
}

/// Ids to try for a logged model name, most specific first: as logged, without the OpenCode provider, without a
/// date suffix (`claude-haiku-4-5-20251001`), without an agy effort suffix (`claude-opus-5-5-high`).
pub fn model_id_candidates(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: &str| {
        if !s.is_empty() && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    let bare = split_provider(name).map_or(name, |(_, id)| id);
    for base in [name, bare] {
        push(base);
        let undated = match base.rsplit_once('-') {
            Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) => {
                head
            }
            _ => base,
        };
        push(undated);
        if let Some((head, level)) = undated.rsplit_once('-')
            && EFFORT_LEVELS.contains(&level)
        {
            push(head);
        }
    }
    out
}

#[derive(Deserialize, Debug)]
pub struct ModelCfg {
    pub provider: String,
    pub context_window: Option<u64>,
    pub price: Option<Price>,
}

/// Skill catalog roots served over MCP (`[skills]`).
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SkillsCfg {
    pub paths: Vec<String>,
    /// Serve the embedded `agm-*` protocol skills (default on).
    pub builtin: bool,
}

impl Default for SkillsCfg {
    fn default() -> Self {
        SkillsCfg {
            paths: Vec::new(),
            builtin: true,
        }
    }
}

impl SkillsCfg {
    /// Relative paths parse here but are skipped (with a warning) by the scanner.
    pub fn validate(&self) -> Result<()> {
        for path in &self.paths {
            if path.trim().is_empty() {
                anyhow::bail!("skills.paths entries must not be blank");
            }
        }
        Ok(())
    }
}

/// Account used when none is configured, and the local Windows environment.
pub const DEFAULT_ACCOUNT: &str = "win";

/// Tools an account may declare (`[accounts.<name>].tools`).
const ACCOUNT_TOOLS: [&str; 4] = ["agy", "codex", "claude", "opencode"];

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccountEnv {
    Windows,
    Wsl,
}

fn default_account_tools() -> Vec<String> {
    ACCOUNT_TOOLS.iter().map(|tool| tool.to_string()).collect()
}

/// One spawn environment (a local Windows account or a WSL distro) (`[accounts.<name>]`).
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AccountCfg {
    pub env: AccountEnv,
    #[serde(default)]
    pub distro: Option<String>,
    #[serde(default)]
    pub home: Option<String>,
    #[serde(default)]
    pub agy_dir: Option<String>,
    #[serde(default)]
    pub codex_dir: Option<String>,
    #[serde(default = "default_account_tools")]
    pub tools: Vec<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

fn valid_account_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn validate_accounts(accounts: &BTreeMap<String, AccountCfg>) -> Result<()> {
    for (name, account) in accounts {
        if !valid_account_name(name) {
            anyhow::bail!(
                "accounts.{name}: names must be 1-32 chars of [a-z0-9-], starting with a letter or digit"
            );
        }
        if account.tools.is_empty() {
            anyhow::bail!("accounts.{name}.tools must not be empty");
        }
        for (index, tool) in account.tools.iter().enumerate() {
            if !ACCOUNT_TOOLS.contains(&tool.as_str()) {
                anyhow::bail!("accounts.{name}.tools: unknown tool {tool:?}");
            }
            if account.tools[..index].contains(tool) {
                anyhow::bail!("accounts.{name}.tools: duplicate tool {tool:?}");
            }
        }
        match account.env {
            AccountEnv::Windows => {
                if account.distro.is_some() {
                    anyhow::bail!("accounts.{name}.distro must not be set when env = \"windows\"");
                }
            }
            AccountEnv::Wsl => {
                anyhow::ensure!(
                    name != DEFAULT_ACCOUNT,
                    "accounts.win is reserved for local tools"
                );
                let distro = account.distro.as_deref().unwrap_or_default();
                if distro.is_empty() {
                    anyhow::bail!("accounts.{name}.distro is required when env = \"wsl\"");
                }
                if !crate::wsl::valid_distro(distro) {
                    anyhow::bail!("accounts.{name}.distro = {distro:?} contains unsafe characters");
                }
                if let Some(home) = &account.home
                    && !crate::wsl::safe_linux_path(home)
                {
                    anyhow::bail!(
                        "accounts.{name}.home = {home:?} must be an absolute Linux path without '..' or control characters"
                    );
                }
            }
        }
    }
    Ok(())
}

/// Template → quota-provider mapping used by the provider hard block (`[templates."<name>"]`).
#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TemplateCfg {
    pub provider: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
}

fn validate_templates(
    templates: &BTreeMap<String, TemplateCfg>,
    accounts: &BTreeMap<String, AccountCfg>,
) -> Result<()> {
    for (name, template) in templates {
        if let Some(provider) = &template.provider
            && (provider.trim().is_empty() || provider.chars().any(char::is_whitespace))
        {
            anyhow::bail!(
                "templates.{name}.provider = {provider:?} must be non-blank with no whitespace"
            );
        }
        if let Some(account) = &template.account {
            if !valid_account_name(account) {
                anyhow::bail!("templates.{name}.account = {account:?} is not a valid account name");
            }
            if account != DEFAULT_ACCOUNT && !accounts.contains_key(account) {
                anyhow::bail!(
                    "templates.{name}.account = {account:?} is not declared in [accounts]"
                );
            }
        }
    }
    Ok(())
}

/// TUI message window: rows older than `messages_max_age_h` hours are hidden (`0` = never hide).
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TuiCfg {
    pub messages_max_age_h: u64,
}

impl Default for TuiCfg {
    fn default() -> Self {
        TuiCfg {
            messages_max_age_h: 72,
        }
    }
}

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderCfg>,
    #[serde(default)]
    pub models: BTreeMap<String, ModelCfg>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub workflow: WorkflowCfg,
    #[serde(default)]
    pub branches: BranchesCfg,
    #[serde(default)]
    pub tui: TuiCfg,
    #[serde(default)]
    pub skills: SkillsCfg,
    #[serde(default)]
    pub templates: BTreeMap<String, TemplateCfg>,
    #[serde(default)]
    pub accounts: BTreeMap<String, AccountCfg>,
    /// Danh mục model OpenCode (chỉ đọc, cache trong tiến trình). Không nằm trong providers.toml.
    #[serde(skip)]
    pub opencode_models: Option<crate::opencode_models::ModelCatalog>,
}

/// Hành động luôn cần người duyệt, dù `[policy].delegated_actions` hay grant còn hiệu lực có ghi.
pub const HARD_PROHIBITED_ACTIONS: [&str; 10] = [
    "merge",
    "push",
    "deploy",
    "enable_extra_usage",
    "raise_quota",
    "change_billing",
    "kill_claude",
    "kill_codex",
    "change_harness",
    "grant_extension",
];

/// Ngưỡng và hạn mức cho policy (ngân sách, cảnh báo ngữ cảnh, xoay vòng thợ).
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// User-approved actions that agents may execute without a human prompt.
    #[serde(default)]
    pub delegated_actions: Vec<String>,
    /// Số thợ (nhãn agm.role=worker) sống cùng lúc tối đa.
    pub max_workers: u32,
    /// Tên terminal quản lý nhận cảnh báo; None = chỉ hộp thư người dùng.
    pub manager: Option<String>,
    /// % ngữ cảnh: cảnh báo.
    pub ctx_warn: f64,
    /// % ngữ cảnh: xoay vòng phiên.
    pub ctx_rotate: f64,
    /// % ngữ cảnh: cảnh báo cho phiên Claude Code/Codex (thay `ctx_warn`).
    pub interactive_ctx_warn: f64,
    /// % ngữ cảnh: xoay vòng phiên Claude Code/Codex (thay `ctx_rotate`).
    pub interactive_ctx_rotate: f64,
    /// Phút chờ agent bàn giao trước khi bỏ cuộc và báo người dùng.
    pub handoff_timeout_min: u64,
    /// Phút chờ tài nguyên để mở phiên kế nhiệm trước khi chuyển `needs_attention`.
    pub spawn_wait_max_min: u64,
    /// Minutes to wait for a blocked provider before requiring attention. Zero disables the deadline.
    pub provider_wait_max_min: u64,
    /// Phút chờ ghép phiên kế nhiệm trước khi chuyển `needs_attention`.
    pub link_timeout_min: u64,
    /// Số tháng dương lịch gần nhất cho thống kê & backfill mặc định.
    pub stats_months: u32,
    /// Phút giữa hai lần daemon đọc hạn mức agy (`agy --print /usage`); 0 = tắt.
    pub agy_quota_poll_min: u64,
    /// Phút coi dữ liệu hạn mức gói là cũ (quota stale); 0 → mặc định 60.
    #[serde(default = "default_quota_stale_min")]
    pub quota_stale_min: u64,
    /// Days after which a quota pair is hidden. Zero keeps all pairs visible.
    pub quota_retire_days: u64,
    /// Quota providers hidden from views and skipped by active pollers/refreshes.
    #[serde(default)]
    pub disabled_quota_providers: Vec<String>,
    /// Block template spawns when a mapped provider's block budget has stale or missing quota.
    pub block_on_stale_quota: bool,
    /// Phút giữa hai lần daemon đọc hạn mức Codex (`codex app-server`); 0 = tắt.
    #[serde(default = "default_codex_quota_poll_min")]
    pub codex_quota_poll_min: u64,
    /// Phút giữa hai lần daemon đọc hạn mức OpenCode Go (`opencode api …/usage/limits`); 0 = tắt.
    #[serde(default = "default_opencode_quota_poll_min")]
    pub opencode_quota_poll_min: u64,
    /// RAM đã dùng tối đa (%): từ đó từ chối spawn. None = tắt kiểm tra RAM.
    pub spawn_max_ram_pct: Option<f64>,
    /// CPU trung bình (%) chỉ để cảnh báo, không bao giờ chặn spawn. None = tắt cảnh báo CPU.
    pub spawn_warn_cpu_pct: Option<f64>,
    /// Số lần đo CPU (1..=30) trước khi lấy trung bình.
    pub spawn_cpu_samples: u32,
    /// Khoảng cách giữa hai lần đo CPU (ms), tối thiểu là `MINIMUM_CPU_UPDATE_INTERVAL`.
    pub spawn_cpu_interval_ms: u64,
    /// Dung lượng trống tối thiểu mỗi ổ đĩa (GB): từ đó từ chối spawn. None = tắt kiểm tra đĩa.
    pub spawn_min_free_disk_gb: Option<f64>,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            max_workers: 3,
            delegated_actions: Vec::new(),
            manager: None,
            ctx_warn: 50.0,
            ctx_rotate: 70.0,
            interactive_ctx_warn: 40.0,
            interactive_ctx_rotate: 50.0,
            handoff_timeout_min: 10,
            spawn_wait_max_min: 30,
            provider_wait_max_min: 0,
            link_timeout_min: 5,
            stats_months: 4,
            agy_quota_poll_min: 15,
            quota_stale_min: 60,
            quota_retire_days: 14,
            disabled_quota_providers: Vec::new(),
            block_on_stale_quota: false,
            codex_quota_poll_min: 15,
            opencode_quota_poll_min: 15,
            spawn_max_ram_pct: Some(95.0),
            spawn_warn_cpu_pct: Some(95.0),
            spawn_cpu_samples: 5,
            spawn_cpu_interval_ms: 1000,
            spawn_min_free_disk_gb: None,
        }
    }
}

impl Policy {
    /// Ngưỡng `(cảnh báo, xoay vòng)` theo app: Claude Code/Codex dùng cặp `interactive_*`,
    /// còn lại (thợ OpenCode, shell, app chưa rõ) dùng `ctx_warn`/`ctx_rotate` chung.
    pub fn ctx_thresholds(&self, app: Option<&str>) -> (f64, f64) {
        match app {
            Some("claude-code" | "codex") => {
                (self.interactive_ctx_warn, self.interactive_ctx_rotate)
            }
            _ => (self.ctx_warn, self.ctx_rotate),
        }
    }

    /// Exact-match check for whether active polling and quota display are disabled for `provider`.
    pub fn quota_disabled(&self, provider: &str) -> bool {
        self.disabled_quota_providers
            .iter()
            .any(|entry| entry == provider)
    }

    /// Each threshold must be finite and in (0, 100], and warn ≤ rotate in each pair. Otherwise the daemon
    /// would start a rotation at `rotate` and cancel it below `warn` on every tick, or never act at all.
    pub fn validate(&self) -> Result<()> {
        if self.spawn_wait_max_min == 0 {
            anyhow::bail!("spawn_wait_max_min must be >= 1");
        }
        validate_disabled_quota_providers(&self.disabled_quota_providers)?;
        for entry in &self.delegated_actions {
            let normalized = crate::actions::normalize_action(entry);
            if normalized.is_empty() {
                anyhow::bail!("delegated_actions entries must not be empty (got {entry:?})");
            }
            if HARD_PROHIBITED_ACTIONS.contains(&normalized.as_str()) {
                anyhow::bail!(
                    "delegated_actions: '{normalized}' is hard-prohibited and can never be delegated"
                );
            }
        }
        for (warn_key, warn, rotate_key, rotate) in [
            ("ctx_warn", self.ctx_warn, "ctx_rotate", self.ctx_rotate),
            (
                "interactive_ctx_warn",
                self.interactive_ctx_warn,
                "interactive_ctx_rotate",
                self.interactive_ctx_rotate,
            ),
        ] {
            for (key, value) in [(warn_key, warn), (rotate_key, rotate)] {
                if !value.is_finite() || value <= 0.0 || value > 100.0 {
                    anyhow::bail!("{key} = {value} must be a number in (0, 100]");
                }
            }
            if warn > rotate {
                anyhow::bail!("{warn_key} = {warn} must not exceed {rotate_key} = {rotate}");
            }
        }
        for (key, value) in [
            ("spawn_max_ram_pct", self.spawn_max_ram_pct),
            ("spawn_warn_cpu_pct", self.spawn_warn_cpu_pct),
        ] {
            if let Some(v) = value
                && (!v.is_finite() || !(1.0..=100.0).contains(&v))
            {
                anyhow::bail!("{key} = {v} must be a number in [1, 100]");
            }
        }
        if let Some(v) = self.spawn_min_free_disk_gb
            && (!v.is_finite() || v < 0.0)
        {
            anyhow::bail!("spawn_min_free_disk_gb = {v} must be >= 0");
        }
        Ok(())
    }
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BranchesCfg {
    pub require_verdict: bool,
    pub require_lane_receipt: bool,
}

impl Default for BranchesCfg {
    fn default() -> Self {
        Self {
            require_verdict: true,
            require_lane_receipt: false,
        }
    }
}

/// Cấu hình engine workflow (`[workflow]`); mặc định giữ nguyên các giá trị trong design.
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WorkflowCfg {
    pub fast_template: String,
    pub mid_template: String,
    pub strong_template: String,
    pub reviewer_template: String,
    pub docs_template: String,
    pub default_gate: String,
    #[serde(default)]
    pub gate_allow: Vec<String>,
    pub block_lint_bypass: bool,
    pub strict_brief: bool,
    pub max_brief_skills: u32,
    pub require_commit_prefix: bool,
    pub retire_workers: bool,
    pub max_review_rounds: u32,
    pub stage_timeout_min: u64,
    pub gate_timeout_min: u64,
    pub worktree_root: String,
    pub gate_shell: String,
    pub regate_after_docs: bool,
    pub update_branches: bool,
    pub auto_resume: String,
}

impl Default for WorkflowCfg {
    fn default() -> Self {
        Self {
            fast_template: "worker-fast".into(),
            mid_template: "worker-mid".into(),
            strong_template: "worker-strong".into(),
            reviewer_template: "reviewer".into(),
            docs_template: String::new(),
            default_gate: String::new(),
            gate_allow: Vec::new(),
            block_lint_bypass: true,
            strict_brief: false,
            max_brief_skills: 3,
            require_commit_prefix: false,
            retire_workers: true,
            max_review_rounds: 2,
            stage_timeout_min: 120,
            gate_timeout_min: 30,
            worktree_root: String::new(),
            gate_shell: String::new(),
            regate_after_docs: true,
            update_branches: false,
            auto_resume: "off".into(),
        }
    }
}

impl WorkflowCfg {
    /// Reject names `hc::load_template` would call unsafe and timeouts that would hang a stage forever.
    pub fn validate(&self) -> Result<()> {
        for (key, name) in [
            ("fast_template", self.fast_template.as_str()),
            ("mid_template", self.mid_template.as_str()),
            ("strong_template", self.strong_template.as_str()),
        ] {
            Self::validate_template(key, name, false)?;
        }
        for (key, name) in [
            ("reviewer_template", self.reviewer_template.as_str()),
            ("docs_template", self.docs_template.as_str()),
        ] {
            Self::validate_template(key, name, true)?;
        }
        if self.max_brief_skills == 0 {
            anyhow::bail!("max_brief_skills must be >= 1");
        }
        if self.max_review_rounds == 0 {
            anyhow::bail!("max_review_rounds must be >= 1");
        }
        if self.stage_timeout_min == 0 {
            anyhow::bail!("stage_timeout_min must be >= 1");
        }
        if self.gate_timeout_min == 0 {
            anyhow::bail!("gate_timeout_min must be >= 1");
        }
        if !self.worktree_root.is_empty() && !Path::new(&self.worktree_root).is_absolute() {
            anyhow::bail!("worktree_root must be an absolute path or empty");
        }
        match crate::workflow::GateShell::parse(&self.gate_shell) {
            None => anyhow::bail!(
                "gate_shell = {:?} must be empty or one of cmd, pwsh, powershell, sh, bash",
                self.gate_shell
            ),
            #[cfg(not(windows))]
            Some(crate::workflow::GateShell::Cmd) => {
                anyhow::bail!("gate_shell = \"cmd\" is only available on Windows")
            }
            _ => {}
        }
        let auto_resume = self.auto_resume.trim();
        if !["off", "answered"]
            .iter()
            .any(|mode| auto_resume.eq_ignore_ascii_case(mode))
        {
            anyhow::bail!(
                "auto_resume = {:?} must be \"off\" or \"answered\"",
                self.auto_resume
            );
        }
        Ok(())
    }

    fn validate_template(key: &str, name: &str, allow_empty: bool) -> Result<()> {
        if name.is_empty() {
            if allow_empty {
                return Ok(());
            }
            anyhow::bail!("{key} must not be empty");
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            anyhow::bail!("{key} = {name:?} contains unsafe characters");
        }
        Ok(())
    }
}

fn default_quota_stale_min() -> u64 {
    60
}

fn default_codex_quota_poll_min() -> u64 {
    15
}

fn default_opencode_quota_poll_min() -> u64 {
    15
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => return Self::load_builtin(),
            Err(err) => {
                return Err(err).with_context(|| format!("Read config {}", path.display()));
            }
        };
        Self::load_from_str(path, &text)
    }

    fn load_from_str(path: &Path, text: &str) -> Result<Config> {
        let cfg: Config =
            toml::from_str(text).with_context(|| format!("Parse config {}", path.display()))?;
        cfg.policy
            .validate()
            .with_context(|| format!("Invalid [policy] in {}", path.display()))?;
        cfg.workflow
            .validate()
            .with_context(|| format!("Invalid [workflow] in {}", path.display()))?;
        cfg.skills
            .validate()
            .with_context(|| format!("Invalid [skills] in {}", path.display()))?;
        validate_accounts(&cfg.accounts)
            .with_context(|| format!("Invalid [accounts] in {}", path.display()))?;
        validate_templates(&cfg.templates, &cfg.accounts)
            .with_context(|| format!("Invalid [templates] in {}", path.display()))?;
        Ok(cfg)
    }

    /// Validates whether `provider` can be toggled in `[policy].disabled_quota_providers`.
    /// Disabling requires an active account/tool match via `effective_accounts()` and
    /// `Config::provider_for_account`; enabling also allows removing a previously saved entry
    /// whose account or tool was later removed.
    pub fn validate_quota_toggle_provider(&self, provider: &str, disabled: bool) -> Result<()> {
        let (base, account) = validate_quota_provider_syntax(provider)?;
        anyhow::ensure!(
            Self::provider_for_account(base, account) == provider,
            "non-canonical quota provider {provider:?}"
        );
        if !disabled && self.policy.quota_disabled(provider) {
            return Ok(());
        }
        let accounts = self.effective_accounts();
        let Some(acct_cfg) = accounts.get(account) else {
            anyhow::bail!("unknown account {account:?} in quota provider {provider:?}");
        };
        let required_tool = match base {
            "codex" => "codex",
            "opencode-go" => "opencode",
            _ => unreachable!("validated by validate_quota_provider_syntax"),
        };
        anyhow::ensure!(
            acct_cfg.tools.iter().any(|t| t == required_tool),
            "account {account:?} does not enable tool {required_tool:?} for quota provider {provider:?}"
        );
        Ok(())
    }

    fn load_builtin() -> Result<Self> {
        toml::from_str(include_str!("../assets/providers.default.toml"))
            .context("invalid embedded providers.default.toml")
    }

    pub fn builtin() -> Config {
        Self::load_builtin().unwrap_or_else(|err| {
            eprintln!("agm: {err:#}, using defaults without providers or delegated actions");
            Self::default()
        })
    }

    /// Looks up `name`, then (for OpenCode's `provider/id` keys) the id without its first segment, so
    /// `openai/gpt-6.1-sol` reuses `[models."gpt-6.1-sol"]`. An exact `[models."provider/id"]` entry wins.
    pub fn model(&self, name: &str) -> Option<&ModelCfg> {
        let find = |n: &str| {
            self.models
                .get(self.aliases.get(n).map(String::as_str).unwrap_or(n))
        };
        find(name).or_else(|| find(split_provider(name)?.1))
    }

    /// Context window for a model: providers.toml wins (an exact `provider/id` key, then the bare id, both via
    /// `model`), then the OpenCode catalog for OpenCode sources. Nothing is guessed.
    pub fn context_window(&self, source: &Source, name: &str) -> Option<u64> {
        if let Some(window) = self.model(name).and_then(|m| m.context_window) {
            return Some(window);
        }
        if source != &Source::OpenCode {
            return None;
        }
        match &self.opencode_models {
            Some(catalog) => catalog.context(name),
            None => crate::opencode_models::ModelCatalog::cached().and_then(|c| c.context(name)),
        }
    }

    /// List price of a model: a price set in providers.toml wins, then the built-in table, then `-free`/`:free`
    /// ids at $0. Unknown models → None (shown as "?", never guessed).
    pub fn price_for(&self, name: &str) -> Option<Price> {
        let candidates = model_id_candidates(name);
        if let Some(p) = candidates
            .iter()
            .find_map(|c| self.model(c).and_then(|m| m.price.clone()))
        {
            return Some(p);
        }
        if let Some(p) = candidates.iter().find_map(|c| builtin_prices().get(c)) {
            return Some(p.clone());
        }
        let last = name.rsplit('/').next().unwrap_or(name);
        (last.ends_with("-free") || last.ends_with(":free")).then_some(Price::FREE)
    }

    /// Billing of a model. Used by `agm cost`/`agm ls` to decide whether USD can be shown.
    pub fn billing_for_model(&self, name: &str) -> Option<Billing> {
        // A declared model wins (e.g. `openai/gpt-6.1-sol` via ChatGPT login = Codex subscription). Otherwise an
        // OpenCode key's provider prefix decides, so future models need no [models] entry. Unknown → None, never guessed.
        let provider = match self.model(name) {
            Some(model) => model.provider.as_str(),
            None => split_provider(name)?.0,
        };
        self.providers.get(provider).map(|cfg| cfg.billing)
    }

    pub fn provider_for_source(source: Source) -> &'static str {
        match source {
            Source::Codex => "codex",
            Source::Claude => "claude",
            Source::OpenCode => "opencode",
            Source::Agy => "agy",
        }
    }

    /// Configured accounts plus the implicit local `win` account (never overrides an explicit one).
    pub fn effective_accounts(&self) -> BTreeMap<String, AccountCfg> {
        let mut accounts = self.accounts.clone();
        accounts
            .entry(DEFAULT_ACCOUNT.to_string())
            .or_insert_with(|| AccountCfg {
                env: AccountEnv::Windows,
                distro: None,
                home: None,
                agy_dir: None,
                codex_dir: None,
                tools: default_account_tools(),
                label: None,
                note: None,
            });
        accounts
    }

    /// Quota/model provider name for an account: the local account keeps the base name, others get `@<account>`.
    pub fn provider_for_account(base_provider: &str, account: &str) -> String {
        if account == DEFAULT_ACCOUNT {
            base_provider.to_string()
        } else {
            format!("{base_provider}@{account}")
        }
    }

    /// Inverse of [`Config::provider_for_account`]; malformed names fall back to the local account.
    pub fn split_account_provider(provider: &str) -> (&str, &str) {
        match provider.split_once('@') {
            Some((base, account)) if !base.is_empty() && !account.is_empty() => (base, account),
            _ => (provider, DEFAULT_ACCOUNT),
        }
    }
}

/// Splits an OpenCode model key `provider/id` at the first `/` (`nvidia-kimi/moonshotai/kimi-k3.1-pro` →
/// `("nvidia-kimi", "moonshotai/kimi-k3.1-pro")`). Bare ids (`gpt-6.1-sol`) → None.
pub fn split_provider(name: &str) -> Option<(&str, &str)> {
    name.split_once('/')
        .filter(|(p, id)| !p.is_empty() && !id.is_empty())
}

/// Chi phí USD của một lượng token đã chuẩn hóa, theo giá USD / 1M token.
/// Chỉ được gọi cho provider `billing = "api"` có giá (report bỏ qua gói tháng).
/// `reasoning` đã nằm trong `output` nên không tính thêm.
pub fn cost_usd(u: &Usage, p: &Price) -> f64 {
    // Nhân trước rồi chia một lần để không mất độ chính xác với lượng token nhỏ.
    (u.input_uncached as f64 * p.input
        + u.cache_read as f64 * p.cache_read
        + u.cache_write as f64 * p.cache_write
        + u.output as f64 * p.output)
        / 1_000_000.0
}

pub fn context_pct(used: u64, window: Option<u64>) -> Option<f64> {
    let window = window.filter(|&window| window != 0)?;
    Some((used as f64 / window as f64 * 1000.0).round() / 10.0)
}

fn validate_quota_provider_syntax(provider: &str) -> Result<(&str, &str)> {
    if provider.is_empty() || provider.chars().any(char::is_whitespace) {
        anyhow::bail!(
            "disabled_quota_providers: provider {provider:?} must not be empty or contain whitespace"
        );
    }
    if let Some((base, account)) = provider.split_once('@') {
        if base.is_empty() || account.is_empty() || account.contains('@') {
            anyhow::bail!("disabled_quota_providers: malformed quota provider {provider:?}");
        }
        if account == DEFAULT_ACCOUNT {
            anyhow::bail!(
                "disabled_quota_providers: non-canonical quota provider {provider:?}; omit '@{DEFAULT_ACCOUNT}' for the local account (use '{base}')"
            );
        }
        if !valid_account_name(account) {
            anyhow::bail!(
                "disabled_quota_providers: invalid account name {account:?} in quota provider {provider:?}"
            );
        }
        match base {
            "codex" => Ok(("codex", account)),
            "opencode" => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: 'opencode' is a tool name; use 'opencode-go' (local account only)"
            ),
            "opencode-go" => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: 'opencode-go' is only supported on the local account"
            ),
            "claude" => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: claude uses hook-only quota updates; only 'codex' (per account) and 'opencode-go' are supported"
            ),
            b if b == "agy" || b.starts_with("agy-") => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: agy quota groups are fetched in one call and cannot be toggled individually; only 'codex' (per account) and 'opencode-go' are supported"
            ),
            _ => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: only 'codex', 'codex@<account>', and 'opencode-go' are supported"
            ),
        }
    } else {
        match provider {
            "codex" => Ok(("codex", DEFAULT_ACCOUNT)),
            "opencode-go" => Ok(("opencode-go", DEFAULT_ACCOUNT)),
            "opencode" => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider \"opencode\": 'opencode' is a tool name; use 'opencode-go' for the OpenCode Go quota"
            ),
            "claude" => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider \"claude\": claude uses hook-only quota updates; only 'codex' (per account) and 'opencode-go' are supported"
            ),
            p if p == "agy" || p.starts_with("agy-") => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: agy quota groups are fetched in one call and cannot be toggled individually; only 'codex' (per account) and 'opencode-go' are supported"
            ),
            _ => anyhow::bail!(
                "disabled_quota_providers: unsupported quota provider {provider:?}: only 'codex', 'codex@<account>', and 'opencode-go' are supported"
            ),
        }
    }
}

fn validate_disabled_quota_providers(entries: &[String]) -> Result<()> {
    for (index, entry) in entries.iter().enumerate() {
        validate_quota_provider_syntax(entry)?;
        if entries[..index].iter().any(|prev| prev == entry) {
            anyhow::bail!("disabled_quota_providers: duplicate provider {entry:?}");
        }
    }
    Ok(())
}

static CONFIG_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
const CONFIG_LOCK_TIMEOUT: Duration = Duration::from_secs(30);

struct ConfigLock {
    file: std::fs::File,
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn config_lock_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("providers.toml");
    path.with_file_name(format!("{name}.lock"))
}

fn acquire_config_lock(path: &Path, timeout: Duration) -> Result<ConfigLock> {
    use std::fs::TryLockError;

    let lock_path = config_lock_path(path);
    let start = Instant::now();
    loop {
        if let Some(parent) = lock_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create config directory {}", parent.display()))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x1 | 0x2);
        }
        let mut last_err: Option<std::io::Error> = None;
        match options.open(&lock_path) {
            Ok(file) => {
                let lock = ConfigLock { file };
                match lock.file.try_lock() {
                    Ok(()) => {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::MetadataExt;
                            let held = lock.file.metadata().with_context(|| {
                                format!("read lock metadata {}", lock_path.display())
                            })?;
                            match std::fs::metadata(&lock_path) {
                                Ok(current)
                                    if (held.dev(), held.ino())
                                        == (current.dev(), current.ino()) =>
                                {
                                    return Ok(lock);
                                }
                                Ok(_) => {
                                    last_err = Some(std::io::Error::other("lock inode changed"));
                                }
                                Err(e) if e.kind() == ErrorKind::NotFound => last_err = Some(e),
                                Err(e) => {
                                    return Err(e).with_context(|| {
                                        format!("read lock metadata {}", lock_path.display())
                                    });
                                }
                            }
                        }
                        #[cfg(not(unix))]
                        return Ok(lock);
                    }
                    Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(e)) => {
                        return Err(e)
                            .with_context(|| format!("lock config {}", lock_path.display()));
                    }
                }
            }
            Err(e)
                if !lock_path.is_dir()
                    && (matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied)
                        || cfg!(windows) && e.raw_os_error() == Some(32)) =>
            {
                last_err = Some(e);
            }
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("open config lock {}", lock_path.display()));
            }
        }
        if start.elapsed() >= timeout {
            let why = last_err.map(|e| format!("; {e}")).unwrap_or_default();
            anyhow::bail!(
                "config {} is locked at {} (waited {}s){why}",
                path.display(),
                lock_path.display(),
                timeout.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read_optional_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("Read config {}", path.display())),
    }
}

/// Atomically enables or disables a quota provider in `[policy].disabled_quota_providers`.
/// Preserves comments, formatting, and line endings outside the modified array.
/// Returns `Ok(true)` if the file was updated, or `Ok(false)` if already in the desired state.
pub fn set_quota_disabled(path: &Path, provider: &str, disabled: bool) -> Result<bool> {
    set_quota_disabled_with_before_replace(path, provider, disabled, || {})
}

#[doc(hidden)]
pub fn set_quota_disabled_with_before_replace(
    path: &Path,
    provider: &str,
    disabled: bool,
    before_replace: impl FnOnce(),
) -> Result<bool> {
    use std::io::Write;

    let _lock = acquire_config_lock(path, CONFIG_LOCK_TIMEOUT)?;
    let before_bytes = read_optional_bytes(path)?;
    let orig_perms = if before_bytes.is_some() {
        Some(
            std::fs::metadata(path)
                .with_context(|| format!("Read metadata {}", path.display()))?
                .permissions(),
        )
    } else {
        None
    };

    let (base_text, cfg) = match &before_bytes {
        Some(bytes) => {
            let text = std::str::from_utf8(bytes)
                .with_context(|| format!("Config {} is not valid UTF-8", path.display()))?
                .to_string();
            let cfg = Config::load_from_str(path, &text)?;
            (text, cfg)
        }
        None => {
            let text = include_str!("../assets/providers.default.toml").to_string();
            let cfg = Config::load_builtin()?;
            (text, cfg)
        }
    };

    cfg.validate_quota_toggle_provider(provider, disabled)?;
    let already_disabled = cfg.policy.quota_disabled(provider);
    if disabled == already_disabled {
        return Ok(false);
    }

    let use_crlf = base_text.contains("\r\n");
    let mut doc = base_text
        .parse::<toml_edit::DocumentMut>()
        .with_context(|| format!("Parse config {}", path.display()))?;

    if !doc.contains_key("policy") {
        let mut policy_table = toml_edit::Table::new();
        policy_table.set_implicit(false);
        doc["policy"] = toml_edit::Item::Table(policy_table);
    }
    let policy_table = doc["policy"]
        .as_table_mut()
        .with_context(|| format!("Invalid [policy] table in {}", path.display()))?;

    if !policy_table.contains_key("disabled_quota_providers") {
        policy_table["disabled_quota_providers"] = toml_edit::value(toml_edit::Array::new());
    }
    let arr = policy_table["disabled_quota_providers"]
        .as_array_mut()
        .with_context(|| {
            format!(
                "[policy].disabled_quota_providers is not an array in {}",
                path.display()
            )
        })?;
    if disabled {
        arr.push(provider);
    } else {
        arr.retain(|item| item.as_str() != Some(provider));
    }

    let mut rendered = doc.to_string();
    if use_crlf {
        rendered = rendered.replace("\r\n", "\n").replace('\n', "\r\n");
    }

    let n = CONFIG_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_file_name(format!("providers.toml.tmp-{}-{n}", std::process::id()));
    let cleanup = |tmp: &Path| {
        let _ = std::fs::remove_file(tmp);
    };

    let mut tmp_file = std::fs::File::create_new(&tmp_path)
        .with_context(|| format!("Create temp config {}", tmp_path.display()))?;
    if let Err(err) = tmp_file
        .write_all(rendered.as_bytes())
        .and_then(|()| tmp_file.sync_all())
    {
        drop(tmp_file);
        cleanup(&tmp_path);
        return Err(err).with_context(|| format!("Write temp config {}", tmp_path.display()));
    }
    drop(tmp_file);

    if let Some(perms) = orig_perms
        && let Err(err) = std::fs::set_permissions(&tmp_path, perms)
    {
        cleanup(&tmp_path);
        return Err(err).with_context(|| format!("Preserve permissions on {}", tmp_path.display()));
    }

    if let Err(err) = Config::load(&tmp_path) {
        cleanup(&tmp_path);
        return Err(err).with_context(|| {
            format!(
                "Validate updated config before replacing {}",
                path.display()
            )
        });
    }

    before_replace();

    let current_bytes = match read_optional_bytes(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            cleanup(&tmp_path);
            return Err(err);
        }
    };
    if current_bytes != before_bytes {
        cleanup(&tmp_path);
        anyhow::bail!(
            "config file {} changed concurrently; refusing to overwrite",
            path.display()
        );
    }

    let mut retries = 0;
    loop {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(true),
            Err(err)
                if retries < 10
                    && (err.kind() == ErrorKind::PermissionDenied
                        || matches!(err.raw_os_error(), Some(32 | 33))) =>
            {
                retries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                cleanup(&tmp_path);
                return Err(err).with_context(|| format!("Replace config {}", path.display()));
            }
        }
    }
}

/// Shared hot-reloader for daemon, TUI, and Board.
/// Compares raw file contents on every tick, re-parses only when bytes change, and hot-applies
/// only `[policy].disabled_quota_providers` while keeping the last known good config on errors.
#[derive(Debug)]
pub struct QuotaPolicyReloader {
    path: PathBuf,
    cfg: Config,
    last_seen_raw: Option<Vec<u8>>,
    last_error: Option<String>,
    parse_count: usize,
}

impl QuotaPolicyReloader {
    /// Loads `providers.toml` strictly at startup (fails if the file is malformed).
    pub fn load(path: PathBuf) -> Result<Self> {
        let raw = read_optional_bytes(&path)?;
        let cfg = match &raw {
            Some(bytes) => {
                let text = std::str::from_utf8(bytes)
                    .with_context(|| format!("Config {} is not valid UTF-8", path.display()))?;
                Config::load_from_str(&path, text)?
            }
            None => Config::load_builtin()?,
        };
        Ok(Self {
            path,
            cfg,
            last_seen_raw: raw,
            last_error: None,
            parse_count: 1,
        })
    }

    /// Creates a reloader from an already-loaded startup config.
    pub fn from_loaded(path: PathBuf, cfg: Config) -> Self {
        let last_seen_raw = read_optional_bytes(&path).ok().flatten();
        Self {
            path,
            cfg,
            last_seen_raw,
            last_error: None,
            parse_count: 1,
        }
    }

    /// Re-checks `providers.toml` and hot-applies only `policy.disabled_quota_providers`.
    /// Logs a warning once per distinct error to stderr. Returns `true` if the list changed.
    pub fn refresh(&mut self) -> bool {
        self.refresh_with(|msg| eprintln!("agm: {msg}"))
    }

    /// Like [`refresh`](Self::refresh), but passes any new warning to `on_warn`.
    pub fn refresh_with(&mut self, mut on_warn: impl FnMut(&str)) -> bool {
        let current = match read_optional_bytes(&self.path) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.record_warning(
                    format!(
                        "could not reload {}: {err:#}; keeping last good disabled_quota_providers",
                        self.path.display()
                    ),
                    &mut on_warn,
                );
                return false;
            }
        };
        if current == self.last_seen_raw {
            return false;
        }
        self.last_seen_raw = current.clone();
        self.parse_count += 1;

        let parsed = match &current {
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => Config::load_from_str(&self.path, text),
                Err(err) => Err(anyhow::Error::new(err)
                    .context(format!("Config {} is not valid UTF-8", self.path.display()))),
            },
            None => Config::load_builtin(),
        };

        match parsed {
            Ok(next) => {
                self.last_error = None;
                if next.policy.disabled_quota_providers != self.cfg.policy.disabled_quota_providers {
                    self.cfg.policy.disabled_quota_providers =
                        next.policy.disabled_quota_providers;
                    true
                } else {
                    false
                }
            }
            Err(err) => {
                self.record_warning(
                    format!(
                        "could not reload {}: {err:#}; keeping last good disabled_quota_providers",
                        self.path.display()
                    ),
                    &mut on_warn,
                );
                false
            }
        }
    }

    fn record_warning(&mut self, msg: String, on_warn: &mut impl FnMut(&str)) {
        if self.last_error.as_deref() != Some(msg.as_str()) {
            on_warn(&msg);
            self.last_error = Some(msg);
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn parse_count(&self) -> usize {
        self.parse_count
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}
