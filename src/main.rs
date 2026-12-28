use std::fs::File;
use std::io::{BufRead, BufReader, IsTerminal, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::{ArgMatches, Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use comfy_table::{Attribute, Cell, CellAlignment, Table, presets::UTF8_FULL_CONDENSED};
use rusqlite::{Transaction, TransactionBehavior};
use serde::Serialize;

use agmag::config::{AccountEnv, Config, DEFAULT_ACCOUNT};
use agmag::daemon_ctl::{self, DaemonPaths, DaemonState, StopOutcome};
use agmag::gate_cmd::{GatePrecondition, GateRunReq, run_gate};
use agmag::git::GitCli;
use agmag::ingest::{ingest_source_for_account, local_source_path};
use agmag::mcp::{self, McpCtx, UnknownSkill};
use agmag::model::Source;
use agmag::report::{
    self, GroupBy, UsageSummary, UsageWindow, compute_local_bounds, coverage_status_with_config,
    days_from_civil, render_bar, sqlite_offset_at, window_since_ms,
};
use agmag::runs::{FinishReq, StartReq};
use agmag::store::{RunFilter, Store};
use agmag::workflow::gate::ShellGate;
use agmag::wsl;

mod ops;
mod tui;
mod tui_cmd;

#[derive(Serialize)]
struct SysCheckJson<'a> {
    #[serde(skip_serializing_if = "<[wsl::WslCheck]>::is_empty")]
    wsl: &'a [wsl::WslCheck],
    status: &'static str,
    busy: &'a [String],
    warnings: &'a [String],
    ram_pct: Option<f64>,
    cpu_avg_pct: Option<f64>,
    cpu_samples: usize,
}

#[derive(Parser)]
#[command(
    name = "agm",
    version,
    about = "Track agent tokens, subscription quotas, and conversations in herdr"
)]
struct Cli {
    /// Print JSON (the default when stdout is not a terminal)
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Args)]
struct WslExecArgs {
    #[arg(long)]
    distro: String,
    #[arg(long)]
    cd: String,
    #[arg(long)]
    account: String,
    #[arg(last = true, required = true)]
    argv: Vec<String>,
}

#[derive(Args)]
struct SpawnArgs {
    /// Override the template account (default: win)
    #[arg(long)]
    account: Option<String>,
    /// herdr-core template name
    template: String,
    /// Task ID for labels, budgets, and handoff records
    #[arg(long)]
    task: String,
    /// Agent role label (for example `worker`)
    #[arg(long, default_value = "worker")]
    role: String,
    /// Optional terminal name
    #[arg(long)]
    name: Option<String>,
    /// Working directory for the spawned terminal
    #[arg(long)]
    cwd: Option<String>,
    /// Bypass RAM and disk pressure checks (interactive users only)
    #[arg(long)]
    ignore_health: bool,
    /// Initial prompt or text passed after `--`
    #[arg(last = true)]
    text: Vec<String>,
}

