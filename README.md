# agmag

**A model dashboard for agent teams running in [herdr](https://github.com/yigitkonur/awesome-herdr) / herdr-core.**

`agm` runs alongside herdr and shows, in one place:

- how many **tokens** each agent (Claude Code, Codex, OpenCode, agy/Gemini) has used, and its **context usage %**;
- the **quota usage %** of monthly subscriptions (ChatGPT, Claude) and **when they reset**;
- which agents are **waiting for your answer** (the inbox);
- **what agents have said to each other**.

It also provides controlled intervention: assign tasks within worker and budget limits, answer agents, stop agents (Codex/Claude only when **you** explicitly request it), and automatically **rotate** OpenCode workers as their context fills to conserve expensive-model quotas.

> Primary platform: Windows 11 (also runs on Linux/macOS). Written in Rust; a single `agm.exe`, no runtime required.

---

## Contents

1. [Installation](#1-installation)
2. [One-minute quick start](#2-one-minute-quick-start)
3. [How agm works — do I install it in every session?](#3-how-agm-works)
4. [Daemon and dashboard](#4-daemon-and-dashboard)
5. [When to use `hc` vs `agm`](#5-when-to-use-hc-vs-agm)
6. [Setting up agents to use agm](#6-setting-up-agents-to-use-agm)
7. [Command reference](#7-command-reference)
8. [Budgets, policy and worker rotation](#8-budgets-policy-and-worker-rotation)
9. [Configuration](#9-configuration)
10. [Safety and data](#10-safety-and-data)
11. [Known limitations](#11-known-limitations)
12. [Development](#12-development)

---

## 1. Installation

Requires [Rust](https://rustup.rs), including `cargo`.

```powershell
git clone <this-repository-url> agmag
cd agmag
cargo install --path .          # copies agm.exe to ~/.cargo/bin (on PATH)
agm --version                   # agm 0.1.0
```

> `cargo build --release` **only** creates `target\release\agm.exe` — typing `agm` may report "not recognized". Use `cargo install --path .`.
> After updating the code, run `cargo install --path .` again. Reopen PowerShell if the command is still not found.

agm stores its data in `~/.agmag/` (`agm.db`, `providers.toml`). Override this with the `AGM_HOME` environment variable.

## 2. One-minute quick start

No configuration needed:

```powershell
agm quota        # subscription quotas: 5 hours / 7 days, time until reset
agm ls           # today's sessions: model, tokens, context %
agm cost         # token totals by model (--by day | source | cwd, --days 7)
```

Example `agm quota` layout (display labels translated for this guide):

```text
plan    window  used
codex   5h      █░░░░░░░░░  14%   4h38m left
codex   7d      █████████░  93%   115h41m left
```

The first run is slower because it reads the last seven days of logs; later runs read only new content.

> CLI help and this guide are in English. Runtime table labels, status messages and errors are not changed by this translation.

## 3. How agm works

**You do not install it in every session.** Install agm once per machine. It *reads records each tool already writes*, so all sessions count — old or new, launched through herdr or manually:

```text
 Claude Code ──writes──▶ ~/.claude/projects/*.jsonl ──────────────┐
 Codex       ──writes──▶ ~/.codex/sessions/*.jsonl  ──────────────┼──▶ agm ──▶ ~/.agmag/agm.db
 OpenCode    ──writes──▶ ~/.local/share/opencode/opencode.db ─────┘     ▲
 herdr-core  ──events (hc events)──▶ agm daemon ───────────────────────┘
                                         │
                       view with: agm quota / ls / cost / inbox / tui
```

| Tool | What do I need to do? | Where to see metrics |
|---|---|---|
| **Claude Code** | Nothing required. For **5h/7d subscription quota %**, run `agm hook install` **once** (applies to all Claude sessions) | Claude Code's bottom statusline: `Opus 5.5 · ctx 34% · 5h 24% · 7d 41%`; also agm reports |
| **Codex** | Nothing (subscription quota data is already in Codex logs) | `agm quota / ls / tui` |
| **OpenCode** | Nothing (agm opens `opencode.db` read-only) | `agm ls / cost / tui` |
| **agy (Gemini)** | agy does not store token usage locally; usage is measurable only through `agm ask "…"` | `agm cost` |

> `agm hook install` adds `statusLine` to `~/.claude/settings.json`. If you already have a custom statusline, it refuses to overwrite it — call `agm hook statusline` from your existing script.

## 4. Daemon and dashboard

The commands in section 2 are enough for **viewing** usage. For **continuous monitoring** (live terminals, agents asking questions, budgets, worker rotation), run the daemon — preferably inside herdr-core so it is independent of a window:

```powershell
hc run --bg --no-parent --name agm-daemon agm daemon
hc read agm-daemon            # inspect its output
hc kill agm-daemon            # stop it
```

Then open the dashboard in a herdr pane:

```powershell
agm tui
```

Dashboard layout (display labels translated for this guide):

```text
agmag · policy on · 7 terminals · inbox 1
── SUBSCRIPTION QUOTAS ────────────────────────
  codex     5h  █░░░░░░░░░  14%  4h38m left
  codex     7d  █████████░  93%  115h41m left
── TERMINALS ─────────────────────────────────
 t    name         app       status             task     tokens context
 t1q               codex     working                      21.2M  58%
 t5   w-login-7-1  opencode  BLOCKED (question)  login-7  340k   50%
── BUDGETS ───────────────────────────────────
  task:login-7  ██░░░░░░░░  11%  340k / 3.0M tokens
── INBOX ─────────────────────────────────────
  #1 [blocked] t5 — Run tests?
commands: r <#> <reply> · d <#> · s <t> <TYPE> <message> · i <t> · k <t> · p on|off · q
```

TUI commands (type, then Enter): `r 1 yes` answers item 1 · `d 1` dismisses item 1 · `s t5 GIAO continue` sends a message · `i t5` interrupts · `k t5` kills (requires typing `y` separately) · `p off` disables automatic actions · `q` quits. Only **human users** at a terminal can open the TUI; agents cannot.

## 5. When to use `hc` vs `agm`

`hc` is the **terminal control layer** (run, inspect, type). `agm` provides **records and safeguards** (logging, quotas, blocking unsafe actions) and calls `hc` underneath.

| Task | Use |
|---|---|
| Open an agent **to work with directly** | `hc run` / open it in herdr |
| Inspect or type directly | `hc attach t5`, `hc read t5` |
| Run background commands or tests (not agents) | `hc run --bg …`, `hc exec …` |
| **Assign work to a worker** (spawn a task-specific agent) | `agm spawn worker-mid --task login-7 -- "…"` |
| **Message an agent** | `agm send w-login-7-1 --type GIAO --task login-7 "…"` |
| **Answer an agent's question / permission request** | `agm reply 1 "yes"` (or `r` in the TUI) |
| **Stop an agent** | `agm kill t5` (guarded; `hc kill` is not) |
| View tokens, quotas and agents waiting for you | `agm quota / ls / inbox / tui` |

In short:
1. **Agent-team operations** (assign, message, answer, stop, spawn) → `agm`.
2. **Your manual terminal operations** → `hc`.
3. Agent-to-agent messages → always `agm send`, so they are recorded and questions reach your inbox.

Agents started with `hc run` still have **token usage measured**, but without task labels agm cannot apply task budgets or rotate them automatically. Use `agm spawn` for full management.

## 6. Setting up agents to use agm

Add this to your project's `AGENTS.md` (read by Codex/OpenCode) and `CLAUDE.md` (read by Claude):

```markdown
## Communication through agmag
- Message another agent: `agm send <terminal-name> --type <TYPE> --task <ID> "<short message>"`
- Message codes: GIAO = assign, "BÁO CÁO" = report, LỖI = error, HỎI = ask, CHẶN = blocked, ĐẠT = pass, "CHƯA ĐẠT" = fail. Quote codes containing spaces.
- Need a user decision: `agm send user --type HỎI --task <ID> "<question>"` (goes to the user's inbox).
- Read the inbox (Codex manager): `agm inbox --json`.
- Do not use `agm kill` on Codex/Claude sessions — only the user may do that.
```

These message codes are existing protocol values; they remain unchanged for compatibility.

agm identifies the sender through `HC_TERMINAL_ID`, which herdr-core sets in each terminal. Commands use JSON when stdout is not a terminal (or with `--json`) so agents can read structured output.

## 7. Command reference

Use `agm --help` or `agm <command> --help` for English command and flag descriptions.

| Command | Purpose |
|---|---|
| `agm quota` | Subscription quotas by time window |
| `agm ls [--days N]` | Sessions: source, model, tokens, context %, warnings |
| `agm cost [--by model\|day\|source\|cwd] [--days N]` | Token totals; USD only for API-billed models with configured prices |
| `agm log <session> [--limit N] [--full]` | Conversation turn summaries (`--full`: original log lines, Codex/Claude only) |
| `agm scan [--days N]` | Scan logs now (view commands scan automatically) |
| `agm daemon [--interval 10]` | Monitor hc events, scan logs, link terminals to sessions, check budgets, rotate workers |
| `agm tui [--refresh 2]` | Dashboard |
| `agm ps [--all]` | herdr-core terminals known to agm |
| `agm inbox [--all]` · `agm reply <#> <text>` · `agm done <#>` | Inbox; answer agent questions; dismiss items |
| `agm send <destination> --type <TYPE> [--task ID] <message>` | Send a recorded message; destination `user` → inbox |
| `agm spawn <template> --task <ID> [--role worker] [--name …] [--cwd …] -- <instructions>` | Spawn an agent (`hc run --bg --outlive-parent`) after checking `max_workers` and budgets |
| `agm kill <t>` · `agm interrupt <t>` | Kill / interrupt — Codex, Claude and unknown apps: **human users only**, always requires typing `y` |
| `agm rotate <t>` | Request immediate rotation of an OpenCode worker |
| `agm budget set <scope> --soft X --hard Y [--action notify\|interrupt\|kill]` · `ls` · `rm` | Budget management |
| `agm policy on\|off\|status` | Enable/disable all automatic actions (emergency stop) |
| `agm link <t> <session>` | Manually link a terminal to a session when agm is uncertain |
| `agm ask [--model gemini-4-argon-high] <question>` | Ask agy once (read-only), recording token usage |
| `agm hook install` · `agm hook statusline` | Install / run the Claude Code statusline hook |

## 8. Budgets, policy and worker rotation

**Budgets** (checked each daemon cycle):

```powershell
agm budget set task:login-7 --soft 2000000 --hard 5000000              # token budget for a task
agm budget set provider:codex:10080 --soft 80 --hard 95                 # weekly subscription quota % (10080 minutes)
agm budget set task:login-7 --soft 2000000 --hard 5000000 --action kill # hard limit -> stop that task's OpenCode workers
```

- **Soft** threshold → inbox item (and a message to the manager terminal if `manager` is configured).
- **Hard** threshold → inbox + action (`notify` by default); `agm spawn` is refused for that task.
- Each threshold triggers **once**; dismissing its inbox item does not retrigger it. Codex/Claude are never stopped automatically — only a request is added to the inbox.

**OpenCode worker rotation** (worker = spawned with `agm spawn --role worker`):

1. Context ≥ 50% → inbox warning.
2. Context ≥ 70% and the worker is idle → agm requests a handoff in `.agents/log/<ID>.md` and a commit.
3. When the worker finishes its turn, agm verifies a **clean worktree** and a **new commit touching that file**, and checks replacement-session preconditions → kills the old session → starts a new one with the **same template/model/directory**, instructed to read tasks/log/git log and continue.
4. If the handoff is incomplete, agm waits. After `handoff_timeout_min`, it alerts the inbox and **keeps the old session alive**. Failed rotation is not retried automatically; use `agm rotate <t>`.

`agm policy off` disables all automatic actions, even if `providers.toml` is broken.

## 9. Configuration

`~/.agmag/providers.toml` (missing file → built-in defaults):

```toml
[providers.codex]
billing = "subscription"        # monthly plan: measure quota %, not USD
[providers.claude]
billing = "subscription"
[providers.openrouter]
billing = "api"                 # per-token billing: agm cost calculates USD if prices are configured

[models."gpt-6.1-sol"]
provider = "codex"              # OpenCode's openai/gpt-6.1-sol also consumes ChatGPT quota
context_window = 475000
[models."some-api-model"]
provider = "openrouter"
price = { input = 3.0, cache_read = 0.3, cache_write = 3.75, output = 15.0 }   # USD / 1M tokens

[aliases]
"opus" = "claude-opus-5-5"

[policy]
max_workers = 3                 # maximum concurrent workers
manager = "codex-mgr"           # receives budget alerts; omit for inbox only
ctx_warn = 50                   # context %: warn
ctx_rotate = 70                 # context %: rotate OpenCode workers
handoff_timeout_min = 10
```

If a model has no configured price or context window, agm shows `?`, not an invented zero.

## 10. Safety and data

**Rules for stopping agents**

- **Codex and Claude are never stopped automatically.** Agents and policy may stop only terminals that `hc get` confirms are OpenCode (allowlist). Unknown app → refuse and place a request in your inbox.
- Caller detection is *fail-closed*: `HC_TERMINAL_ID` is present but its terminal cannot be read, the caller terminal runs an agent app, or there is no TTY → treat the caller as an agent.
- Stopping Codex/Claude requires typing `y` at the terminal; `--yes` does not bypass this.

**Data**

- agm opens Claude/Codex logs and `opencode.db` **read-only** (only session/message tables; never authentication tables). It does not write into those tools' directories.
- All stored data stays locally in `~/.agmag/agm.db`: tokens, quotas, summaries of at most 200 characters per turn, `agm send` messages, inbox items and intervention logs. It is not sent elsewhere.

## 11. Known limitations

- Sessions in HERDR TUI (the app) have usage measured through logs, but interventions work only on **herdr-core** terminals.
- agy token usage is measured only through `agm ask`.
- ChatGPT quota consumed by OpenCode is absent from its logs; agm sees it indirectly through Codex's next `rate_limits` record.
- Provider budgets only notify; they do not yet block `spawn` because agm does not know which provider a template uses.
- An agent with a TTY could theoretically unset `HC_TERMINAL_ID` and type `y` to be treated as a user; agm does not inspect the parent process tree.
- `agm tui` uses periodic redraws plus a command line; keyboard navigation is not implemented.

## 12. Development

```powershell
cargo test                                    # approximately 160 tests
cargo clippy --all-targets
python -I tools/argon_review.py               # ask Gemini Argon (through agy) to review module groups
python -I tools/sanitize_fixture.py <log.jsonl> <fixture.jsonl>   # sanitize real logs into fixtures
```

| Directory / file | Contents |
|---|---|
| `src/parse/`, `src/ingest.rs`, `src/opencode.rs` | Codex/Claude JSONL logs and OpenCode SQLite ingestion |
| `src/store/` | SQLite database (WAL) shared by the daemon and CLI |
| `src/daemon.rs`, `src/hc.rs`, `src/correlate.rs` | herdr-core events, `hc` client, terminal-to-session linking |
| `src/actions.rs`, `src/policy.rs`, `src/rotation.rs` | Guarded send/reply/spawn/stop, budgets and rotation |
| `src/hook.rs`, `src/ask.rs` | Claude statusline hook, one-shot agy calls |
| `src/report.rs`, `src/dashboard.rs`, `src/main.rs`, `src/ops.rs`, `src/tui.rs` | Reports, TUI and CLI |
| `docs/superpowers/specs/` · `docs/superpowers/plans/` · `docs/reviews/` | Designs, plans and review reports |
| `.agents/decisions/p0-research.md` | Verified log formats, hc events and statusline behavior |