#[derive(Subcommand)]
enum Cmd {
    #[command(hide = true)]
    WslExec(WslExecArgs),
    /// Import new Codex/Claude/agy logs and OpenCode usage into the database
    Scan {
        /// Number of days of logs to scan
        #[arg(long, default_value_t = 7)]
        days: i64,
        /// Scan from a local date (YYYY-MM-DD)
        #[arg(long, conflicts_with = "days")]
        since: Option<String>,
    },
    /// List recently active sessions
    Ls {
        /// Number of days of session activity to include
        #[arg(long, default_value_t = 1)]
        days: i64,
    },
    /// Group token totals and USD values (API-priced models) or show a usage summary
    Cost {
        /// Group totals by account, model, local day, local month, source, or working directory
        #[arg(long, value_enum, default_value_t = GroupBy::Model)]
        by: GroupBy,
        /// Number of days of usage to include
        #[arg(long, default_value_t = 1)]
        days: i64,
        /// Time window in local time (mutually exclusive with --days)
        #[arg(long, value_enum, conflicts_with = "days")]
        window: Option<UsageWindow>,
        /// Show a summary table for 24h/today/this month and a 4-month bar chart
        #[arg(long)]
        summary: bool,
    },
    /// Show subscription quotas by time window (displayed as remaining)
    #[command(args_conflicts_with_subcommands = true)]
    Quota {
        /// Scan, refresh and show only this account
        #[arg(long)]
        account: Option<String>,
        /// Refresh agy, Codex, and OpenCode quota data before printing (agy read can take ~3s)
        #[arg(long)]
        refresh: bool,
        #[command(subcommand)]
        cmd: Option<QuotaCmd>,
    },
    /// Show conversation turns for a session ID prefix, or search actions, messages and workflow errors
    Log {
        /// Session ID or unique prefix (omit to search with --grep/--task/--kind)
        session: Option<String>,
        /// Maximum number of results to show
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Print each turn's original log line (Codex/Claude only)
        #[arg(long)]
        full: bool,
        /// Search actions, messages and workflow errors for this substring
        #[arg(long)]
        grep: Option<String>,
        /// Filter by task ID
        #[arg(long)]
        task: Option<String>,
        /// Filter by kind (English message aliases accepted)
        #[arg(long)]
        kind: Option<String>,
    },
    /// Monitor hc events, scan logs, link terminals, enforce budgets, and rotate workers
    Daemon(DaemonArgs),
    /// List herdr-core terminals known to agmag
    Ps {
        /// Include finished terminals
        #[arg(long)]
        all: bool,
    },
    /// Send a structured message: ASSIGN, REPORT, ERROR, QUESTION, BLOCKED, PASS, FAIL (the Vietnamese codes of agm < 0.9 are still accepted). Use destination `user` for the inbox
    Send {
        /// Destination terminal or `user`
        to: String,
        /// Message kind (see command help)
        #[arg(long = "type")]
        kind: String,
        /// Task ID to attach to the message
        #[arg(long)]
        task: Option<String>,
        /// Message text
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// Show blocked agents, questions, requests, and warnings in the user inbox
    Inbox {
        /// Include resolved inbox items
        #[arg(long)]
        all: bool,
    },
    /// Dismiss inbox item(s) without sending input to any terminal
    Done {
        /// Inbox item ID(s) or selector(s): N, N-M, N,M-K
        #[arg(value_name = "IDS", num_args = 0..)]
        ids: Vec<String>,
        /// Filter by message kind (English or legacy code)
        #[arg(long)]
        kind: Option<String>,
        /// Filter by terminal address
        #[arg(long)]
        terminal: Option<String>,
        /// Filter by source (message, context, rotation, blocked)
        #[arg(long)]
        source: Option<String>,
    },
    /// Reply to an inbox item by sending input to its terminal
    Reply {
        /// Inbox item ID
        id: i64,
        /// Reply text
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// Spawn an agent through hc with worker-limit and budget checks
    Spawn(SpawnArgs),
    /// Stop a terminal. Codex/Claude and unknown apps still require a user to type y
    Kill {
        /// Terminal address or target
        target: String,
        /// Skip the interactive confirmation prompt (still requires a user caller)
        #[arg(long)]
        yes: bool,
    },
    /// Interrupt the current turn. Codex/Claude and unknown apps still require a user to type y
    Interrupt {
        /// Terminal address or target
        target: String,
        /// Skip the interactive confirmation prompt (still requires a user caller)
        #[arg(long)]
        yes: bool,
    },
    /// Rotate a session: OpenCode handoff+kill+spawn, or managed Claude/Codex handoff+open without kill
    Rotate {
        /// Terminal address or target
        target: String,
        /// Accepted for compatibility; rotation queues a handoff and never prompts
        #[arg(long)]
        yes: bool,
    },
    /// Enable or disable managed rotation for a manually opened Claude Code or Codex session
    Manage {
        /// Terminal address or target
        target: String,
        /// Disable managed rotation for the target
        #[arg(long)]
        off: bool,
        /// Launch command string (alternative to argv after `--`)
        #[arg(long)]
        cmd: Option<String>,
        /// Launch argv passed after `--`
        #[arg(last = true)]
        argv: Vec<String>,
    },
    /// Manually clean up old handed-off sessions (requires one typed y/N confirmation)
    Cleanup {
        /// Terminal addresses to clean up
        targets: Vec<String>,
        /// Select all eligible handed-off terminals
        #[arg(long)]
        all: bool,
        /// Compatibility flag; cleanup still requires one typed confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Read or update an entry in BRANCHES.md under an atomic lock
    Branch {
        #[command(subcommand)]
        cmd: BranchCmd,
    },
    /// Manage budgets: task:<ID> (tokens) or provider:<name>:<minutes> (quota percent)
    Budget {
        #[command(subcommand)]
        cmd: BudgetCmd,
    },
    /// Enable or disable all automatic actions (emergency stop)
    Policy {
        /// One of `on`, `off`, or `status`
        #[arg(value_parser = ["on", "off", "status"])]
        state: String,
    },
    /// Manage delegated user approvals
    Approval {
        #[command(subcommand)]
        cmd: ApprovalCmd,
    },
    /// Manually link a terminal to a session
    Link {
        /// Terminal address
        terminal: String,
        /// Session ID or prefix
        session: String,
    },
    /// Ask agy (Gemini) once in read-only mode and record token usage
    Ask {
        /// agy model name
        #[arg(long)]
        model: Option<String>,
        /// Timeout in seconds
        #[arg(long, default_value_t = 300)]
        timeout: u64,
        /// Question text
        #[arg(required = true, num_args = 1..)]
        question: Vec<String>,
    },
    /// Claude Code hooks
    Hook {
        #[command(subcommand)]
        cmd: HookCmd,
    },
    /// Serve agm tools to MCP clients over stdio (JSON-RPC)
    Mcp {
        /// Restrict the tool set for this role (worker, explore, auditor, audit). The caller terminal's role in agm.db also applies; the most restrictive wins
        #[arg(long)]
        role: Option<String>,
        /// Expose only these comma-separated skill names (restricted roles also get the worker protocol)
        #[arg(long, value_delimiter = ',')]
        skills: Option<Vec<String>>,
    },
    /// Inspect and resolve skills from the configured roots
    Skills {
        #[command(subcommand)]
        cmd: SkillsCmd,
    },
    /// RAM / CPU / disk of this machine and how much each agent's process tree uses (live, not stored)
    Sys {
        /// Check machine health before spawning: exit 0 ok (warnings included), 7 busy
        #[arg(long)]
        check: bool,
        /// Override spawn_cpu_samples for this check (e.g. 1 for a quick check)
        #[arg(long)]
        samples: Option<u32>,
    },
    /// Run the monitoring UI in a herdr pane
    Tui {
        /// Refresh interval in seconds
        #[arg(long, default_value_t = 2)]
        refresh: u64,
        /// Line-based UI (no full screen): for non-ANSI terminals, piping and scripts
        #[arg(long)]
        plain: bool,
    },
    /// Full-screen project board
    Board {
        /// Project name, path, or unique prefix (opens the project list when omitted)
        project: Option<String>,
        /// Refresh interval in seconds
        #[arg(long, default_value_t = 2)]
        refresh: u64,
    },
    /// Record and inspect headless runs
    ///
    /// `ls` and `show` print JSON when piped; start, finish, cancel, prompt and check
    /// print text unless `--json` is given.
    Run {
        #[command(subcommand)]
        cmd: RunCmd,
    },
    /// Manage stored message history
    Messages {
        #[command(subcommand)]
        cmd: MessagesCmd,
    },
    /// Manage deterministic workflow runs (submit, list, show, resume, cancel)
    Workflow {
        #[command(subcommand)]
        cmd: WorkflowCmd,
    },
    /// Run verification gates for a manual lane
    Gate {
        #[command(subcommand)]
        cmd: GateCmd,
    },
    /// Aggregate review class tags for the downward ratchet loop (no database needed)
    Ratchet {
        #[command(subcommand)]
        cmd: RatchetCmd,
    },
}

#[derive(Args)]
struct DaemonArgs {
    /// Seconds between scans, linking, policy checks, and rotation
    #[arg(long, value_parser = parse_daemon_interval)]
    interval: Option<u64>,
    /// Replay hc events from a JSONL file and exit (for debugging)
    #[arg(long)]
    replay: Option<PathBuf>,
    /// Start the daemon in the background
    #[arg(long, conflicts_with = "replay")]
    bg: bool,
    #[command(subcommand)]
    cmd: Option<DaemonCmd>,
}

#[derive(Subcommand)]
enum DaemonCmd {
    /// Show whether the daemon is running
    Status,
    /// Request a graceful stop
    Stop {
        /// Seconds to wait before forcing a stop
        #[arg(long, default_value_t = 30)]
        timeout: u64,
    },
    /// Stop and start the daemon in the background with remembered settings
    Restart {
        /// Seconds to wait before forcing a stop
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        /// Seconds between scans, linking, policy checks, and rotation
        #[arg(long, value_parser = parse_daemon_interval)]
        interval: Option<u64>,
    },
}

fn parse_daemon_interval(value: &str) -> std::result::Result<u64, String> {
    let interval = value.parse::<u64>().map_err(|err| err.to_string())?;
    if interval == 0 {
        return Err("--interval must be >= 1".into());
    }
    Ok(interval)
}

#[derive(Subcommand)]
enum GateCmd {
    /// Check a clean worktree and run the requested gate commands
    Run {
        /// Git worktree to verify
        #[arg(long)]
        worktree: String,
        /// Base Git revision to compare against
        #[arg(long)]
        base: String,
        /// Gate commands separated by semicolons
        #[arg(long)]
        gates: String,
        /// Shell to run the gate commands
        #[arg(long, value_parser = ["sh", "bash", "pwsh", "powershell", "cmd"])]
        shell: Option<String>,
        /// Branch entry (repo/slug) to save the receipt under
        #[arg(long)]
        entry: Option<String>,
        /// Task ID for the receipt and commit-prefix check
        #[arg(long)]
        task: Option<String>,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("gate failed")]
struct GateFailed;

#[derive(Subcommand)]
enum RatchetCmd {
    /// Scan review files and report pushdown candidates
    Report {
        /// Reviews directory (default `.agents/reviews`)
        dir: Option<PathBuf>,
        /// Occurrences before proposing pushdown (at least 1)
        #[arg(
            long,
            default_value_t = 2,
            value_parser = clap::value_parser!(u32).range(1..)
        )]
        threshold: u32,
    },
}

#[derive(Subcommand)]
enum MessagesCmd {
    /// Delete old messages, resolved inbox items, and finished runs after confirmation
    Prune {
        /// Minimum age in whole days or hours (at least 24h)
        #[arg(long)]
        older_than: String,
        /// Show the counts without deleting anything
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum RunCmd {
    /// Record a new headless run and print its ID
    Start(RunStartArgs),
    /// Record the outcome of a running headless run
    Finish(RunFinishArgs),
    /// List running runs and runs finished in the last 24 hours
    Ls {
        /// Include older finished runs
        #[arg(long)]
        all: bool,
        /// Filter by batch ID
        #[arg(long)]
        batch: Option<String>,
        /// Filter by task ID
        #[arg(long)]
        task: Option<String>,
        /// Maximum number of runs to list
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Show a run with its full prompt and messages
    Show {
        /// Run ID
        id: i64,
    },
    /// Print a run's raw prompt for reuse
    Prompt {
        /// Run ID
        id: i64,
        /// Append a retake note to the printed prompt
        #[arg(long)]
        note: Option<String>,
    },
    /// Mark a batch to stop before launching its next worker
    Cancel {
        /// Batch ID
        #[arg(long)]
        batch: String,
    },
    /// Print whether a batch is active or cancelled
    Check {
        /// Batch ID
        #[arg(long)]
        batch: String,
    },
}

// Separate these argument builders to stay within the Windows debug stack budget.
#[derive(Args)]
struct RunStartArgs {
    /// Worker tool (opencode, codex, copilot, other)
    #[arg(long, required_unless_present = "retake_of")]
    tool: Option<String>,
    /// Worker model
    #[arg(long)]
    model: Option<String>,
    /// Worker directory, converted to an absolute path
    #[arg(long, required_unless_present = "retake_of")]
    worktree: Option<String>,
    /// Worker prompt text
    #[arg(long, conflicts_with = "prompt_file")]
    prompt: Option<String>,
    /// Read the prompt from a file
    #[arg(long)]
    prompt_file: Option<PathBuf>,
    /// Task ID
    #[arg(long)]
    task: Option<String>,
    /// Run title
    #[arg(long)]
    title: Option<String>,
    /// Plan path relative to the worktree
    #[arg(long)]
    plan: Option<String>,
    /// Batch ID
    #[arg(long)]
    batch: Option<String>,
    /// Worker log path
    #[arg(long)]
    log: Option<String>,
    /// Copy missing fields and the prompt from this run
    #[arg(long)]
    retake_of: Option<i64>,
    /// Append a note to the retake prompt
    #[arg(long, requires = "retake_of")]
    note: Option<String>,
}

#[derive(Args)]
struct RunFinishArgs {
    /// Run ID
    id: i64,
    /// Final status (done, failed, abandoned)
    #[arg(long)]
    status: String,
    /// Reason (gates, no_changes, no_tests, exit, timeout, question, cancelled)
    #[arg(long)]
    reason: Option<String>,
    /// Worker exit code
    #[arg(long, allow_negative_numbers = true)]
    exit: Option<i64>,
    /// Commit SHA
    #[arg(long)]
    commit: Option<String>,
    /// Test counts before and after, in B:A form
    #[arg(long, value_parser = parse_run_tests)]
    tests: Option<(i64, i64)>,
    /// Failure detail text
    #[arg(long, conflicts_with = "detail_file")]
    detail: Option<String>,
    /// Read failure detail from a file
    #[arg(long)]
    detail_file: Option<PathBuf>,
    /// Open a BLOCKED inbox item for the stopped task
    #[arg(long)]
    stop: bool,
}

fn parse_run_tests(s: &str) -> Result<(i64, i64), String> {
    s.split_once(':')
        .and_then(|(before, after)| Some((before.parse().ok()?, after.parse().ok()?)))
        .filter(|&(before, after)| before >= 0 && after >= 0)
        .ok_or_else(|| String::from("expected non-negative test counts in B:A form"))
}

// clap owns every arg value; boxing just to shrink the variant would complicate parsing.
#[allow(
    clippy::large_enum_variant,
    reason = "only one workflow command is parsed per invocation, so boxing saves little"
)]
#[derive(Subcommand)]
enum WorkflowCmd {
    /// Submit a task to the workflow queue
    Submit {
        /// Task ID (lowercase letters, digits, '-' and '_')
        task_id: String,
        /// Absolute path to the main checkout
        #[arg(long)]
        repo: String,
        /// Path to the task file (default: <repo>/.agents/tasks/<id>.md)
        #[arg(long)]
        task_file: Option<String>,
        /// Gate command that verifies the task
        #[arg(long)]
        gate: Option<String>,
        /// Shell for the gate: cmd, pwsh, powershell, sh or bash (default: [workflow].gate_shell, then the platform shell)
        #[arg(long, value_name = "SHELL")]
        gate_shell: Option<String>,
        /// Tier: fast, mid, or strong
        #[arg(long)]
        tier: Option<String>,
        /// Manager terminal to notify on completion
        #[arg(long)]
        manager: Option<String>,
        /// Absolute path to the worktree
        #[arg(long)]
        worktree: Option<String>,
        /// Branch name for the worktree
        #[arg(long)]
        branch: Option<String>,
        /// BRANCHES.md entry updated when the run is ready (default: <repo dir>/<task id>; needs [workflow].update_branches = true)
        #[arg(long, value_name = "REPO/SLUG")]
        branch_entry: Option<String>,
        /// Base git ref for the worktree
        #[arg(long)]
        base: Option<String>,
        /// Reviewer template name
        #[arg(long)]
        review_template: Option<String>,
        /// Docs template name
        #[arg(long)]
        docs_template: Option<String>,
    },
    /// List workflow runs
    Ls {
        /// Include finished runs
        #[arg(long)]
        all: bool,
    },
    /// Show one workflow run
    Show {
        /// Task ID
        task_id: String,
    },
    /// Resume a paused workflow run
    Resume {
        /// Task ID
        task_id: String,
        /// Grant one extra round to a run stopped at the review limit
        #[arg(long)]
        extra_round: bool,
    },
    /// Cancel an active workflow run
    Cancel {
        /// Task ID
        task_id: String,
    },
}

#[derive(Subcommand)]
enum BranchCmd {
    /// Print the fields of an entry
    Get {
        /// Entry name (for example `feat/x`)
        entry: String,
        /// Path to BRANCHES.md
        #[arg(long, default_value = "BRANCHES.md")]
        file: PathBuf,
    },
    /// Set fields of an entry (creates it if missing)
    Set {
        /// Entry name (for example `feat/x`)
        entry: String,
        /// Fields to set, as KEY=VALUE
        #[arg(required = true, value_parser = parse_pair)]
        pairs: Vec<String>,
        /// Path to BRANCHES.md
        #[arg(long, default_value = "BRANCHES.md")]
        file: PathBuf,
        /// Worktree path of the entry's branch
        #[arg(long)]
        worktree: Option<String>,
    },
}

fn parse_pair(s: &str) -> Result<String, String> {
    if s.contains('=') {
        Ok(s.to_string())
    } else {
        Err(format!("đối số '{s}' phải có dạng khóa=giá-trị"))
    }
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// List skills found in the configured roots
    Ls,
    /// Print absolute SKILL.md paths for comma-separated skill names
    Resolve {
        /// Comma-separated skill names, in input order
        csv: String,
    },
}

#[derive(Subcommand)]
enum QuotaCmd {
    /// Remove a provider's quota history and flags
    Forget {
        /// Exact quota provider name
        provider: String,
    },
    /// Hide a quota provider and stop active quota polling/refreshes for it
    Disable {
        /// Exact quota provider name (`codex`, `codex@<account>`, or `opencode-go`)
        provider: String,
    },
    /// Re-enable a quota provider and run a one-shot quota check when transitioning from disabled
    Enable {
        /// Exact quota provider name (`codex`, `codex@<account>`, or `opencode-go`)
        provider: String,
    },
}

#[derive(Subcommand)]
enum BudgetCmd {
    /// Set a soft/hard budget for a scope
    Set {
        /// Budget scope: `task:<ID>` or `provider:<name>:<minutes>`
        scope: String,
        /// Soft limit (tokens or quota percent, depending on scope)
        #[arg(long)]
        soft: f64,
        /// Hard limit (tokens or quota percent, depending on scope)
        #[arg(long)]
        hard: f64,
        /// Action when the hard limit is hit: notify, interrupt or kill (task scopes; never applied to Codex/Claude), or block (provider scopes: refuse spawns of templates mapped to that provider)
        #[arg(long, default_value = "notify")]
        action: String,
    },
    /// List configured budgets
    Ls,
    /// Remove a configured budget
    Rm {
        /// Budget scope to remove
        scope: String,
    },
}

#[derive(Subcommand)]
enum ApprovalCmd {
    /// Grant an action for one lane/task. This command requires a user TTY.
    Add {
        lane: String,
        task: String,
        action: String,
        /// Absolute expiry deadline in epoch milliseconds (not a TTL); must be in the future
        #[arg(long)]
        expires_ms: Option<i64>,
        #[arg(long, default_value = "user approved")]
        reason: String,
    },
    /// List active or all grants
    Ls {
        #[arg(long)]
        all: bool,
    },
    /// Revoke a lane/task/action grant
    Revoke {
        lane: String,
        task: String,
        action: String,
    },
    /// Check whether an action is allowed (no TTY needed): exit 0 allowed, 5 requires human, 6 hard-prohibited
    Check {
        /// Action name (for example `spawn_worker`)
        action: String,
        /// Lane of the task grant
        #[arg(long)]
        lane: Option<String>,
        /// Task of the task grant
        #[arg(long)]
        task: Option<String>,
    },
}

#[derive(Subcommand)]
enum HookCmd {
    /// Read statusline JSON from stdin, record quota/context, and print one status line
    Statusline,
    /// Add statusLine to ~/.claude/settings.json without overwriting an existing one
    Install,
}

const SCAN_DAYS: i64 = 7;
const DAY_MS: i64 = 86_400_000;

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn agm_home() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("AGM_HOME") {
        anyhow::ensure!(!path.is_empty(), "AGM_HOME must not be empty");
        return Ok(PathBuf::from(path));
    }
    Ok(dirs::home_dir()
        .context("home directory is unavailable, set AGM_HOME")?
        .join(".agmag"))
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|err| err.exit());
    if let Cmd::Hook {
        cmd: HookCmd::Statusline,
    } = cli.cmd
    {
        match agm_home() {
            Ok(home) => println!("{}", ops::hook_statusline(&home, now_ms())),
            Err(err) => {
                eprintln!("agm: error: {err:#}");
                println!("agm");
            }
        }
        return ExitCode::SUCCESS;
    }
    // No database needed: `agm ratchet report` only reads review files.
    if let Cmd::Ratchet {
        cmd: RatchetCmd::Report { dir, threshold },
    } = &cli.cmd
    {
        let dir = dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(".agents/reviews"));
        let json = cli.json || !std::io::stdout().is_terminal();
        return match agmag::ratchet::scan_reviews(&dir, *threshold) {
            Ok(report) => match emit(json, &report, || {
                print!("{}", agmag::ratchet::report_text(&report))
            }) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("agm: error: {e:#}");
                    ExitCode::from(1)
                }
            },
            Err(e) => {
                let msg = format!("{e:#}");
                if json {
                    let line = serde_json::json!({ "error": msg }).to_string();
                    let _ = writeln!(std::io::stdout().lock(), "{line}");
                } else {
                    eprintln!("Error scanning reviews: {msg}");
                }
                ExitCode::from(2)
            }
        };
    }
    // No database needed: `agm sys` still works when ~/.agmag is missing or locked.
    if let Cmd::Sys { check, samples } = cli.cmd {
        let json = cli.json || (!check && !std::io::stdout().is_terminal());
        if check {
            let config = agm_home().and_then(|home| Config::load(&home.join("providers.toml")));
            let mut cfg = match config {
                Ok(cfg) => cfg,
                Err(e) => {
                    eprintln!("agm: error: {e:#}");
                    return ExitCode::from(1);
                }
            };
            if let Some(n) = samples {
                cfg.policy.spawn_cpu_samples = n;
            }
            let snapshot = agmag::sysmon::sample_health_snapshot(&cfg.policy);
            let checks = wsl::check_accounts(&cfg);
            let health = &snapshot.health;
            let payload = SysCheckJson {
                wsl: &checks,
                status: if health.is_busy() { "busy" } else { "ok" },
                busy: &health.busy,
                warnings: &health.warnings,
                ram_pct: snapshot.ram_pct,
                cpu_avg_pct: snapshot.cpu_avg_pct,
                cpu_samples: snapshot.cpu_samples,
            };
            let human = || {
                if health.is_busy() {
                    println!("busy: {}", health.busy.join(", "));
                } else if health.warnings.is_empty() {
                    println!("ok");
                } else {
                    println!("ok (warn: {})", health.warnings.join(", "));
                }
                for check in &checks {
                    print!("WSL {} ({}): ", check.account, check.distro);
                    if check.warnings.is_empty() {
                        println!("ok");
                    } else {
                        println!("warn: {}", check.warnings.join(", "));
                    }
                }
            };
            return match emit(json, &payload, human) {
                Ok(()) => {
                    if health.is_busy() {
                        ExitCode::from(7)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(e) => {
                    eprintln!("agm: error: {e:#}");
                    ExitCode::from(1)
                }
            };
        }
        return match agmag::sysmon::read_once() {
            Some(stats) => match emit(json, &stats, || print_sys(&stats)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("agm: error: {e:#}");
                    ExitCode::from(1)
                }
            },
            None => {
                eprintln!("agm: error: system metrics are not available on this platform");
                ExitCode::from(1)
            }
        };
    }
    match run(cli, &matches) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.is::<GateFailed>() => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("agm: error: {e:#}");
            if e.is::<GatePrecondition>() || e.is::<UnknownSkill>() {
                ExitCode::from(2)
            } else {
                ExitCode::from(agmag::actions::exit_code(&e))
            }
        }
    }
}

fn run_caller_allowed(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Send { .. }
            | Cmd::Inbox { .. }
            | Cmd::Ps { .. }
            | Cmd::Quota { cmd: None, .. }
            | Cmd::Log { .. }
            | Cmd::Ls { .. }
            | Cmd::Cost { .. }
            | Cmd::Scan { .. }
            | Cmd::Branch {
                cmd: BranchCmd::Get { .. }
            }
            | Cmd::Skills {
                cmd: SkillsCmd::Ls | SkillsCmd::Resolve { .. }
            }
            | Cmd::Workflow {
                cmd: WorkflowCmd::Ls { .. } | WorkflowCmd::Show { .. }
            }
            | Cmd::Run {
                cmd: RunCmd::Ls { .. }
                    | RunCmd::Show { .. }
                    | RunCmd::Prompt { .. }
                    | RunCmd::Check { .. }
            }
            | Cmd::Mcp { .. }
            | Cmd::Sys { .. }
            | Cmd::Daemon(DaemonArgs {
                cmd: Some(DaemonCmd::Status),
                ..
            })
            | Cmd::Hook {
                cmd: HookCmd::Statusline
            }
    )
}

fn run(cli: Cli, matches: &ArgMatches) -> Result<()> {
    let run_caller = ops::run_env().as_deref().map(ops::run_caller_party);
    if let Some(party) = &run_caller
        && !run_caller_allowed(&cli.cmd)
    {
        let (name, args) = matches.subcommand().context("missing command")?;
        let name = args
            .subcommand_name()
            .map_or_else(|| name.to_owned(), |sub| format!("{name} {sub}"));
        anyhow::bail!("headless run {party} may not use '{name}'");
    }
    if let Cmd::WslExec(WslExecArgs {
        distro,
        cd,
        account,
        argv,
    }) = &cli.cmd
    {
        let status = wsl::spawn_command(distro, cd, account, argv)?.status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let home = agm_home()?;
    let json = cli.json || !std::io::stdout().is_terminal();
    if let Cmd::Daemon(args) = &cli.cmd {
        return run_daemon(&home, args, json);
    }
    let cfg_path = home.join("providers.toml");
    // Chỉ nạp cấu hình khi lệnh cần: `policy off`, `kill`, `inbox`, `done` phải chạy được cả khi providers.toml hỏng.
    let cfg =
        || Config::load(&cfg_path).with_context(|| format!("đọc cấu hình {}", cfg_path.display()));
    let db_path = home.join("agm.db");
    let store = Store::open(&db_path)?;
    // Skills output follows --json only: piped sessions use `resolve` to fill skill_refs with plain paths.
    let explicit_json = cli.json;
    let now = now_ms();

    let scan_since_ms = match &cli.cmd {
        Cmd::Scan { days, since } => Some(match since {
            Some(s) => parse_local_date_ms(s, store.conn())?,
            None => now - (*days).clamp(0, 36_500) * DAY_MS,
        }),
        Cmd::Ls { days } => Some(now - (*days).clamp(0, 36_500).max(SCAN_DAYS) * DAY_MS),
        Cmd::Cost {
            by,
            days,
            window,
            summary,
        } => {
            let cfg_loaded = cfg()?;
            let target_since = cost_target_since_ms(
                store.conn(),
                &cfg_loaded,
                *by,
                *days,
                *window,
                *summary,
                now,
            );
            let need_backfill = coverage_status_with_config(&store, &cfg_loaded, target_since)?.1;
            let default_since = now - SCAN_DAYS * DAY_MS;
            Some(if need_backfill {
                target_since.min(default_since)
            } else {
                default_since
            })
        }
        Cmd::Log {
            session: Some(_), ..
        } => Some(now - SCAN_DAYS * DAY_MS),
        _ => None,
    };
    let stats = if let Some(since_ms) = scan_since_ms {
        scan(&store, &cfg()?, since_ms)?
    } else {
        Default::default()
    };

    match cli.cmd {
        Cmd::Hook {
            cmd: HookCmd::Statusline,
        }
        | Cmd::Sys { .. }
        | Cmd::Ratchet { .. }
        | Cmd::Daemon(_)
        | Cmd::WslExec(_) => anyhow::bail!(
            "internal dispatch error: {} must be handled before opening the store",
            matches.subcommand_name().unwrap_or("unknown command")
        ),
        Cmd::Hook {
            cmd: HookCmd::Install,
        } => ops::hook_install(&std::env::current_exe()?),
        Cmd::Ps { all } => {
            #[derive(Serialize)]
            struct PsRow<'a> {
                account: &'a str,
                #[serde(flatten)]
                terminal: &'a agmag::store::TerminalRow,
            }
            let terminals = store.terminals(!all)?;
            let rows: Vec<_> = terminals
                .iter()
                .map(|terminal| PsRow {
                    account: terminal.account(),
                    terminal,
                })
                .collect();
            emit(json, &rows, || print_terminals(&terminals))
        }
        Cmd::Send {
            to,
            kind,
            task,
            text,
        } => ops::send(
            &store,
            &to,
            &kind,
            task.as_deref(),
            &text.join(" "),
            json,
            now,
        ),
        Cmd::Inbox { all } => ops::inbox(&store, all, json),
        Cmd::Done {
            ids,
            kind,
            terminal,
            source,
        } => {
            let has_filters = kind.is_some() || terminal.is_some() || source.is_some();
            if ids.is_empty() && !has_filters {
                anyhow::bail!("usage: agm done <ID...> [--kind K] [--terminal T] [--source S]");
            }
            let explicit_source_blocked = source
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("blocked"));
            let parsed = if ids.is_empty() {
                None
            } else {
                Some(agmag::actions::parse_done_selectors(&ids)?)
            };
            let legacy_single = parsed.as_ref().is_some_and(|p| p.legacy_single) && !has_filters;
            let sel_ids = parsed.map(|p| p.ids).unwrap_or_default();

            let kind_filter = match kind {
                Some(k) => Some(
                    agmag::actions::normalize_done_kind(&k)
                        .ok_or_else(|| anyhow::anyhow!("unknown kind: {k}"))?,
                ),
                None => None,
            };
            let source_filter = match source {
                Some(s) => Some(
                    agmag::actions::normalize_done_source(&s)
                        .ok_or_else(|| anyhow::anyhow!("unknown source: {s}"))?,
                ),
                None => None,
            };
            let filters = agmag::actions::DoneFilters {
                kind: kind_filter,
                terminal,
                source: source_filter,
            };

            let report = agmag::actions::dismiss_done(
                &store,
                sel_ids,
                filters,
                explicit_source_blocked,
                legacy_single,
                now,
            )?;

            if legacy_single {
                let id = report.done.first().copied().unwrap_or(0);
                emit(json, &serde_json::json!({ "done": id }), || {
                    println!("Dismissed #{id}.")
                })
            } else if report.done.is_empty() && report.skipped.is_empty() {
                emit(
                    json,
                    &serde_json::json!({ "done": [], "skipped": [] }),
                    || {
                        println!("Nothing to dismiss.");
                    },
                )
            } else {
                emit(json, &report, || {
                    if !report.done.is_empty() {
                        let list = report
                            .done
                            .iter()
                            .map(|id| format!("#{id}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        println!("Dismissed {} item(s): {list}", report.done.len());
                    }
                    if !report.skipped.is_empty() {
                        let parts = report
                            .skipped
                            .iter()
                            .map(|s| format!("#{} ({})", s.id, s.reason))
                            .collect::<Vec<_>>()
                            .join(", ");
                        println!("Skipped {}: {parts}", report.skipped.len());
                    }
                })
            }
        }
        Cmd::Reply { id, text } => ops::reply(&store, id, &text.join(" "), now),
        Cmd::Spawn(SpawnArgs {
            account,
            template,
            task,
            role,
            name,
            cwd,
            ignore_health,
            text,
        }) => ops::spawn(
            &store,
            &cfg()?,
            &agmag::actions::SpawnReq {
                account,
                template,
                task,
                role,
                name,
                cwd,
                text,
            },
            ignore_health,
            now,
        ),
        Cmd::Kill { target, yes } => ops::stop(&store, &target, "kill", yes, now),
        Cmd::Interrupt { target, yes } => ops::stop(&store, &target, "interrupt", yes, now),
        Cmd::Rotate { target, yes } => ops::rotate(&store, &target, yes, now),
        Cmd::Manage {
            target,
            off,
            cmd,
            argv,
        } => ops::manage(&store, &target, off, cmd.as_deref(), &argv, now),
        Cmd::Cleanup { targets, all, yes } => ops::cleanup(&store, &targets, all, yes, json, now),
        Cmd::Mcp { role, skills } => {
            let (caller_terminal, role) = match run_caller {
                Some(party) => (Some(party), Some("worker".into())),
                None => (ops::hc_terminal(), role),
            };
            let hc = agmag::hc::HcCli::default();
            let git = agmag::git::GitCli;
            let mut ctx = McpCtx {
                store: &store,
                hc: &hc,
                git: &git,
                cfg_path: cfg_path.clone(),
                caller_terminal,
                clock: now_ms,
                role,
                skills_allow: None,
            };
            if let Some(requested) = skills {
                let catalog = agmag::skills::catalog(&cfg()?.skills);
                let restricted = mcp::restricted_role(&ctx).is_some();
                ctx.skills_allow = Some(mcp::allowed_skills(&requested, restricted, &catalog)?);
            }
            let stdin = std::io::stdin();
            mcp::serve(&ctx, stdin.lock(), std::io::stdout().lock())
        }
        Cmd::Skills { cmd: SkillsCmd::Ls } => ops::skills_ls(&cfg()?, explicit_json),
        Cmd::Skills {
            cmd: SkillsCmd::Resolve { csv },
        } => ops::skills_resolve(&cfg()?, &home, &csv, explicit_json),
        Cmd::Branch {
            cmd: BranchCmd::Get { entry, file },
        } => ops::branch_get(&file, &entry, json),
        Cmd::Branch {
            cmd:
                BranchCmd::Set {
                    entry,
                    pairs,
                    file,
                    worktree,
                },
        } => ops::branch_set(
            &store,
            &file,
            &entry,
            &pairs,
            worktree.as_deref(),
            json,
            &cfg()?,
        ),
        Cmd::Budget {
            cmd:
                BudgetCmd::Set {
                    scope,
                    soft,
                    hard,
                    action,
                },
        } => ops::budget_set(&store, &scope, soft, hard, &action),
        Cmd::Budget { cmd: BudgetCmd::Ls } => ops::budget_ls(&store, json, now),
        Cmd::Budget {
            cmd: BudgetCmd::Rm { scope },
        } => {
            if !store.rm_budget(&scope)? {
                anyhow::bail!("không có ngân sách {scope}");
            }
            Ok(())
        }
        Cmd::Approval {
            cmd:
                ApprovalCmd::Add {
                    lane,
                    task,
                    action,
                    expires_ms,
                    reason,
                },
        } => {
            // Kiểm người gọi trước mọi kiểm đầu vào: agent chỉ nhận đúng một lỗi "không phải người".
            let hc = agmag::hc::HcCli::default();
            let term = ops::hc_terminal();
            agmag::actions::require_human(
                &store,
                &hc,
                term.as_deref(),
                std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
                "approval add chỉ người dùng ở terminal tương tác (TTY) mới được tạo",
            )?;
            agmag::actions::validate_expires_ms(expires_ms, now)?;
            let grant = agmag::actions::validate_new_grant(&lane, &task, &action)?;
            let (lane, task, action) = (grant.lane, grant.task, grant.action);
            let id = store.add_approval_grant(&agmag::store::ApprovalGrant {
                lane: Some(lane.clone()),
                task: Some(task.clone()),
                action: action.clone(),
                approved_by: "user".into(),
                approved_ms: now,
                expires_ms,
                revoked_ms: None,
                reason,
                ..Default::default()
            })?;
            store.log_action(
                "user",
                "approval_add",
                &format!("{lane}/{task}:{action}"),
                "approved",
                true,
                now,
            )?;
            emit(json, &serde_json::json!({"id": id}), || {
                println!("Approval #{id} added.")
            })?;
            Ok(())
        }
        Cmd::Approval {
            cmd: ApprovalCmd::Ls { all },
        } => {
            let grants = store.approval_grants(!all, now)?;
            emit(json, &serde_json::json!({"grants": grants}), || {
                for grant in grants {
                    println!("{}", agmag::actions::grant_human_line(&grant, now));
                }
            })?;
            Ok(())
        }
        Cmd::Approval {
            cmd: ApprovalCmd::Revoke { lane, task, action },
        } => {
            let hc = agmag::hc::HcCli::default();
            let term = ops::hc_terminal();
            agmag::actions::require_human(
                &store,
                &hc,
                term.as_deref(),
                std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
                "approval revoke chỉ người dùng ở terminal tương tác (TTY) mới được thu hồi",
            )?;
            let lane = agmag::actions::normalize_key(&lane);
            let task = agmag::actions::normalize_key(&task);
            let action = agmag::actions::normalize_action(&action);
            agmag::actions::revoke_grant(&store, &lane, &task, &action, now)?;
            store.log_action(
                "user",
                "approval_revoke",
                &format!("{lane}/{task}:{action}"),
                "revoked",
                true,
                now,
            )?;
            emit(json, &serde_json::json!({"revoked": true}), || {
                println!("Approval revoked.")
            })?;
            Ok(())
        }
        Cmd::Approval {
            cmd: ApprovalCmd::Check { action, lane, task },
        } => {
            let decision = agmag::actions::decide(
                &store,
                &cfg()?,
                &action,
                lane.as_deref(),
                task.as_deref(),
                now,
            )?;
            let action = agmag::actions::normalize_action(&action);
            let lane = lane.as_deref().map(agmag::actions::normalize_key);
            let task = task.as_deref().map(agmag::actions::normalize_key);
            emit(
                json,
                &decision.to_json(&action, lane.as_deref(), task.as_deref()),
                || {
                    println!(
                        "{}",
                        decision.human_line(&action, lane.as_deref(), task.as_deref())
                    )
                },
            )?;
            // `check` là lệnh chỉ đọc: không ghi bảng actions (kể cả khi bị từ chối).
            if decision.decision != agmag::actions::ApprovalDecision::Allowed {
                return Err(agmag::actions::ApprovalRefused {
                    decision: decision.decision,
                    action: action.to_string(),
                    source: decision.source,
                }
                .into());
            }
            Ok(())
        }
        Cmd::Policy { state } => match state.as_str() {
            "status" => {
                let on = agmag::policy::enabled(&store)?;
                emit(json, &serde_json::json!({ "enabled": on }), || {
                    println!("policy: {}", if on { "ON" } else { "OFF" })
                })
            }
            s => {
                store.set_setting("policy", s)?;
                store.log_action(
                    &ops::hc_terminal().unwrap_or_else(|| "user".into()),
                    "policy",
                    s,
                    "",
                    true,
                    now,
                )?;
                emit(json, &serde_json::json!({ "enabled": s == "on" }), || {
                    println!(
                        "policy: {}",
                        if s == "on" {
                            "ON"
                        } else {
                            "OFF — no automatic actions"
                        }
                    )
                })
            }
        },
        Cmd::Link { terminal, session } => ops::link(&store, &terminal, &session),
        Cmd::Ask {
            model,
            timeout,
            question,
        } => {
            let q = question.join(" ");
            let out = agmag::ask::run_agy(&q, model.as_deref(), timeout)?;
            let text = agmag::ask::record(&store, &out, &q, model.as_deref(), now)?;
            emit(json, &out, || println!("{text}"))
        }
        Cmd::Tui { refresh, plain } => {
            let mut reloader = agmag::config::QuotaPolicyReloader::load(cfg_path.clone())?;
            let scan_cfg = std::sync::Arc::new(cfg()?);
            let recent = |s: &Store| scan(s, &scan_cfg, now_ms() - SCAN_DAYS * DAY_MS).map(|_| ());
            let backfill_cfg = std::sync::Arc::clone(&scan_cfg);
            let backfill = move |s: &Store, since: i64| scan(s, &backfill_cfg, since).map(|_| ());
            if plain {
                tui::run(&store, &db_path, &mut reloader, refresh, recent, backfill)
            } else {
                tui::run_app(&store, &db_path, &mut reloader, refresh, recent, backfill)
            }
        }
        Cmd::Board { project, refresh } => {
            let hc = agmag::hc::HcCli::default();
            agmag::board::require_human(&store, &hc)?;
            let mut reloader = agmag::config::QuotaPolicyReloader::load(cfg_path.clone())?;
            let scan_cfg = cfg()?;
            let mut cache = agmag::project::RootCache::new();
            let key = match project.as_deref() {
                Some(q) => Some(agmag::board::resolve_project(
                    &store,
                    reloader.config(),
                    &mut cache,
                    q,
                )?),
                None => None,
            };
            agmag::board::run(
                &store,
                &mut reloader,
                &hc,
                key,
                refresh,
                &mut |s: &Store| scan(s, &scan_cfg, now_ms() - SCAN_DAYS * DAY_MS).map(|_| ()),
            )
        }
        Cmd::Scan { .. } => emit(json, &stats_json(&stats), || {
            println!(
                "Scanned {} files, {} new lines ({} events, {} unknown lines, {} bad lines).",
                stats.files, stats.lines, stats.events, stats.unknown, stats.bad
            )
        }),
        Cmd::Ls { days } => {
            let rows = report::sessions(&store, &cfg()?, now - days.clamp(0, 36_500) * DAY_MS)?;
            emit(json, &rows, || print_sessions(&rows))
        }
        Cmd::Cost {
            by,
            days,
            window,
            summary,
        } => {
            let cfg_loaded = cfg()?;
            if summary {
                let sum = report::usage_summary(&store, &cfg_loaded, now)?;
                emit(json, &sum, || print_summary(&sum))
            } else {
                let since_ms =
                    cost_target_since_ms(store.conn(), &cfg_loaded, by, days, window, false, now);
                let rows = report::cost(&store, &cfg_loaded, by, since_ms)?;
                emit(json, &rows, || print_cost(&rows, by))
            }
        }
        Cmd::Quota {
            cmd: Some(QuotaCmd::Forget { provider }),
            ..
        } => {
            require_operator(&home, "quota forget")?;
            let rows = forget_quota(&store, &provider)?;
            emit(
                explicit_json,
                &serde_json::json!({"provider": provider, "rows": rows}),
                || println!("forgot quota provider {provider} ({rows} rows)"),
            )
        }
        Cmd::Quota {
            cmd: Some(QuotaCmd::Disable { provider }),
            ..
        } => {
            require_operator(&home, "quota disable")?;
            let changed = agmag::config::set_quota_disabled(&cfg_path, &provider, true)?;
            emit(
                explicit_json,
                &serde_json::json!({
                    "provider": provider,
                    "disabled": true,
                    "changed": changed,
                    "refresh": "skipped",
                }),
                || {
                    if changed {
                        println!("disabled quota provider {provider}");
                    } else {
                        println!("quota provider {provider} is already disabled");
                    }
                },
            )
        }
        Cmd::Quota {
            cmd: Some(QuotaCmd::Enable { provider }),
            ..
        } => {
            require_operator(&home, "quota enable")?;
            let changed = agmag::config::set_quota_disabled(&cfg_path, &provider, false)
                .with_context(|| format!("failed to save enabled state for {provider}"))?;
            if !changed {
                return emit(
                    explicit_json,
                    &serde_json::json!({
                        "provider": provider,
                        "disabled": false,
                        "changed": false,
                        "refresh": "skipped",
                    }),
                    || println!("quota provider {provider} is already enabled"),
                );
            }
            let cfg_loaded = Config::load(&cfg_path)?;
            match refresh_single_quota_provider(&store, &cfg_loaded, &provider, now) {
                Ok(SingleQuotaRefresh::Skipped) => emit(
                    explicit_json,
                    &serde_json::json!({
                        "provider": provider,
                        "disabled": false,
                        "changed": true,
                        "refresh": "skipped",
                    }),
                    || {
                        println!(
                            "enabled quota provider {provider} (account not configured; refresh skipped)"
                        )
                    },
                ),
                Ok(SingleQuotaRefresh::Ok { has_data, poll_min }) => emit(
                    explicit_json,
                    &serde_json::json!({
                        "provider": provider,
                        "disabled": false,
                        "changed": true,
                        "refresh": "ok",
                        "has_data": has_data,
                        "auto_poll_enabled": poll_min > 0,
                    }),
                    || {
                        if has_data {
                            println!("enabled quota provider {provider} (refreshed)");
                        } else {
                            println!(
                                "enabled quota provider {provider} (refreshed; no quota data returned yet)"
                            );
                        }
                        if poll_min == 0 {
                            println!(
                                "note: automatic polling is off (poll interval is 0 min); set a positive poll interval in providers.toml for periodic refreshes"
                            );
                        }
                    },
                ),
                Err(err) => {
                    if explicit_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "provider": provider,
                                "disabled": false,
                                "changed": true,
                                "refresh": "failed",
                                "error": format!("{err:#}"),
                            }))?
                        );
                    }
                    Err(anyhow::anyhow!(
                        "enabled quota provider {provider} (state saved), but quota refresh failed: {err:#}"
                    ))
                }
            }
        }
        Cmd::Quota {
            refresh,
            account: filter,
            cmd: None,
        } => {
            let cfg_loaded = cfg()?;
            let mut accounts = cfg_loaded.effective_accounts();
            if let Some(name) = filter.as_deref() {
                anyhow::ensure!(accounts.contains_key(name), "unknown account: {name}");
                accounts.retain(|key, _| key == name);
            }
            scan_accounts(&store, &accounts, now - SCAN_DAYS * DAY_MS)?;
            if refresh {
                for (name, account) in accounts {
                    for tool in &account.tools {
                        match tool.as_str() {
                            "agy" => match agmag::agy_quota::fetch_usage_for_account(&account)
                                .and_then(|out| {
                                    agmag::agy_quota::record_usage_for_account(
                                        &store, &out, now, &name,
                                    )
                                }) {
                                Ok(p) if p.unknown > 0 => {
                                    let ids = if p.unknown_ids.is_empty() {
                                        String::new()
                                    } else {
                                        format!(": {}", p.unknown_ids.join(", "))
                                    };
                                    eprintln!(
                                        "agm: skipped {} unrecognized agy quota bucket(s){ids}",
                                        p.unknown
                                    );
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    eprintln!("agm: could not read agy quota ({name}): {e:#}")
                                }
                            },
                            "codex" => {
                                let provider = Config::provider_for_account("codex", &name);
                                if !cfg_loaded.policy.quota_disabled(&provider) {
                                    match agmag::codex_quota::fetch_usage_for_account(&account)
                                        .and_then(|out| {
                                            agmag::codex_quota::record_usage_for_account(
                                                &store, &out, now, &name,
                                            )
                                        }) {
                                        Ok(_) => {}
                                        Err(e) => {
                                            eprintln!(
                                                "agm: could not read codex quota ({name}): {e:#}"
                                            )
                                        }
                                    }
                                }
                            }
                            "opencode" if name == DEFAULT_ACCOUNT => {
                                if !cfg_loaded.policy.quota_disabled("opencode-go") {
                                    match agmag::opencode_quota::fetch_usage().and_then(|out| {
                                        agmag::opencode_quota::record_usage(&store, &out, now)
                                    }) {
                                        Ok(p) if p.unknown > 0 => eprintln!(
                                            "agm: skipped {} unrecognized opencode-go quota meter(s)",
                                            p.unknown
                                        ),
                                        Ok(_) => {}
                                        Err(e) => {
                                            eprintln!(
                                                "agm: could not read opencode-go quota: {e:#}"
                                            )
                                        }
                                    }
                                }
                            }

                            _ => {}
                        }
                    }
                }
            }
            let now_s = now / 1000;
            // Read the visible and hidden lists from the same SQLite snapshot.
            let snapshot = store.conn().unchecked_transaction()?;
            let mut rows = report::quota_with_config(&store, &cfg_loaded, now_s)?;
            if let Some(name) = filter.as_deref() {
                rows.retain(|r| Config::split_account_provider(&r.provider).1 == name);
            }
            let footer = if json {
                None
            } else {
                quota_footer(&store, &cfg_loaded, now_s, filter.as_deref())?
            };
            snapshot.commit()?;
            emit(json, &rows, || {
                println!("{}", quota_table(&rows, now_s));
                if let Some(footer) = footer {
                    println!("{footer}");
                }
            })
        }
        // Only ls and show use implicit JSON so runner scripts can keep parsing text.
        Cmd::Run { cmd } => match cmd {
            RunCmd::Start(RunStartArgs {
                tool,
                model,
                worktree,
                prompt,
                prompt_file,
                task,
                title,
                plan,
                batch,
                log,
                retake_of,
                note,
            }) => ops::run_start(
                &store,
                StartReq {
                    tool: tool.unwrap_or_default(),
                    model,
                    worktree,
                    prompt,
                    task,
                    title,
                    plan,
                    batch,
                    log_path: log,
                    retake_of,
                    note,
                },
                prompt_file.as_deref(),
                explicit_json,
                now,
            ),
            RunCmd::Finish(RunFinishArgs {
                id,
                status,
                reason,
                exit,
                commit,
                tests,
                detail,
                detail_file,
                stop,
            }) => ops::run_finish(
                &store,
                id,
                FinishReq {
                    status,
                    reason,
                    exit_code: exit,
                    commit,
                    tests,
                    detail,
                    stop,
                },
                detail_file.as_deref(),
                explicit_json,
                now,
            ),
            RunCmd::Ls {
                all,
                batch,
                task,
                limit,
            } => ops::run_ls(
                &store,
                &RunFilter {
                    all,
                    batch,
                    task,
                    limit,
                    now_ms: now,
                },
                json,
            ),
            RunCmd::Show { id } => ops::run_show(&store, id, json, now),
            RunCmd::Prompt { id, note } => ops::run_prompt(&store, id, note.as_deref()),
            RunCmd::Cancel { batch } => ops::run_cancel(&store, &batch, explicit_json, now),
            RunCmd::Check { batch } => ops::run_check(&store, &batch),
        },
        Cmd::Messages {
            cmd:
                MessagesCmd::Prune {
                    older_than,
                    dry_run,
                },
        } => ops::messages_prune(&store, &older_than, dry_run, now),
        Cmd::Workflow { cmd } => match cmd {
            WorkflowCmd::Submit {
                task_id,
                repo,
                task_file,
                gate,
                gate_shell,
                tier,
                manager,
                worktree,
                branch,
                branch_entry,
                base,
                review_template,
                docs_template,
            } => ops::workflow_submit(
                &store,
                &cfg()?,
                &agmag::git::GitCli,
                &agmag::workflow::SubmitReq {
                    task_id,
                    repo_cwd: repo,
                    task_file,
                    gate,
                    gate_shell,
                    tier,
                    manager,
                    worktree,
                    branch,
                    branch_entry,
                    base,
                    review_template,
                    docs_template,
                },
                &ops::caller(&store, false, None)?,
                json,
                now,
            ),
            WorkflowCmd::Ls { all } => ops::workflow_ls(&store, !all, json),
            WorkflowCmd::Show { task_id } => ops::workflow_show(&store, &task_id, json),
            WorkflowCmd::Resume {
                task_id,
                extra_round,
            } => ops::workflow_resume(
                &store,
                &task_id,
                &ops::hc_terminal().unwrap_or_else(|| "user".into()),
                extra_round,
                json,
                now,
            ),
            WorkflowCmd::Cancel { task_id } => ops::workflow_cancel(
                &store,
                &cfg()?,
                &task_id,
                &ops::hc_terminal().unwrap_or_else(|| "user".into()),
                json,
                now,
            ),
        },
        Cmd::Gate {
            cmd:
                GateCmd::Run {
                    worktree,
                    base,
                    gates,
                    shell,
                    entry,
                    task,
                },
        } => {
            let req = GateRunReq {
                caller_terminal: ops::hc_terminal(),
                worktree,
                base,
                gates,
                shell,
                entry,
                task,
            };
            let report = run_gate(&store, &cfg()?, &GitCli, &ShellGate, &req, now)?;
            emit(json, &report, || {
                if !report.output.is_empty() {
                    println!("{}", report.output.trim_end());
                }
                let status = if report.ok { "PASS" } else { "FAIL" };
                let head = report.head_sha.get(..12).unwrap_or(&report.head_sha);
                println!("gate: {status} head={head}");
            })?;
            anyhow::ensure!(report.ok, GateFailed);
            Ok(())
        }
        Cmd::Log {
            session,
            limit,
            full,
            grep,
            task,
            kind,
        } => {
            let filtering = grep.is_some() || task.is_some() || kind.is_some();
            if let Some(session) = session {
                anyhow::ensure!(
                    !filtering,
                    "session and --grep/--task/--kind cannot be combined"
                );
                let turns = report::turns(&store, &session, limit)?;
                if full {
                    let (_, path) = report::resolve_session(&store, &session)?;
                    if path.starts_with("opencode://") || path.starts_with("agy://") {
                        anyhow::bail!(
                            "--full chỉ dùng cho phiên Codex/Claude (log jsonl); phiên này lưu trong CSDL của {}",
                            path.split(':').next().unwrap_or("")
                        );
                    }
                    let raw = turns
                        .iter()
                        .map(|t| raw_line(&path, t.byte_offset))
                        .collect::<Result<Vec<_>>>()?;
                    emit(true, &raw, || {})
                } else {
                    emit(json, &turns, || {
                        let mut t = table(&["time (UTC)", "role", "summary"]);
                        for turn in &turns {
                            t.add_row(vec![
                                hhmm(turn.ts_ms),
                                format!("{:?}", turn.role).to_lowercase(),
                                turn.summary.clone(),
                            ]);
                        }
                        println!("{t}");
                    })
                }
            } else {
                anyhow::ensure!(
                    filtering && !full,
                    "usage: agm log <SESSION> | agm log --grep TEXT [--task ID] [--kind KIND]"
                );
                let hits = agmag::history::search(
                    &store,
                    &agmag::history::LogQuery {
                        grep,
                        task,
                        kind,
                        limit,
                    },
                )?;
                emit(json, &hits, || {
                    let mut t = table(&["time (UTC)", "source", "kind", "actor → target", "text"]);
                    for h in &hits {
                        let text = h.text.replace(['\r', '\n'], " ");
                        let text = if text.chars().count() > 120 {
                            format!("{}…", text.chars().take(119).collect::<String>())
                        } else {
                            text
                        };
                        t.add_row(vec![
                            hhmm(h.ts_ms),
                            h.source.clone(),
                            h.kind.clone(),
                            format!("{} → {}", h.actor, h.target),
                            text,
                        ]);
                    }
                    println!("{t}");
                })
            }
        }
    }
}

fn parse_local_date_ms(s: &str, conn: &rusqlite::Connection) -> Result<i64> {
    let parts: Vec<&str> = s.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        anyhow::bail!("ngày '{s}' không đúng định dạng YYYY-MM-DD");
    };
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i64>(), m.parse::<i64>(), d.parse::<i64>()) else {
        anyhow::bail!("ngày '{s}' không đúng định dạng YYYY-MM-DD");
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        anyhow::bail!("ngày '{s}' không hợp lệ");
    }
    let mid_s = days_from_civil(y, m, d) * 86_400;
    let mut off = sqlite_offset_at(conn);
    let o = off(mid_s);
    let o2 = off(mid_s - o);
    Ok((mid_s - o2) * 1000)
}

/// Quét log Codex/Claude/agy (theo tệp) và OpenCode (theo CSDL). Một nguồn lỗi không làm hỏng nguồn khác.
/// Chỉ tiến mốc `covered_since` cho từng nguồn tệp khi nguồn đó quét xong với `skipped == 0`.
fn scan(store: &Store, cfg: &Config, since_ms: i64) -> Result<agmag::ingest::IngestStats> {
    scan_accounts(store, &cfg.effective_accounts(), since_ms)
}

fn scan_accounts(
    store: &Store,
    accounts: &std::collections::BTreeMap<String, agmag::config::AccountCfg>,
    since_ms: i64,
) -> Result<agmag::ingest::IngestStats> {
    let mut stats = agmag::ingest::IngestStats::default();
    for (name, account) in accounts {
        let wsl = account.env == AccountEnv::Wsl;
        let distro = account.distro.as_deref().unwrap_or_default();
        let detected_home = std::cell::OnceCell::new();
        let wsl_home = |dir: Option<&str>| {
            // Both WSL resolvers ignore home for an explicit directory.
            if dir.is_some() {
                return Ok("");
            }
            if let Some(home) = account.home.as_deref() {
                return Ok(home);
            }
            detected_home
                .get_or_init(|| wsl::detect_wsl_home(distro))
                .as_deref()
        };
        for tool in &account.tools {
            let provider = Config::provider_for_account(tool, name);
            let (source, dir) = match tool.as_str() {
                "codex" => (Source::Codex, account.codex_dir.as_deref()),
                "agy" => (Source::Agy, account.agy_dir.as_deref()),
                "claude" if name == DEFAULT_ACCOUNT => (Source::Claude, None),
                "opencode" if name == DEFAULT_ACCOUNT => (Source::OpenCode, None),
                _ => continue,
            };
            let path = if wsl {
                match wsl_home(dir) {
                    Ok(home) if source == Source::Codex => {
                        wsl::resolve_wsl_codex_root(distro, home, dir)
                    }
                    Ok(home) => wsl::resolve_wsl_agy_root(distro, home, dir),
                    Err(err) => {
                        eprintln!("agm: skipped {provider}: {err:#}");
                        stats.skipped += 1;
                        continue;
                    }
                }
                .context("unavailable log directory")
            } else if let Some(dir) = dir {
                (!dir.trim().is_empty())
                    .then(|| PathBuf::from(dir))
                    .context("unavailable log directory")
            } else {
                local_source_path(source)
            };
            let root = match path.as_deref() {
                // A missing directory is not evidence that the whole time range was scanned.
                Ok(root) if tool != "opencode" && !root.is_dir() => {
                    eprintln!("agm: skipped {provider}: unavailable log directory");
                    stats.skipped += 1;
                    continue;
                }
                Ok(root) => root,
                Err(err) => {
                    eprintln!("agm: skipped {provider}: {err:#}");
                    stats.skipped += 1;
                    continue;
                }
            };
            if tool == "opencode" {
                match agmag::opencode::ingest_opencode(store, root) {
                    Ok(oc) => stats.add(&oc),
                    Err(err) => {
                        eprintln!("agm: skipped opencode.db: {err:#}");
                        stats.skipped += 1;
                    }
                }
                continue;
            }
            let result = match tool.as_str() {
                "agy" => {
                    agmag::agy::ingest_agy_for_account(store, root, since_ms, name, account.env)
                }
                "codex" => ingest_source_for_account(store, Source::Codex, root, since_ms, name),
                _ => ingest_source_for_account(store, Source::Claude, root, since_ms, name),
            };
            match result {
                Ok(part) => {
                    if part.skipped == 0 {
                        store.update_covered_since(&provider, since_ms)?;
                    }
                    stats.add(&part);
                }
                Err(err) if wsl || tool == "agy" => {
                    eprintln!("agm: skipped {provider}: {err:#}");
                    stats.skipped += 1;
                }
                Err(err) => return Err(err),
            }
        }
    }
    Ok(stats)
}

fn print_terminals(rows: &[agmag::store::TerminalRow]) {
    let mut t = table(&[
        "terminal", "account", "name", "agent", "status", "task", "role", "session", "where",
    ]);
    for r in rows {
        t.add_row(vec![
            r.address.clone(),
            r.account().to_owned(),
            r.name.clone().unwrap_or_default(),
            r.app.clone().unwrap_or_else(|| "?".into()),
            format!(
                "{}{}",
                r.status.clone().unwrap_or_else(|| r.state.clone()),
                r.kind
                    .as_deref()
                    .map(|k| format!(" ({k})"))
                    .unwrap_or_default()
            ),
            r.task.clone().unwrap_or_default(),
            r.role.clone().unwrap_or_default(),
            r.session
                .map(|s| format!("#{s} {}", r.link_source.as_deref().unwrap_or("")))
                .unwrap_or_default(),
            r.cwd.clone().unwrap_or_default(),
        ]);
    }
    println!("{t}");
}

fn run_daemon(home: &Path, args: &DaemonArgs, json: bool) -> Result<()> {
    let paths = DaemonPaths::new(home);
    match &args.cmd {
        Some(DaemonCmd::Status) => return daemon_status(&paths, json),
        Some(DaemonCmd::Stop { timeout } | DaemonCmd::Restart { timeout, .. }) => {
            let restarting = matches!(args.cmd, Some(DaemonCmd::Restart { .. }));
            require_operator(
                home,
                if restarting {
                    "daemon restart"
                } else {
                    "daemon stop"
                },
            )?;
            let kill = |pid, start_time| {
                // TerminateProcess is asynchronous; stop() decides success by the released lock.
                agmag::proc::kill_tree(pid, Some(start_time))?;
                Ok(())
            };
            let timeout_duration = std::time::Duration::from_secs(*timeout);
            let (outcome, started) = if let Some(DaemonCmd::Restart { interval, .. }) = &args.cmd {
                let interval = daemon_ctl::resolve_interval(interval.or(args.interval), &paths)?;
                let exe = std::env::current_exe()?;
                let (outcome, record) =
                    daemon_ctl::restart(&paths, timeout_duration, &kill, &|| {
                        daemon_ctl::spawn_background(&exe, interval, &paths)
                    })?;
                (outcome, record.map(|record| (record, interval)))
            } else {
                (daemon_ctl::stop(&paths, timeout_duration, &kill)?, None)
            };
            match outcome {
                StopOutcome::Graceful => println!("stopped"),
                StopOutcome::Forced => println!("stopped (forced after {timeout}s)"),
                StopOutcome::NotRunning => println!("not running"),
                StopOutcome::Refused(reason) => anyhow::bail!("{reason}"),
            }
            if let Some((record, interval)) = started {
                println!(
                    "agm daemon started (pid {}, interval {}s, log {})",
                    record.pid,
                    interval,
                    paths.log.display()
                );
            }
            return Ok(());
        }
        None if args.bg => {
            require_operator(home, "daemon --bg")?;
            let interval = daemon_ctl::resolve_interval(args.interval, &paths)?;
            let record = daemon_ctl::spawn_background(&std::env::current_exe()?, interval, &paths)?;
            println!(
                "agm daemon started (pid {}, interval {}s, log {})",
                record.pid,
                interval,
                paths.log.display()
            );
            return Ok(());
        }
        None => {}
    }
    if let Some(file) = &args.replay {
        let store = Store::open(&home.join("agm.db"))?;
        let n = ops::daemon_replay(&store, file, now_ms())?;
        agmag::correlate::link_all(&store)?;
        return emit(json, &serde_json::json!({ "applied": n }), || {
            println!("Applied {n} events.")
        });
    }

    let interval = daemon_ctl::resolve_interval(args.interval, &paths)?;
    let (_guard, (store, cfg, mut quota_reloader)) =
        daemon_ctl::acquire_initialized(&paths, interval, || {
            let cfg_path = home.join("providers.toml");
            let reloader = agmag::config::QuotaPolicyReloader::load(cfg_path.clone())
                .with_context(|| format!("đọc cấu hình {}", cfg_path.display()))?;
            let cfg = Config::load(&cfg_path)
                .with_context(|| format!("đọc cấu hình {}", cfg_path.display()))?;
            let store = Store::open(&home.join("agm.db"))?;
            Ok((store, cfg, reloader))
        })?;
    // Hạn mức agy: gọi `agy --print /usage` thưa và trên luồng riêng; lỗi chỉ cảnh báo.
    let mut agy_quota = Vec::new();
    let mut codex_quota = Vec::new();
    let mut opencode_enabled = false;
    for (name, account) in cfg.effective_accounts() {
        for tool in &account.tools {
            let acct = account.clone();
            match tool.as_str() {
                "agy" => agy_quota.push(agmag::agy_quota::AgyQuotaPoller::new_for_account(
                    cfg.policy.agy_quota_poll_min,
                    name.clone(),
                    std::sync::Arc::new(move || agmag::agy_quota::fetch_usage_for_account(&acct)),
                )),
                "codex" => codex_quota.push(agmag::codex_quota::CodexQuotaPoller::new_for_account(
                    cfg.policy.codex_quota_poll_min,
                    name.clone(),
                    std::sync::Arc::new(move || agmag::codex_quota::fetch_usage_for_account(&acct)),
                )),
                "opencode" if name == DEFAULT_ACCOUNT => opencode_enabled = true,
                _ => {}
            }
        }
    }
    let mut opencode_quota = agmag::opencode_quota::OpenCodeQuotaPoller::new(
        cfg.policy.opencode_quota_poll_min,
        std::sync::Arc::new(agmag::opencode_quota::fetch_usage),
    );
    ops::daemon_loop(
        &store,
        &cfg,
        interval,
        |s| {
            quota_reloader.refresh();
            let policy = &quota_reloader.config().policy;
            scan(s, &cfg, now_ms() - SCAN_DAYS * DAY_MS)?;
            for poller in &mut agy_quota {
                poller.tick(s, now_ms())?;
            }
            for poller in &mut codex_quota {
                let enabled = !policy.quota_disabled(&poller.provider());
                poller.tick_with_enabled(s, now_ms(), enabled)?;
            }
            if opencode_enabled {
                let enabled = !policy.quota_disabled("opencode-go");
                opencode_quota.tick_with_enabled(s, now_ms(), enabled)?;
            }
            Ok(())
        },
        || daemon_ctl::stop_requested(&paths),
    )
}

fn require_operator(home: &Path, what: &str) -> Result<()> {
    if let Some(terminal) = ops::hc_terminal() {
        let db = home.join("agm.db");
        if db.try_exists()?
            && let Some(row) = Store::open(&db)?.terminal(&terminal)?
            && row.role.as_deref() == Some("worker")
        {
            anyhow::bail!("worker terminals may not run agm {what}");
        }
    }
    Ok(())
}

fn daemon_status(paths: &DaemonPaths, json: bool) -> Result<()> {
    match daemon_ctl::status(paths)? {
        DaemonState::Running(record) => emit(
            json,
            &serde_json::json!({
                "running": true, "pid": record.pid, "start_time": record.start_time,
                "started_ms": record.started_ms, "version": record.version,
                "interval": record.interval,
            }),
            || match record.interval {
                Some(interval) => println!(
                    "agm daemon is running (pid {}, interval {}s)",
                    record.pid, interval
                ),
                None => println!("agm daemon is running (pid {})", record.pid),
            },
        ),
        DaemonState::NotRunning { stale_pid } => emit(
            json,
            &serde_json::json!({ "running": false, "stale_pid": stale_pid }),
            || match stale_pid {
                Some(record) => println!("agm daemon is not running (stale pid {})", record.pid),
                None => println!("agm daemon is not running"),
            },
        ),
    }
}

fn emit<T: Serialize + ?Sized>(json: bool, value: &T, human: impl FnOnce()) -> Result<()> {
    if json {
        // Dùng writeln! có `?` để lỗi ghi stdout (vd pipe đóng) trả về cho caller thay vì panic.
        writeln!(
            std::io::stdout().lock(),
            "{}",
            serde_json::to_string_pretty(value)?
        )?;
    } else {
        human();
    }
    Ok(())
}

fn stats_json(s: &agmag::ingest::IngestStats) -> serde_json::Value {
    serde_json::json!({"files": s.files, "lines": s.lines, "events": s.events, "unknown": s.unknown, "bad": s.bad, "skipped": s.skipped})
}

/// Đọc nguyên một dòng log tại vị trí byte (chỉ đọc).
fn raw_line(path: &str, offset: u64) -> Result<serde_json::Value> {
    let mut f = File::open(path).with_context(|| format!("mở {path}"))?;
    f.seek(SeekFrom::Start(offset))?;
    let mut line = String::new();
    BufReader::new(f).read_line(&mut line)?;
    Ok(serde_json::from_str(line.trim_end()).unwrap_or(serde_json::Value::String(line)))
}

pub(crate) fn table(header: &[&str]) -> Table {
    let mut t = Table::new();
    t.load_style(UTF8_FULL_CONDENSED)
        .set_header(header.to_vec());
    t
}

fn human_tokens(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.0}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

pub(crate) fn hhmm(ts_ms: i64) -> String {
    let s = ts_ms.div_euclid(1000).rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

fn print_sessions(rows: &[report::SessionRow]) {
    let mut t = table(&[
        "account",
        "source",
        "session",
        "model",
        "tokens",
        "context",
        "last (UTC)",
        "where",
        "warning",
    ]);
    for r in rows {
        t.add_row(vec![
            r.account.clone(),
            r.source.as_str().to_string(),
            r.session_id
                .as_deref()
                .unwrap_or("?")
                .chars()
                .take(8)
                .collect(),
            r.model.clone().unwrap_or_else(|| "?".into()),
            human_tokens(r.usage.total()),
            r.context_pct
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| "?".into()),
            r.last_ms.map(hhmm).unwrap_or_else(|| "?".into()),
            r.cwd.clone().unwrap_or_else(|| "?".into()),
            r.warning.clone().unwrap_or_default(),
        ]);
    }
    println!("{t}");
}

const USD_NOTE: &str = "USD = tokens × each model's list API price (built-in table, or [models.\"<id>\".price] in \
providers.toml). Subscription plans (codex, claude, agy, opencode-go) are not billed per token: this is what the \
same usage would cost on the API. ≥ = some tokens have no known price; ? = no price.";

fn print_cost(rows: &[report::CostRow], by: GroupBy) {
    let key = match by {
        GroupBy::Account => "account",
        GroupBy::Model => "model",
        GroupBy::Day => "day (local)",
        GroupBy::Month => "month (local)",
        GroupBy::Source => "source",
        GroupBy::Cwd => "where",
    };
    let with_bar = matches!(by, GroupBy::Day | GroupBy::Month);
    let max_tok = rows.iter().map(|r| r.usage.total()).max().unwrap_or(0);
    let mut header = vec![key, "input", "cache read", "cache write", "output", "total"];
    if with_bar {
        header.push("chart (tokens)");
    }
    header.push("USD");
    let mut t = table(&header);
    let cells = |r: &report::CostRow, bar: Option<String>| {
        let mut row = vec![
            r.key.clone(),
            human_tokens(r.usage.input_uncached),
            human_tokens(r.usage.cache_read),
            human_tokens(r.usage.cache_write),
            human_tokens(r.usage.output),
            human_tokens(r.usage.total()),
        ];
        row.extend(bar);
        row.push(report::value_label(r.value_usd, r.unpriced_tokens));
        row
    };
    for r in rows {
        t.add_row(cells(
            r,
            with_bar.then(|| render_bar(r.usage.total(), max_tok, 16, false)),
        ));
    }
    // SUM line: every numeric column added up, in bold.
    let sum = report::cost_totals(rows);
    t.add_row(
        cells(&sum, with_bar.then(String::new))
            .into_iter()
            .map(|c| Cell::new(c).add_attribute(Attribute::Bold))
            .collect::<Vec<_>>(),
    );
    // Numbers read better right-aligned (every column except the key and the chart).
    for idx in (1..header.len()).filter(|&i| !(with_bar && i == 6)) {
        if let Some(col) = t.column_mut(idx) {
            col.set_cell_alignment(CellAlignment::Right);
        }
    }
    println!("{}", separate_sum_row(&t.to_string()));
    println!("{USD_NOTE}");
}

/// Repeats the header rule (`╞═╪═╡`) just above the SUM row so the total stands apart from the data rows.
/// Left unchanged when either line is missing (e.g. a style without a header rule).
fn separate_sum_row(rendered: &str) -> String {
    let lines: Vec<&str> = rendered.lines().collect();
    let Some(rule) = lines.iter().find(|l| l.starts_with('╞')) else {
        return rendered.to_string();
    };
    let Some(sum_at) = lines.iter().rposition(|l| {
        strip_sgr(l)
            .trim_start_matches('│')
            .trim_start()
            .starts_with("SUM")
    }) else {
        return rendered.to_string();
    };
    let mut out: Vec<&str> = Vec::with_capacity(lines.len() + 1);
    out.extend_from_slice(&lines[..sum_at]);
    out.push(rule);
    out.extend_from_slice(&lines[sum_at..]);
    out.join("\n")
}

fn cost_target_since_ms(
    conn: &rusqlite::Connection,
    cfg: &Config,
    by: GroupBy,
    days: i64,
    window: Option<report::UsageWindow>,
    summary: bool,
    now: i64,
) -> i64 {
    let mut off = sqlite_offset_at(conn);
    if summary {
        return compute_local_bounds(now, cfg.policy.stats_months, &mut off).four_months_start_ms;
    }
    if let Some(w) = window {
        return window_since_ms(w, now, cfg.policy.stats_months, &mut off);
    }
    if by == GroupBy::Month {
        return compute_local_bounds(now, cfg.policy.stats_months, &mut off).four_months_start_ms;
    }
    now - days.clamp(0, 36_500) * DAY_MS
}

fn print_summary(sum: &UsageSummary) {
    println!("USAGE ({})", sum.offset_label);
    let mut t = table(&[
        "window",
        "input",
        "cache read",
        "cache write",
        "output",
        "total",
        "USD",
        "billed (API)",
    ]);
    for (label, b) in [
        ("Last 24h", &sum.last_24h),
        ("Today", &sum.today),
        ("This month", &sum.this_month),
    ] {
        let priced = b.usage.total() > b.unpriced_tokens;
        t.add_row(vec![
            label.into(),
            human_tokens(b.usage.input_uncached),
            human_tokens(b.usage.cache_read),
            human_tokens(b.usage.cache_write),
            human_tokens(b.usage.output),
            human_tokens(b.usage.total()),
            report::value_label(priced.then_some(b.value_usd), b.unpriced_tokens),
            b.api_usd
                .map(|c| format!("${c:.2}"))
                .unwrap_or_else(|| "—".into()),
        ]);
    }
    for idx in 1..8 {
        if let Some(col) = t.column_mut(idx) {
            col.set_cell_alignment(CellAlignment::Right);
        }
    }
    println!("{t}");

    println!(
        "\nLAST {} MONTHS (total tokens, USD at list prices)",
        sum.recent_months.len()
    );
    let max_m = sum
        .recent_months
        .iter()
        .map(|r| r.usage.total())
        .max()
        .unwrap_or(0);
    for r in &sum.recent_months {
        let bar = render_bar(r.usage.total(), max_m, 20, false);
        let usd = if r.usage.total() == 0 {
            String::new()
        } else {
            format!("  {}", report::value_label(r.value_usd, r.unpriced_tokens))
        };
        println!(
            "  {}  {}  {:>6}{usd}",
            r.key,
            bar,
            human_tokens(r.usage.total())
        );
    }
    println!("\n{USD_NOTE}");
    if sum.incomplete_coverage {
        println!(
            "\n! Older log data may be incomplete since {} (run `agm scan --since {}`).",
            sum.four_months_start_day, sum.four_months_start_day,
        );
    }
}

fn window_label(minutes: u32) -> String {
    if minutes == 43200 {
        "mo".to_string()
    } else if minutes.is_multiple_of(1440) {
        format!("{}d", minutes / 1440)
    } else if minutes.is_multiple_of(60) {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    }
}

fn quota_table(rows: &[report::QuotaRow], now_s: i64) -> Table {
    // Hiển thị phần CÒN LẠI (giảm dần từ 100%); JSON vẫn có cả `used_percent` lẫn `left_percent`.
    let mut t = table(&["plan", "window", "left", "", "reset"]);
    for r in rows {
        let reset = if r.reset_passed {
            "reset passed".to_string()
        } else {
            let left = r.resets_at_s - now_s;
            format!("in {}h{:02}m", left / 3600, left % 3600 / 60)
        };
        if r.stale {
            // Cùng nhãn với TUI: số cũ không được trình bày như số tươi (không bar, không %).
            let age = agmag::dashboard::format_age_s(r.observed_age_s);
            t.add_row(vec![
                r.provider.clone(),
                window_label(r.window_minutes),
                "··········".into(),
                format!(
                    "stale · seen {age} ago{}",
                    if r.limited { " [91mlimited[0m" } else { "" }
                ),
                reset,
            ]);
            continue;
        }
        let left = if r.left_percent.is_finite() {
            r.left_percent
        } else {
            0.0
        };
        let filled = ((left / 10.0).round() as usize).min(10);
        let limited = if r.limited {
            " \x1b[91mlimited\x1b[0m"
        } else {
            ""
        };
        let left_text = if r.left_percent.is_finite() {
            format!("{:.0}%{limited}", r.left_percent)
        } else if r.limited {
            "?\x1b[91m limited\x1b[0m".to_string()
        } else {
            "?".into()
        };
        t.add_row(vec![
            r.provider.clone(),
            window_label(r.window_minutes),
            format!("{}{}", "█".repeat(filled), "░".repeat(10 - filled)),
            left_text,
            reset,
        ]);
    }
    t
}

fn quota_footer(
    store: &Store,
    cfg: &Config,
    now_s: i64,
    account: Option<&str>,
) -> Result<Option<String>> {
    let mut hidden = report::retired_quota(store, cfg, now_s)?;
    if let Some(name) = account {
        hidden.retain(|row| Config::split_account_provider(&row.provider).1 == name);
    }
    if hidden.is_empty() {
        return Ok(None);
    }
    let now_ms = now_s.saturating_mul(1000);
    let pairs = hidden
        .iter()
        .map(|row| {
            let days = now_ms.saturating_sub(row.observed_ms) / DAY_MS;
            format!(
                "{} {}m (seen {days}d ago)",
                row.provider, row.window_minutes
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Some(format!(
        "hidden (no data for more than {} days): {pairs}. Remove with: agm quota forget <provider>",
        cfg.policy.quota_retire_days
    )))
}

enum SingleQuotaRefresh {
    Skipped,
    Ok { has_data: bool, poll_min: u64 },
}

fn refresh_single_quota_provider(
    store: &Store,
    cfg: &Config,
    provider: &str,
    now_ms: i64,
) -> Result<SingleQuotaRefresh> {
    let (base, account_name) = Config::split_account_provider(provider);
    let accounts = cfg.effective_accounts();
    let Some(account) = accounts.get(account_name) else {
        return Ok(SingleQuotaRefresh::Skipped);
    };
    match base {
        "codex" => {
            if !account.tools.iter().any(|t| t == "codex") {
                return Ok(SingleQuotaRefresh::Skipped);
            }
            let out = agmag::codex_quota::fetch_usage_for_account(account)?;
            let parsed =
                agmag::codex_quota::record_usage_for_account(store, &out, now_ms, account_name)?;
            let has_data = parsed.snapshots.iter().any(|s| !s.windows.is_empty());
            Ok(SingleQuotaRefresh::Ok {
                has_data,
                poll_min: cfg.policy.codex_quota_poll_min,
            })
        }
        "opencode-go" if account_name == DEFAULT_ACCOUNT => {
            if !account.tools.iter().any(|t| t == "opencode") {
                return Ok(SingleQuotaRefresh::Skipped);
            }
            let out = agmag::opencode_quota::fetch_usage()?;
            let parsed = agmag::opencode_quota::record_usage(store, &out, now_ms)?;
            let has_data = parsed.snapshots.iter().any(|s| !s.windows.is_empty());
            Ok(SingleQuotaRefresh::Ok {
                has_data,
                poll_min: cfg.policy.opencode_quota_poll_min,
            })
        }
        _ => Ok(SingleQuotaRefresh::Skipped),
    }
}

fn forget_quota(store: &Store, provider: &str) -> Result<usize> {
    // Hold the write lock across the budget check and deletion.
    let tx = Transaction::new_unchecked(store.conn(), TransactionBehavior::Immediate)?;
    let scopes: Vec<_> = store
        .budgets()?
        .into_iter()
        .map(|budget| budget.scope)
        .filter(|scope| {
            agmag::policy::provider_budget_scope(scope).is_some_and(|(p, _)| p == provider)
        })
        .collect();
    if !scopes.is_empty() {
        anyhow::bail!(
            "provider {provider} still has budgets: {}; remove them with agm budget rm <scope> first",
            scopes.join(", ")
        );
    }
    let rows = store.forget_quota_provider(provider)?;
    anyhow::ensure!(rows > 0, "no quota data for provider {provider}");
    tx.commit()?;
    Ok(rows)
}

/// Removes ANSI SGR sequences (`ESC [ ... m`) for `NO_COLOR` output.
fn strip_sgr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            for ch in chars.by_ref() {
                if ch == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Colored MACHINE / DISKS / AGENTS report, sized to the terminal; plain text when `NO_COLOR` is set.
fn print_sys(s: &agmag::sysmon::SysStats) {
    let report = agmag::dashboard::render_sys_report(s, tui::pane_width());
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        print!("{}", strip_sgr(&report));
    } else {
        print!("{report}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quota_row(stale: bool, age_s: i64) -> report::QuotaRow {
        report::QuotaRow {
            provider: "codex".into(),
            window_minutes: 10080,
            used_percent: 22.0,
            left_percent: 78.0,
            resets_at_s: 1_000_000 + 3600,
            observed_ms: 0,
            reset_passed: false,
            stale,
            observed_age_s: age_s,
            limited: false,
        }
    }

    #[test]
    fn quota_table_marks_stale_rows_without_fresh_bar() {
        let now_s = 1_000_000;
        let stale = quota_table(&[quota_row(true, 90_000)], now_s).to_string();
        assert!(
            stale.contains("stale · seen 1d01h ago"),
            "bảng stale phải có nhãn tuổi như TUI: {stale}"
        );
        assert!(
            !stale.contains('█') && !stale.contains("78%"),
            "hàng stale không được trình bày như số tươi: {stale}"
        );

        let fresh = quota_table(&[quota_row(false, 0)], now_s).to_string();
        assert!(
            fresh.contains("78%"),
            "hàng tươi vẫn hiện phần trăm: {fresh}"
        );
        assert!(
            !fresh.contains("stale"),
            "hàng tươi không có nhãn stale: {fresh}"
        );
    }

    #[test]
    fn quota_footer_lists_hidden_pairs() -> Result<()> {
        let store = Store::open_in_memory()?;
        let cfg = Config::builtin();
        let now_s = 1_800_000_000;
        store.insert_quota(&agmag::model::QuotaSnapshot {
            provider: "agy-argon".into(),
            ts_ms: now_s * 1_000 - 16 * DAY_MS,
            windows: vec![agmag::model::QuotaWindow {
                window_minutes: 10080,
                used_percent: 20.0,
                resets_at_s: now_s + 3_600,
            }],
        })?;
        assert_eq!(
            quota_footer(&store, &cfg, now_s, None)?.as_deref(),
            Some(
                "hidden (no data for more than 14 days): agy-argon 10080m (seen 16d ago). Remove with: agm quota forget <provider>"
            )
        );
        Ok(())
    }

    #[test]
    fn sum_row_gets_its_own_rule() {
        let mut t = table(&["model", "total"]);
        t.add_row(vec!["m1", "1"]);
        t.add_row(vec![
            Cell::new("SUM").add_attribute(Attribute::Bold),
            Cell::new("1"),
        ]);
        let out = separate_sum_row(&t.to_string());
        let lines: Vec<&str> = out.lines().collect();
        let rules: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].starts_with('╞'))
            .collect();
        assert_eq!(rules.len(), 2, "{out}");
        assert!(strip_sgr(lines[rules[1] + 1]).contains("SUM"), "{out}");
        assert!(strip_sgr(lines[rules[1] - 1]).contains("m1"), "{out}");
        // No SUM row: unchanged.
        let plain = table(&["a"]).to_string();
        assert_eq!(separate_sum_row(&plain), plain);
    }
}
