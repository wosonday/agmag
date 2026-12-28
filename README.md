# agmag

**English** · [Tiếng Việt](README_vi.md)

**A model control panel for agent teams running in [herdr](https://github.com/yigitkonur/awesome-herdr) / herdr-core.**

`agm` sits next to herdr and tells you, in one place:

- **how many tokens** each agent (Claude Code, Codex, OpenCode, agy/Gemini) has used and **how full** its context is;
- **how much quota** is left on your subscriptions (ChatGPT, Claude) and **when it resets**;
- tokens used in the **last 24 h / today / this month**, plus a **4-month** chart (local time);
- which agent is **stopped and waiting for you** (inbox);
- **what the agents said to each other**.

It also lets you intervene in a controlled way: assign work with worker-count and budget limits, answer agents, stop agents (Codex/Claude only when **you** say so), automatically **rotate** OpenCode workers when their context fills up, and **hand off to a fresh session** for Claude Code/Codex without ever killing the old one automatically.

> Primary platform: Windows 11 (also runs on Linux/macOS). Written in Rust — a single `agm.exe`, no runtime needed. Current version: **0.12.0** — see [CHANGELOG.md](CHANGELOG.md).
>
> Tables and command output are in **English**. Message kinds are stored in English (`ASSIGN`, `REPORT`, `ERROR`, `QUESTION`, `BLOCKED`, `PASS`, `FAIL`); the Vietnamese codes of agm < 0.9 are still accepted.

---

## Contents

1. [Install](#1-install)
2. [Up and running in 1 minute](#2-up-and-running-in-1-minute)
3. [How agm works — do I install it per session?](#3-how-agm-works)
4. [Background daemon and dashboard](#4-background-daemon-and-dashboard)
5. [When to use `hc` vs `agm`](#5-when-to-use-hc-vs-agm)
6. [Letting agents use agm](#6-letting-agents-use-agm)
7. [All commands](#7-all-commands)
8. [Token statistics over time](#8-token-statistics-over-time)
9. [Budgets, policy and rotation](#9-budgets-policy-and-rotation)
10. [Configuration](#10-configuration)
11. [Safety and data](#11-safety-and-data)
12. [Known limitations](#12-known-limitations)
13. [Development](#13-development)

---

## 1. Install

Requires [Rust](https://rustup.rs) (with `cargo`).

```powershell
git clone <this repo URL> agmag
cd agmag
cargo install --path .          # copies agm.exe into ~/.cargo/bin (already on PATH)
agm --version                   # agm 0.12.0
```

> `cargo build --release` **only** produces `target\release\agm.exe` — typing `agm` will say "not recognized". Use `cargo install --path .`.
> After every code update, run `cargo install --path .` again. Reopen PowerShell if the command still isn't found.

> Before upgrading to 0.10.2 with `cargo install`, stop the daemon, TUI, board and every `agm mcp`. The directory locks in agm 0.9/0.10.1 do not interlock with the new file lock; do not run old and new writers together.

> Before upgrading to 0.12.0, stop all AGM clients and the daemon, then back up `agm.db` and `providers.toml`. Use the same build for the CLI and daemon. To roll back, stop AGM and restore the backup to a clean AGM_HOME with the matching older binary. Upgrade sequence: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`. `agm daemon restart` reloads configuration but does not replace the installed binary. On Windows, `cargo install --path .` fails with os error 5 while the daemon runs, so stop it first. The interval is remembered in `daemon.json` and survives the upgrade; a 0.11.2 daemon has no such file and falls back to 10 s.

agm keeps its data in `~/.agmag/` (`agm.db`, `providers.toml`). Override with the `AGM_HOME` environment variable (other variables: see [section 10](#10-configuration)).

> The database migrates automatically on first run (rolled back on error). Version 0.12.0 migrates to schema v15 and assigns existing sessions to `win`. Version 0.11.4 uses schema v14: nullable `provider_wait_ms` on `rotations` and `task_runs` (the provider-wait clock). Version 0.11.2 still opens a v14 database because it accepts `user_version >= 13`. Schema v13 (0.11.1) added the `lane_receipts` table for `agm gate run` receipts on manual lanes; schema v12 (0.10.3) added nullable `retire_pending` and `gate_sha`, plus `review_cap_extra` defaulting to `0` on `task_runs`.

## 2. Up and running in 1 minute

No configuration needed:

```powershell
agm quota          # subscription quota: 5-hour / 7-day windows, time until reset
agm ls             # today's sessions: model, tokens, % context
agm cost           # token totals by model  (--by day | month | source | cwd, --days 7)
agm cost --summary # 24h / today / this month + 4-month chart
agm sys            # live RAM / CPU / disks + how much each agent's processes use
```

Example `agm quota` (columns: plan, window, % left, status, time until reset). Stale rows show `stale · seen <age> ago` instead of a fresh bar/percentage — the same label as the TUI:

```
plan    window  left         status                   reset
codex   5h      █████████░   86%                     in 4h38m
codex   7d      █░░░░░░░░░   7%                      in 115h41m
codex   5h      ··········   stale · seen 1d05h ago  reset passed
```

The first run is a bit slow (it reads the last 7 days of logs); after that only new data is read. For older data in the monthly statistics: `agm scan --since 2026-08-01` (or let `agm tui` backfill automatically).

## 3. How agm works

**No per-session install.** agm is installed once per machine and *reads the traces each tool already writes*, so every session — old, new, opened via herdr or by hand — is counted:

```
 Claude Code ──writes──▶ ~/.claude/projects/*.jsonl ──────────────────────┐
 Codex       ──writes──▶ ~/.codex/sessions/*.jsonl  ──────────────────────┤
 OpenCode    ──writes──▶ ~/.local/share/opencode/opencode.db ─────────────┼──▶ agm ──▶ ~/.agmag/agm.db
 agy (CLI)   ──writes──▶ ~/.gemini/antigravity-cli/brain/*/…/transcript.jsonl ┘     ▲
 herdr-core  ──events (hc events)──▶ agm daemon ────────────────────────────────────┘
                                          │
                        you look at: agm quota / ls / cost / inbox / tui
```

| Tool | What do I need to do? | Where do I see the numbers? |
|---|---|---|
| **Claude Code** | Optional. For **5h/7d subscription quota %** (and to use `agm manage`), run `agm hook install` **once** (applies to every Claude session) | Claude Code's bottom status line: `Opus 5.5 · ctx 34% · 5h 76% left · 7d 59% left`; and every `agm` command |
| **Codex** | Nothing (quota is read from Codex logs; the daemon can also refresh it from `codex app-server` every 15 min, or now with `agm quota --refresh`) | `agm quota / ls / tui` |
| **OpenCode** | Nothing (agm reads `opencode.db`, read-only). Go plan quota (5h/7d/mo) is read by the daemon every 15 min or with `agm quota --refresh` via `opencode api GET /api/experimental/usage/limits`; [Go Console](https://opencode.ai/console/go) remains the place for Extra Usage/budget | `agm quota / ls / cost / tui` |
| **agy (Gemini)** | Nothing. agm reads `transcript.jsonl` of every interactive `antigravity-cli` session and `conversation_summaries.db` (read-only, for the working directory); `agm ask` is recorded separately and never double-counted. **Plan quota** (Gemini / Claude-GPT via agy / Argon) is read by the daemon every 15 min via `agy --print /usage` (no tokens), or now with `agm quota --refresh` | `agm ls / cost / quota / tui` |

> `agm hook install` adds a `statusLine` to `~/.claude/settings.json`. If you already have your own statusLine, it refuses and does not overwrite it — call `agm hook statusline` from your own script instead.

## 4. Background daemon and dashboard

The commands in section 2 are enough to **look**. For **continuous monitoring** (which terminals are running, who is asking you something, budgets, rotation), run the daemon — preferably inside herdr-core so it lives independently of any window:

```powershell
hc run --bg --no-parent --name agm-daemon agm daemon
hc read agm-daemon            # see what it's doing
hc kill agm-daemon            # stop it
```

Since 0.11.2 the daemon also manages its own lifecycle:

```powershell
agm daemon --bg [--interval N]   # detached daemon; prints "agm daemon started (pid N, log <path>)"
agm daemon status                # running with pid/version, or not running (stale pid file reported)
agm daemon stop [--timeout 30]   # asks the daemon to stop, then forces it if needed
```

`stop` writes `daemon.stop`; the daemon checks it at every loop boundary and before each sleep, finishes the current tick, removes its pid and stop files, and exits 0. If the lock is still held after `--timeout` (default 30 s), `stop` terminates the process tree only when the pid file's `start_time` matches the live process **and** the executable's file name is `agm` or `agm.exe`; otherwise it refuses with exit 1 and kills nothing. In-flight gates behave exactly as after Ctrl+C: the workflow engine recovers on the next start.

Files in `AGM_HOME` (default `~/.agmag/`): `daemon.lock` (held for the daemon's whole life), `daemon.pid` (JSON `{pid, start_time, started_ms, version, interval}`), `daemon.stop` (the stop request) and `daemon.log` (stdout/stderr of `--bg`). Exactly one daemon runs: a second `--bg` is refused, a foreground `agm daemon` while a background one runs is refused, and `--replay` takes no lock. `stop` and `--bg` are interactive-user commands only - headless runs (`AGM_RUN_ID`) and terminals with role `worker` are refused; `status` is read-only and allowed for everyone. A stale `daemon.pid` left by a crashed daemon is reported by `status` and makes `stop` kill nothing, while `--bg` starts normally because the lock is free.

Since 0.11.3 the interval is optional and remembered:

```powershell
agm daemon --bg                                  # reuses daemon.json, else 10 s
agm daemon restart [--timeout 30] [--interval N] # stop, then start --bg with the resolved interval
```

`daemon.json` in `AGM_HOME` holds `{"interval": N}`. The daemon writes it atomically right after taking the lock (foreground and `--bg` alike); `stop` never removes it. Resolution order is an explicit `--interval`, then `daemon.json`, then 10. An unreadable or invalid file prints one warning to stderr and uses 10; `--interval 0` is rejected with exit 2. `daemon.pid` also records the interval (a 0.11.2 pid file without it still parses) and `agm daemon status` shows it.

`restart` runs the `stop` logic first: a refused stop exits 1 and starts nothing; otherwise it prints the stop line and then `agm daemon started (pid N, interval Ns, log <path>)`. Like `stop`, it is refused for worker terminals and headless runs (`AGM_RUN_ID`). It starts the current executable, so it does not replace the installed binary.

Since 0.11.4 every child process on Windows starts with `CREATE_NO_WINDOW` (`git`, `hc`, `codex app-server`, `opencode`, `agy`). A `--bg` daemon has no console, so without the flag each `hc.exe` or `git.exe` call opened a new console window. Output is still captured through pipes, and a gate timeout still ends the whole process tree.

Then open the dashboard in a herdr pane:

```powershell
agm tui
```

```
 ◆ agmag  ● POLICY ON │ 7 terminals (1 blocked) │ inbox 1 │ cpu 23% ram 57% C: 71% │ UTC+07:00
── ◈ PLAN QUOTA (left) ───────────────────────────────────────────
  codex      5h  █████████░  86% left  resets in 4h38m
  codex      7d  █░░░░░░░░░   7% left  resets in 115h41m
── ▪ USAGE (UTC+07:00) ───────────────────────────────────────────
  24h 125k │ Today 480k │ This month 4.2M
  Aug ▂ 1.1M │ Sep ▄ 2.3M │ Oct ▆ 3.4M │ Nov █ 4.2M
── ▸ TERMINALS ───────────────────────────────────────────────────
┌───────────────┬─────────────┬───────────────────────────────────┬────────┬─────────┬─────────┬────────┬─────┬────────────┬────────────────────┐
│ name          │ agent       │ model                             │ effort │ where   │ task    │ tokens │ ctx │ last msg   │ status             │
╞═══════════════╪═════════════╪═══════════════════════════════════╪════════╪═════════╪═════════╪════════╪═════╪════════════╪════════════════════╡
│ ● t1q         │ codex       │ gpt-6.1-sol                       │ high   │ app / 1 │ -       │  21.2M │ 58% │ ← ASSIGN   │ working            │
│ ● t3          │ claude-code │ claude-opus-5-5                   │ max    │ app / 2 │ -       │   1.4M │ 71% │ → REPORT   │ idle [HANDED OFF]  │
│ ● w-login-7-1 │ opencode    │ opencode/deepseek-v4.1-flash-free │ high   │ app / 3 │ login-7 │   340k │ 50% │ → QUESTION │ BLOCKED (question) │
└───────────────┴─────────────┴───────────────────────────────────┴────────┴─────────┴─────────┴────────┴─────┴────────────┴────────────────────┘
── ◆ BUDGETS ─────────────────────────────────────────────────────
  task:login-7             █░░░░░░░░░  11%  340k / 3.0M tokens soft
── ● INBOX ───────────────────────────────────────────────────────
  #1 [blocked] t5 — Chạy test?
── » RECENT MESSAGES ─────────────────────────────────────────────
  (no messages)
──────────────────────────────────────────────────────────────────
cmd: reply <#> <text> · done <#|a-b|kind:K|term:T> · send <terminal> <TYPE> <message> · cleanup [1,2|all]
     interrupt <terminal> · kill <terminal> · cd [project|..] · show <#> · policy on|off · view <up to 3 sections> · quit
     TYPE: ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL
```

The full-screen board also supports mouse: click to focus/select, wheel to scroll, and double-click to open a project or pre-fill an inbox reply (nothing is sent until you press Enter). Hold Shift while dragging to select text, or type `mouse off`; `mouse` re-arms capture if clicks stop working; set `AGM_MOUSE=0` to start without capture.

The overview takes the same mouse: click a panel or row to focus/select, wheel to scroll, double-click a terminal to open its board or an inbox row to pre-fill `reply`, and drag a panel border to resize (double-click a border or type `layout reset` to return to the content-fitted layout).

A top bar adds tabs: `Overview` (the screen above, unchanged) plus one full-screen tab per section — `Quota`, `Usage`, `Terminals`, `Budgets`, `Inbox`, `System`, `Workflows`, `Messages`. Click a tab, press `[`/`]` (previous/next while a panel is focused or the command line is empty), press `1`–`9` on a panel, type `tab <name>` (a unique prefix or digit also works), or press `Esc` to return to `Overview`. The right side of the bar is a one-line machine summary (`● OK  cpu 23%  ram 61%  C: 78%`, with the same 60/85% thresholds as `--plain`) that shrinks as the window narrows; click it to open the `System` tab. The Terminals panel also has a `dir` column with each agent's working directory (home shown as `~`, long paths shortened from the left); the `Terminals` tab shows the longer path.

TUI commands (type, then Enter):

| Command | Action |
|---|---|
| `reply 1 yes` | Reply to inbox item 1 (typed into the related terminal) |
| `done 1` | Dismiss item 1 (types nothing anywhere) |
| `send t5 REPORT All tests passed` | Send a recorded message |
| `cleanup` · `cleanup 1,2` · `cleanup all` | List / select handed-off sessions to clean up (requires `y` confirmation) |
| `interrupt t5` · `kill t5` | Interrupt / kill (both require an extra `y` confirmation) |
| `policy off` | Disable all automatic actions |
| `view` · `view terminals inbox workflows` · `view default` | Show the current view / pick up to 3 sections (`quota`, `usage`, `terminals`, `budgets`, `workflows`, `inbox`, `system`); remembered across restarts. RECENT MESSAGES is always shown and does not count |
| `tab` · `tab inbox` · `tab 4` | Show the list of view tabs / switch tab (full-screen app only) |
| `mouse` · `mouse off` · `mouse on` | Re-arm mouse capture and show its state / turn it off or on (full-screen app only) |
| `cd` · `cd agmag` · `cd ..` | List projects / enter a project / return to the global view |
| `show 1` | Print inbox item 1 in full |
| `quit` | Quit |

Each command also accepts its first letter as a shortcut (`r`, `d`, `s`, `c`, `i`, `k`, `p`, `q`). Message kinds for `send`: `ASSIGN`, `REPORT`, `ERROR`, `QUESTION`, `BLOCKED`, `PASS`, `FAIL` (any letter case). Messages are stored and forwarded with the English kind; the Vietnamese codes of agm < 0.9 (`GIAO`, `BÁO CÁO`, `LỖI`, `HỎI`, `CHẶN`, `ĐẠT`, `CHƯA ĐẠT`) are still accepted and stored as their English kind.

TERMINALS columns: `●` is colored by state (green working, cyan idle/done, red blocked, yellow handed off, gray exited) followed by the terminal name, shortened to 12 characters (address when unnamed; commands accept either). `agent` is the CLI, `model`/`effort` come from the linked session log (Codex `effort`, Claude Code `effort`, OpenCode variant, agy model suffix such as `-high`), and `where` is herdr's location as `hc ls` shows it (`MATHY-AI / 1`, `agmag / agm-ceo`), falling back to the working folder name. `last msg` is the latest message involving the terminal, in English: `→ REPORT` means it sent a report, `← ASSIGN` means it received an assignment. Colors match RECENT MESSAGES (cyan ASSIGN, green REPORT/PASS, yellow QUESTION, red ERROR/FAIL, bold red BLOCKED).

The dashboard prints every row (nothing is cut to the pane height); scroll up with the mouse to see the top. Each repaint clears the screen and the scrollback first, so older frames never pile up, and it only repaints when something changed or after you type a command, so scrolling up to read is not interrupted on every refresh. It shows at most 3 chosen sections (default `quota terminals inbox`) plus RECENT MESSAGES, always pinned just above the command bar. The pane width is detected automatically; `COLUMNS` overrides it (clamped to 60–200). Long names, paths and messages are shortened to that width. Unicode text is measured in terminal cells without splitting graphemes; embedded terminal control sequences are stripped. Truncation affects display only, not stored messages or action targets.

`view workflows` adds a WORKFLOWS section with active workflow runs (task, tier, attempt, state, terminal and age, with the first line of `needs_attention`/`paused` errors under each row) and the headless runs of the last 24 hours (`run:<id>`, tool, model, state, age). It is bounded at 60 and 110 columns and shows a hint when there are no runs. The command `run [<id>]` lists the runs or prints one run's prompt and messages.

Messages older than `[tui].messages_max_age_h` (default 72 h, `0` = never hide) are hidden behind a one-line notice such as `2 older than 72h hidden · a: show all`; press `a` on the Messages panel (or type `msgs all|recent`) to see them. `agm tui --plain` hides them too.

### Per-project view (`cd`)

Type `cd` to list projects: each row shows the project name, live agents, open
inbox items, and a `(no project)` count for inbox items whose terminal is missing
or unknown. `cd <name>` enters a project (case-insensitive, unique prefix;
worktrees join their main repo); `cd ..` or `cd /` returns to the global view.
The prompt shows the scope, for example `agm[agmag]>`.

The project view shows, for that project only:

- **Agents** — a tree with status symbol + word, `doing:` latest activity from
  the session log with age, a `ctx` bar, a 60-minute token sparkline, and branch
  stage from `BRANCHES.md`.
- **Inbox** — items wrapped up to 4 lines.
- **Messages** — newest 20, wrapped up to 3 lines, with age.

`show <#>` prints one inbox item in full. `reply`, `done`, and `send` keep using
global `#ID`s, so they work inside and outside a project. Unknown values show as
`-`.

The TUI shows a **red** warning when a handed-off session and its successor are both running in the same directory, and backfills missing months for the statistics automatically. Only **you** can open the TUI from a terminal (agents can't).

## 5. When to use `hc` vs `agm`

`hc` is the **hands** (run, look, type into terminals). `agm` is the **ledger and the rules** (record, check quotas, block dangerous actions) — agm calls `hc` under the hood.

| Task | Use |
|---|---|
| Open an agent **to work with it yourself** | `hc run` / open in herdr (then `agm manage` if you want agm to rotate it) |
| Look in / type directly | `hc attach t5`, `hc read t5` |
| Run commands or background tests (not agents) | `hc run --bg …`, `hc exec …` |
| **Assign work to a worker** (spawn an agent per task) | `agm spawn worker-mid --task login-7 -- "…"` |
| **Message an agent** | `agm send w-login-7-1 --type ASSIGN --task login-7 "…"` |
| **Answer an agent asking a question / permission** | `agm reply 1 "yes"` (or `r` in the TUI) |
| **Stop an agent** | `agm kill t5` (guarded; `hc kill` is not) |
| See tokens, quota, who is waiting for you | `agm quota / ls / cost / inbox / tui` |

Rules of thumb:
1. **Agent-team** work (assign, message, answer, stop, spawn) → `agm`.
2. **You operating by hand** → `hc`.
3. Agents talking to each other → always `agm send` (so there's a record and questions reach your inbox).

Agents started with `hc run` are still **metered**, but have no task label → agm won't apply task budgets to them. For full management, spawn with `agm spawn`; for hand-opened Claude Code/Codex sessions, enable rotation with `agm manage <t>`.

## 6. Letting agents use agm

Add this to your project's `AGENTS.md` (read by Codex, OpenCode) and `CLAUDE.md` (read by Claude):

```markdown
## Communication via agmag
- Message another agent: `agm send <terminal-name> --type ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL --task <ID> "<short text>"`
- Need a user decision: `agm send user --type QUESTION --task <ID> "<question>"` (goes to the user's inbox)
- Check the inbox (Codex manager): `agm inbox --json`
- Never use `agm kill` on Codex/Claude sessions — only the user may do that.
```

Message kinds: `ASSIGN` assign · `REPORT` report · `ERROR` error · `QUESTION` question · `BLOCKED` blocked · `PASS` pass · `FAIL` fail. The Vietnamese codes of agm < 0.9 are still accepted.

agm knows who is sending via the `HC_TERMINAL_ID` variable that herdr-core sets in each terminal. Every command prints JSON when output is not a terminal (or with `--json`) so agents can parse it. See [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md) (Vietnamese) for a detailed agent guide.

### MCP server

`agm mcp` is an MCP server over stdio (newline-delimited JSON-RPC 2.0; protocol versions 2025-06-18, 2025-03-26, 2024-11-05) so Claude Code and OpenCode can call agm as tools. Register it:

```bash
# Claude Code
claude mcp add -s user agm -- agm mcp
```

```json
// opencode.json
{"mcp":{"agm":{"type":"local","command":["agm","mcp"]}}}
```

| Tool | Purpose |
|---|---|
| `agm_send` | Send a recorded message (`kind`: `ASSIGN\|REPORT\|ERROR\|QUESTION\|BLOCKED\|PASS\|FAIL`; the Vietnamese codes of agm < 0.9 are also accepted). Inside a run, `to: "parent"` reaches the coordinating terminal |
| `agm_inbox` | Read the inbox |
| `agm_ps` | List herdr-core terminals |
| `agm_quota` | Subscription quota as stored in the DB, kept fresh by `agm daemon` (no log scan, no refresh) |
| `agm_spawn` | Spawn an agent (same checks as `agm spawn`) |
| `agm_branch_get` | Read an entry of `BRANCHES.md` (`branches_file` must be an absolute path) |
| `agm_branch_update` | Update an entry of an existing `BRANCHES.md` (absolute `branches_file`; same rules as `agm branch set`) |
| `agm_approval_check` | Check whether an action may be auto-approved for a lane/task (read-only; same rule and JSON as `agm approval check`) |
| `agm_workflow_submit` | Submit a workflow run (`task_id`, absolute `repo_cwd`; optional `task_file`, `gate_cmd`, `tier`, `manager`, `branch_entry`); terminals with role `worker` are refused |
| `agm_workflow_status` | List active runs, or one run by `task_id`; returns `{"runs":[…]}` |

Besides tools, `agm mcp` advertises the `resources` capability: `resources/list` returns `skill://index.json` plus one short entry per configured skill, and `resources/read` serves `skill://<name>/SKILL.md`, `skill://<name>/references/<file>` and the index. `resources/templates/list` is static. Skills come from `[skills] paths` in `providers.toml` and, when `[skills].builtin` is on, the built-in `agm-worker-protocol`, `agm-reviewer-protocol` and `agm-branch-ready-protocol`; path traversal (`..`, `\`, `:` in a segment, encoded or odd characters) is rejected, and `%XX` in a URI segment is decoded and re-validated. No tool call is needed to discover or read skills.

It also advertises `prompts`: `prompts/list` returns one prompt per catalog skill (built-ins included) with an optional `request` argument, and `prompts/get` returns the skill's `SKILL.md` text wrapped for that request. Prompts are read-only and open to every role, like `resources/*`.

The tool set can be restricted with `agm mcp --role R`. The flag and the role stored in `agm.db` for the calling terminal are combined and the most restrictive one wins: `--role` can restrict but never widen a DB restriction. Roles `worker`, `explore`, `auditor` and `audit` only see `agm_send`, `agm_quota`, `agm_branch_get` and all `resources/*` — `agm_spawn`, `agm_branch_update` and `agm_workflow_submit` are hidden and refused before any side effect, with a `mcp_denied` action logged. Ordinary workers can therefore mount `agm mcp --role worker` safely; manager/review profiles (BOT-CEO, Copilot, reviewers) may mount `agm mcp` for the full tool set.

The sender is the caller's `HC_TERMINAL_ID`, or `agent` — never `user`. Unknown tool arguments are rejected. `agm mcp` has no kill/interrupt/manage/cleanup tools (nor reply/done); those stay with the user. It also has no tool to add or revoke approval grants: only a TTY user can do that.

### BRANCHES.md

`agm branch get <ENTRY> [--file PATH]` prints one entry; `agm branch set <ENTRY> <KEY=VALUE>... [--file PATH] [--worktree PATH]` updates it. `--file` defaults to `BRANCHES.md`, which must already exist (agm never creates it; create it with a title line first); the MCP tools need an absolute path. Entries are `### <lane>/<slug>` blocks of `- key: value` lines.

Writes take an OS file lock at `<dir of BRANCHES.md>/.agents/.runtime/locks/branches.lock` (wait up to 30 s, no TTL or stale reclaim) and write via temp file + rename. The kernel releases the lock on exit or crash; a paused process keeps it. **Never delete the lock file**, even after release. The legacy `branches/` lock directory is ignored and left untouched. WSL and native Windows agm do not share the lock on `/mnt/*`: never update the same `BRANCHES.md` from both concurrently.

Valid statuses: `wip blocked ready merging merged deployed needs-rebase failed`. Valid keys: `status lane tier head base depends_on migration touches_hotspot summary verify review docs registered git`. `status: ready` requires a 12–40 hex `head`, `--worktree`, a clean worktree, a matching HEAD and review evidence `review=.agents/reviews/<file>.md@<sha>` (first token; free text may follow): the review file must be committed at HEAD, mention the first 7 characters of `<sha>`, and nothing outside `.agents/` may change between `<sha>` and HEAD. The first verdict line must be `verdict: PASS` or `verdict: ĐẠT` (`kết luận: ĐẠT` also works; case-insensitive, Markdown bold/list prefixes accepted). PASS with Blocker items/headings or unknown `class:` tags is rejected. If a workflow run stores a PASS review reference for the entry, its path and SHA must match `review=`. `[branches].require_verdict = false` disables the verdict, Blocker, class tag and workflow review matching checks. If the entry is associated with a non-cancelled workflow run, agm requires a passing gate receipt in its database for the current HEAD. It accepts a receipt for an ancestor when only files in `.agents/` changed since the gate passed. If the receipt is missing or stale, re-run the gate. When `[branches].require_lane_receipt = true`, an entry with **no** non-cancelled workflow run also needs a lane receipt from `agm gate run --entry <ENTRY>` that covers HEAD (the same `.agents/`-only ancestor rule); a failing receipt is stale evidence. Entries with a workflow run keep the workflow rule and ignore the lane receipt. Changing `head` or `review` of a `ready` entry re-runs the guard. Terminals with role `worker` are refused.

TLA+ models: [file lock](docs/tla/BranchesFileLock.tla), [workflow lifecycle](docs/tla/WorkflowLifecycle.tla), [managed rotation](docs/tla/ManagedRotation.tla). See [findings and limits](docs/tla/FINDINGS.md): workflow/rotation counterexamples are characterized by tests, not fixed in this release.

## 7. All commands

| Command | Purpose |
|---|---|
| `agm quota [--account <name>] [--refresh]` · `agm quota disable\|enable\|forget <provider>` | Subscription quota left per time window (`--refresh`: read agy, Codex, and OpenCode Go quota now; stale rows are marked in the table, the TUI and in `--json`). `disable`/`enable` toggle `[policy].disabled_quota_providers` for `codex`, `codex@<account>`, or `opencode-go` without deleting history; transitioning disabled → enabled runs one targeted refresh. `forget` deletes every quota row of the provider plus its `quota_limited` and retired-warning flags, and is refused while a `provider:<p>:<minutes>` budget exists (run `agm budget rm` first) or when the provider has no rows (`no quota data for provider <p>`); all three subcommands are user-only |
| `agm ls [--days N]` | Sessions: source, model, tokens, % context, warnings |
| `agm cost [--by model\|day\|month\|source\|cwd\|account] [--days N \| --window 24h\|today\|month\|4months] [--summary]` | Token totals with a bold **SUM** row; 24h/today/this-month summary + 4-month bar chart in local time. **USD** = tokens × each model's list API price for every model (subscriptions included, as what the usage would cost on the API); `≥ $x` when some tokens have no known price, `?` when none do. `billed (API)` in `--summary` is what API-billed models actually cost |
| `agm log <session> [--limit N] [--full]` · `agm log --grep TEXT [--task ID] [--kind KIND] [--limit N] [--json]` | Turn summaries (`--full`: raw log lines, Codex/Claude only); or fast search across actions, messages and workflow errors (`--json`: array of hits). `--grep` patterns of 3+ characters use the FTS5 trigram index and match case-insensitively across Unicode; shorter patterns use `LIKE` as before |
| `agm scan [--days N \| --since YYYY-MM-DD]` | Scan Codex/Claude/agy/OpenCode logs now (view commands scan automatically) |
| `agm daemon [--interval 10] [--replay <file>]` · `agm daemon --bg [--interval N]` · `agm daemon status` · `agm daemon stop [--timeout 30]` | Background: hc events, log scanning, terminal↔session matching, budgets, rotation (`--replay`: load events from a file, for debugging; takes no lock). `--bg`: detached daemon with stdout/stderr in `daemon.log`; `status`: running or not, plus a stale pid file; `stop`: graceful stop request, then a verified forced stop after the timeout. `stop` and `--bg` are user-only; `status` is read-only. See [section 4](#4-background-daemon-and-dashboard) |
| `agm sys` | Live machine load: CPU % with a grid of **every logical core** (`#0 ██████▏░ 76%`, busiest core and idle count on the CPU line), RAM (and swap), every disk (used/free, read/write per second) and each agent's **process tree** (`claude-code`, `codex`, `opencode`, `agy`; desktop apps as `claude-app`, `codex-app`, `agy-app`): process count, RAM, % of machine CPU, plus a **Σ SUM** row. Colored report in three sections (MACHINE · DISKS · AGENTS) opening with a load verdict: green `● OK` (room for more workers), yellow `● BUSY` (CPU or RAM ≥ 60%), red `● HIGH LOAD` (≥ 85%, hold off spawning) and `⚠ <disk> nearly full` at 90%. Each agent keeps its TERMINALS color and gets a RAM-share bar. Takes about 1–1.5 s (CPU % needs two readings, plus a scan of the process table); nothing is stored. `--json` for agents, `NO_COLOR=1` for plain text. `--check` prints `ok` / `ok (warn: …)` / `busy: …`: exit code **0** (warnings included) or **7** when busy; `--samples N` overrides the CPU sample count for one check (CPU is advisory) |
| `agm tui [--refresh 2]` | Dashboard. The header always shows `cpu · ram · fullest disk` (green < 60%, yellow < 85%, red); `view system` adds the full SYSTEM section, with one colored column per core (`┊ cores ▆▃▆▅▅▅`) |
| `agm ps [--all]` | herdr-core terminals known to agm |
| `agm run start\|finish\|ls\|show\|prompt\|cancel\|check [--retake-of ID] [--batch B]` | Headless run records: `start` prints the id and sends the ASSIGN to the parent, `finish` records the authoritative outcome, `agm run show <id>` prints the prompt, messages and the retake hint, `prompt` re-prints the prompt with a note, `cancel --batch` stops a batch before the next worker. `ls` and `show` print JSON when piped; the others print text unless `--json` is given. `scripts/agm-run.sh one\|tasks\|retake` drives the workers and reports through agm |
| `agm ratchet report [DIR] [--threshold N] [--json]` | Aggregate `class:` tags in `.agents/reviews/*.md` into pushdown candidates (no database, no Python); default `DIR` is `.agents/reviews`, default threshold `2` |
| `agm messages prune --older-than <N>d\|<N>h [--dry-run]` | Delete old messages and resolved inbox items (user only, `y` confirmation; keeps open inbox items and messages of running runs / active workflow tasks) |
| `agm inbox [--all]` · `agm reply <#> <text>` · `agm done <IDS...> [--kind K] [--terminal T] [--source S]` | Inbox; answer an agent's question; dismiss inbox item(s) |
| `agm send <target> --type <TYPE> [--task ID] <text>` | Send a recorded message; target `user` → inbox |
| `agm spawn <template> --task <ID> [--account <name>] [--role worker] [--name …] [--cwd …] [--ignore-health] -- <args…>` | Spawn an agent (`hc run --bg --outlive-parent`), keeping each argument after `--` intact; if `<template>` is an hc template, those arguments are joined into one task string. On Windows, when `hc run <template>` fails with `cannot start "sh"`, agm falls back to running the template's `command:` directly and sends the template body plus the task to the terminal; if that brief cannot be delivered (agent not ready within 20 s, terminal exited), the brief goes to the inbox (`brief_failed`), the address is still printed and agm exits with code **3** — the terminal is running, so do not clean up its worktree or spawn again. Checks `max_workers`, budgets and machine health: RAM/disk pressure refuses the spawn (`machine busy: …`), CPU pressure only warns. `--ignore-health` bypasses RAM/disk for an interactive user only — MCP/workflow/rotation callers can never bypass; `agm sys --check` shows the verdict |
| `agm branch get <ENTRY> \| set <ENTRY> <KEY=VALUE>...` `[--file PATH] [--worktree PATH]` | Read / update an entry of `BRANCHES.md` under a lock, atomically |
| `agm gate run --worktree WT --base REV --gates "CMD" [--shell S] [--entry REPO/SLUG] [--task ID]` | Manual-lane gate. Requires a clean worktree and a `--base` that is an ancestor of HEAD (HEAD itself is allowed). Checks the diff for lint bypasses and checks commit prefixes when enabled with `--task`. Then runs the `;`-separated gate commands. Exit 0 on pass, 1 on a guard/gate failure, 2 on a bad precondition. With `--entry` it upserts a lane receipt for HEAD (pass or fail) that `ready` can require; without it the guard and gate still run and nothing is stored. CLI only. Refuses headless runs (`AGM_RUN_ID` set) and terminals with role `worker` |
| `agm workflow submit <ID> --repo <PATH> [--task-file PATH] [--gate CMD] [--gate-shell SHELL] [--tier T] [--manager T] [--worktree PATH] [--branch B] [--branch-entry REPO/SLUG] [--base REF] [--review-template T] [--docs-template T]` | Submit a task to the workflow engine (worktree + branch created by the daemon); prints the `TaskRun`. `--gate-shell` defaults to `[workflow].gate_shell`, then the platform shell, and only an interactive user may choose it. `--branch-entry` picks the `BRANCHES.md` entry and needs `[workflow].update_branches = true`. Since 0.10.1 submit also checks the task file. `skills:` must be one CSV line. `work_type: mechanical` needs an empty `skills:`. `snc: S/N/C` (each 0–2) plus `touches_hotspot:` must not resolve to a tier above the submitted one (C = 2 or a hotspot needs `strong`). `phase:` must be a known phase. `files_allowed:` is a comma-separated list of repo-relative globs (`*`, `?`, `**`, `dir/`), stored in the database at submit; the gate then fails if the diff touches any path outside it except `.agents/`. All of these fields are optional; `[workflow].strict_brief = true` makes the 12 harness brief fields mandatory |
| `agm workflow ls [--all]` · `show <ID> [--json]` · `resume <ID> [--extra-round]` · `cancel <ID>` | List active runs (`--all`: include finished), show every field, resume a paused/needs-attention run, cancel a run |
| `agm skills ls [--json]` | List configured skills as `name`, source dir, description and URI; built-in skills show `(built-in)`, and shadowed skills and warnings are reported |
| `agm skills resolve <CSV> [--json]` | Print absolute `SKILL.md` paths in input order for a comma-separated list of skill names (for `skill_refs:` in headless briefs); built-ins are materialized under `AGM_HOME/skills/builtin-0.8.0`; unknown names fail |
| `agm mcp [--role R] [--skills a,b]` | MCP server over stdio: 10 tools for unrestricted callers, or 3 tools (`agm_send`, `agm_quota`, `agm_branch_get`) plus `resources/*` for restricted roles (see [MCP server](#mcp-server)) |
| `agm kill <t> [--yes]` · `agm interrupt <t> [--yes]` | Kill / interrupt — Codex, Claude, unknown apps: **you only**, always requires typing `y` (`--yes` doesn't apply) |
| `agm manage <t> [--off] [--cmd … \| -- <argv>…]` | Enable/disable rotation management for a hand-opened Claude Code or Codex session |
| `agm rotate <t> [--yes]` | Rotate now: OpenCode worker (hand-off + kill + respawn) or a managed Claude/Codex session (hand-off + new session, old one is **not** killed) |
| `agm cleanup [targets…] [--all] [--yes]` | Manually clean up old handed-off sessions (one typed `y/N` confirmation; `--yes` is accepted for compatibility but does not skip it) |
| `agm budget set <scope> --soft X --hard Y [--action notify\|interrupt\|kill\|block]` · `ls` · `rm <scope>` | Budgets: `task:<ID>` (tokens) or `provider:<name>:<minutes>` (% quota); `block` is valid only for provider scopes (refuses spawns of templates mapped to that provider) |
| `agm policy on\|off\|status` | Enable/disable all automatic actions (emergency stop) |
| `agm approval add <lane> <task> <action> [--expires-ms MS] [--reason TEXT]` · `ls [--all]` · `revoke <lane> <task> <action>` · `check <action> [--lane L] [--task T]` | Delegated approvals. `add`/`revoke` require a human at an interactive terminal (identified by caller detection, so an agent inside an hc PTY is refused); add refuses empty fields and hard-prohibited actions. Actions are matched/stored case-insensitively (trimmed + lowercased); lane/task are trimmed. `--expires-ms` is an absolute epoch-ms deadline and must be in the future. A new grant supersedes older active grants for the same lane/task/action. `check` is read-only (writes no log row) and prints `{"decision","action","lane","task","source"}` (or one line on a TTY). Exit codes: **0** allowed, **5** requires human, **6** hard-prohibited. A global `[policy].delegated_actions` entry or an active lane/task grant allows an action; merge/push/deploy, billing/quota changes, killing Claude/Codex, harness changes and grant self-extension always require a human |
| `agm link <t> <session>` | Manually pair terminal ↔ session when agm isn't sure |
| `agm ask [--model gemini-pro-orchestrator-argon] [--timeout 300] <question>` | One-shot agy question (read-only, runs in a temp dir outside the repo), tokens recorded |
| `agm hook install` · `agm hook statusline` | Install / run the Claude Code statusline hook |

**Scoped skills (0.11.2).** `agm mcp --skills a,b` serves exactly those names on every endpoint (`resources/list`, `skill://index.json`, `resources/read`, `prompts/list`, `prompts/get`), plus `agm-worker-protocol` when the effective role is restricted. An unlisted skill answers exactly like an unknown skill (fail closed); a listed name that is not in the catalog exits 2; without the flag nothing changes.

**Brief skill ceiling (0.11.2).** `[workflow].max_brief_skills` (default 3, must be >= 1) makes `validate_brief` reject a `skills:` line with more entries; `skills: none` and an empty line count as 0. It applies in strict and non-strict mode alike, with no justification field.

**One bypass rule (0.11.2).** Worker and reviewer briefs carry the single line: Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them. The docs brief no longer repeats it, the worker skill points to the gate, and the reviewer skill points to the brief instead of copying the review-class list.

The workflow guard and `agm gate run` protect the entire `.mypy.ini` and `pyrightconfig.json` files.

Global flag: `--json` (default when output is not a terminal).

Since 0.11.0, `agm run ls` and `agm run show` follow that rule: they print JSON when stdout is not a terminal, with or without `--json`. `run start`, `finish`, `cancel`, `prompt` and `check` still print text unless `--json` is given, so `scripts/agm-run.sh` can parse them.

**Ratchet report (0.11.0).** `agm ratchet report [DIR] [--threshold N] [--json]` scans the `*.md` files directly in `DIR` (default `.agents/reviews`) and reports each `class:` tag with its count, high-severity count and list of review files. A class becomes a pushdown candidate at `count >= threshold` (default 2) or when it has `severity: high`/`critical`. The command only reads files — no database, no Python — and matches `ratchet_report.py` field for field. Use it for the downward ratchet loop in [VERIFICATION-LAYERS.md §3](docs/VERIFICATION-LAYERS.md#3-downward-ratchet-gardener-loop--memory-format).

**Workflow recovery (0.10.3).** `agm workflow resume <ID> --extra-round` grants one additional review round when a run stopped at the review cap; without the flag that resume is refused. Other attention reasons still resume without the flag (and ignore it if supplied). `needs_attention` remains a user stop, never automatic progress.

Ready always requires a gate at HEAD or an `.agents/`-only diff since the last gate. The exported receipt at `.agents/.runtime/audit/<ID>.json` records `gate_sha` (the actual gated commit) and `head_sha` (current HEAD); when they differ it adds `gate_scope: .agents/-only diff`. Missing gate evidence or Git errors trigger another gate. `[workflow].regate_after_docs` is deprecated and has no effect since 0.10.3; the key is retained so old config files still load, even with `false`.

Stage retirement is durable across daemon restarts. A live Claude Code/Codex reviewer is never killed or interrupted: the workflow opens a `retire_manual` inbox item for manual retirement instead. Failed automatic OpenCode retirement also opens this item; disabling `retire_workers` deliberately keeps the terminals.

## 8. Token statistics over time

All time boundaries use **local machine time**, not UTC.

```powershell
agm cost --summary              # 24h / Today / This month table + 4-month bar chart
agm cost --by month             # totals per month
agm cost --window today --by source
agm scan --since 2026-08-01     # backfill older logs (the TUI does this for missing months)
```

**Prices.** Built-in list prices live in `assets/prices.toml` (snapshot 2026-11-20 from the providers' public API prices; base tier, no long-context surcharge). OpenCode `provider/id`, dated ids and agy effort suffixes (`-high`) are matched automatically; ids ending in `-free` cost $0. Override or add a model in `~/.agmag/providers.toml`:

```toml
[models."codex-auto-review"]
provider = "codex"
price = { input = 2.0, output = 10.0, cache_read = 0.1, cache_write = 2.5 }   # USD / 1M tokens
```

- The number of months for statistics/backfill is set by `stats_months` in `providers.toml` (default: the last 4 calendar months).
- If a period hasn't been fully scanned, agm flags the data as possibly incomplete and suggests the `agm scan --since …` command, instead of silently showing low numbers.
- USD is computed only for `billing = "api"` models with a declared price; if any API model has no price, the USD total shows `?` (never a made-up 0).

## 9. Budgets, policy and rotation

**Budgets** (checked by the daemon every cycle):

```powershell
agm budget set task:login-7 --soft 2000000 --hard 5000000              # tokens for one task
agm budget set provider:codex:10080 --soft 80 --hard 95                 # % of weekly quota USED (10080 min); TUI/quota show what is left
agm budget set task:login-7 --soft 2000000 --hard 5000000 --action kill # hard limit → kill that task's OpenCode workers
agm budget set provider:codex:10080 --soft 80 --hard 95 --action block     # hard limit → refuse spawns of templates mapped to codex
```

- **Soft** limit exceeded → an inbox item (and a message to the manager terminal if `manager` is configured).
- **Hard** limit exceeded → inbox + action (`notify` by default); `agm spawn` for that task is refused.
- `--action block` is **provider scopes only**: while the hard limit is exceeded, spawns of any template mapped to that provider are refused from the CLI, MCP, rotation and the workflow engine (which waits instead of failing). A managed Claude/Codex rotation also waits (`rotation_wait`) instead of requesting a hand-off, because the successor session could not start. Map a template with `[templates."worker-mid"].provider = "codex"`. By default stale or missing quota data does not block; since 0.11.0, set `[policy].block_on_stale_quota = true` to block template spawns (`agm spawn`, workflow stage spawns and OpenCode rotation successors) when a `block` budget's reading is stale or missing. The block reason is fixed text with no age or timestamp, so a waiting workflow does not rewrite `last_error` on every tick. Managed Claude Code/Codex successors stay exempt: their waits have no deadline, so blocking them on stale quota could stall a rotation forever. To unblock, refresh the quota or turn the key off. Inbox text says spawns are blocked. No Codex/Claude session is killed.
- Each level fires **once**; dismissing the inbox item doesn't re-trigger it. Codex/Claude are never stopped automatically — only a suggestion in the inbox.

**Retired quota rows (0.11.4).** `[policy].quota_retire_days` (default `14`, `0` = never hide) hides every `(provider, window)` pair whose newest row is older than N days from `agm quota`, the TUI, the board and MCP status; `--json` simply drops the rows. Text output adds one footer line: `hidden (no data for more than 14 days): agy-argon 10080m (seen 16d ago). Remove with: agm quota forget <provider>`. New data brings the pair back at once. On every daemon tick, a `provider:<p>:<w>` budget that points at a hidden pair opens one `retired_budget` inbox item (no duplicate while one is open; after dismissal it reopens only when a newer row arrives), and an unrecognised agy bucket id opens one `agy_bucket` item: `agy quota bucket "<id>" (window "<w>") is not recognised; agm ignores it until a release maps it`. `agm quota --refresh` also lists the skipped ids.

**Temporarily disabling a quota provider (0.13.0 proposal / Unreleased).** Use `agm quota disable <provider>` and `agm quota enable <provider>` (stored in `[policy].disabled_quota_providers`, default `[]`; currently supports exact names `codex`, `codex@<account>`, and `opencode-go`) when pausing a subscription:

- **Disable (`disabled_quota_providers`):** hides all windows of that provider from CLI, JSON, TUI, Board, MCP, and the retired footer on the next refresh, and stops active polling and `quota --refresh` for that provider. Local session/cost scans, passive log ingestion, stored history, `quota_limited` flags, and budget/rotation safety enforcement continue unchanged. Re-enabling via CLI runs a single targeted refresh (even if its poll interval is `0`).
- **Poll interval `0` (`*_quota_poll_min = 0`):** stops automatic background polling only; rows stay visible and manual `agm quota --refresh` still queries the provider.
- **Age retirement (`quota_retire_days`):** automatically hides only pairs whose newest sample is older than N days while leaving active polling enabled.
- **Permanent deletion (`agm quota forget <provider>`):** deletes all stored quota rows and flags from SQLite (requires removing budgets first).

**OpenCode worker rotation** (worker = spawned with `agm spawn` using `--role worker`):

1. Context ≥ `ctx_warn` (50%) → warning in the inbox.
2. Context ≥ `ctx_rotate` (70%) and the worker is idle → agm asks it to write a hand-off to `.agents/log/<ID>.md` and commit.
3. When the worker finishes its turn: agm checks for a **clean worktree** and **a new commit touching that file**, verifies it can start a new session → kills the old session → starts a new one with the **same template/model/directory** and the task "read tasks/log/git log and continue".
4. If the hand-off isn't done yet, it waits; after `handoff_timeout_min` → inbox notice, **old session kept**. No automatic retry after failure — use `agm rotate <t>`.

**Claude Code & Codex session rotation (never auto-kills the old session):**

1. A hand-opened session must be enabled once with `agm manage <t>` — only **you** can do this. agm stores a `launch_spec` (the launch command, sanitized per app; you can specify it with `--cmd "…"` or `-- <argv>…`). Claude requires `agm hook install`. Disable with `agm manage <t> --off`.
2. When it reaches `interactive_ctx_rotate` (default 50%; warning at `interactive_ctx_warn`, 40%) and is idle (`idle` or `done`), agm asks it to write a hand-off to `.agents/handoff/<id>-<ts>.md` ending with the marker `<!-- agm:handoff-done -->`. agm adds `.agents/handoff/` to the repo's `info/exclude` (git worktrees supported) and does not force a WIP commit.
3. Once the hand-off file is valid, agm opens a new session that reads it and then **waits for you** to continue; the old session stays as `[HANDED OFF]` so you can review it and clean it up manually with `agm cleanup` (or `c` in the TUI). This is a coordination convention (no OS-level write lock on the old session) — avoid editing in both windows; the TUI warns in red when both run in the same directory.

`agm policy off` disables all automatic actions (works even if `providers.toml` is broken).

Since 0.10.3, rotation start is atomic: only one active rotation per source terminal. A busy source left `pending` beyond `handoff_timeout_min` gets one `waiting_idle` inbox warning per rotation, without changing state or sending, killing or spawning anything. `cancelled` is a terminal outcome.

`[policy].spawn_wait_max_min` defaults to `30` minutes (minimum `1`). A machine-blocked successor spawn changes to `needs_attention` after the deadline, leaving the source live with no kill or interrupt. OpenCode's deadline is `handoff_timeout_min + spawn_wait_max_min` after the request; Claude/Codex use `spawn_wait_max_min` after the handoff timestamp. Provider backpressure is separate: an idle interactive `pending` rotation or a provider-blocked `handoff_ready` can still wait without this deadline. Progress assumes busy agents eventually become idle and provider blocks are eventually lifted.

`[policy].provider_wait_max_min` defaults to `0` (no deadline, today's behaviour). When it is on, a pending interactive rotation (`successor_blocked`), the `handoff_ready` precheck and a workflow run in `spawning` move to `needs_attention` with `provider blocked for more than N min: <reason>`. The clock starts at the first provider block in the row's current state or stage and is cleared by any state or stage change, so a block that lifts at the deadline proceeds normally; busy and worker-slot waits inside the same state still count. Resume as today (`agm workflow resume`, a new rotation request) — the cleared clock means it waits again instead of stopping on the first tick. No source session is ever killed or interrupted.

## 10. Configuration

### Windows with WSL

Run AGM on Windows. To include Agy and Codex sessions from Ubuntu-D, add this section to the Windows `~/.agmag/providers.toml` and restart the daemon if running.

```toml
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]
```

```powershell
agm sys --check --json
agm scan --days 1
agm ls --json
agm ps --json
agm cost --by account --days 7
agm quota --account wsl --refresh
agm spawn codex --account wsl --task review --cwd D:\Project\agmag
```

`agm ls` and `agm ps` include `account` in text and JSON. The dashboard adds an `acct` column when a non-default terminal is present. Filtered quota refreshes scan and poll only the requested account. Use the complete provider name with `quota forget`. With WSL accounts configured, `sys --check --json` adds a `wsl` array with the distro, home, executable paths, log roots and warnings. A WSL warning alone does not cause the machine-busy exit code 7.

AGM discovers the Linux home directory and supports Snap's Agy data directory. Optional overrides are `home`, `agy_dir` (the parent of `brain`) and `codex_dir` (the sessions directory). Give each account distinct log roots. Scans and quota refreshes can start the distro. Schema v15 assigns existing sessions to `win`. Use the same AGM build for the CLI and daemon.

`--account` overrides `account` in `[templates.<name>]` and defaults to `win` when neither is set. For a template with `provider = "codex"`, use `provider:codex@wsl:10080` for the WSL weekly budget and `provider:codex:10080` for Windows. The `max_workers` limit applies across accounts.

`~/.agmag/providers.toml` (no file → defaults from [assets/providers.default.toml](assets/providers.default.toml)):

```toml
[providers.codex]
billing = "subscription"        # subscription: % quota; USD shown only as list-price value, never billed
[providers.claude]
billing = "subscription"
[providers.openrouter]
billing = "api"                 # pay per token: this USD is actually billed (shown as `billed (API)`)

[models."gpt-6.1-sol"]
provider = "codex"              # OpenCode using openai/gpt-6.1-sol also consumes ChatGPT quota
context_window = 475000
[models."some-api-model"]
provider = "openrouter"
price = { input = 3.0, cache_read = 0.3, cache_write = 3.75, output = 15.0 }   # USD per 1M tokens

[aliases]
"opus" = "claude-opus-5-5"

[tui]
messages_max_age_h = 72         # hide messages older than this in the TUI; 0 = never hide

[policy]
max_workers = 3                 # max concurrent workers
manager = "codex-mgr"           # terminal receiving budget alerts; empty = inbox only
ctx_warn = 50                   # % context: warn (OpenCode workers and other apps)
ctx_rotate = 70                 # % context: rotate session (OpenCode workers and other apps)
interactive_ctx_warn = 40       # % context: warn, Claude Code/Codex sessions
interactive_ctx_rotate = 50     # % context: rotate, Claude Code/Codex sessions
handoff_timeout_min = 10
spawn_wait_max_min = 30          # machine-blocked successor spawn wait (minutes, >= 1)
provider_wait_max_min = 0        # provider-wait deadline in minutes; 0 = no deadline
link_timeout_min = 5
stats_months = 4                # number of recent calendar months for statistics & backfill
agy_quota_poll_min = 15         # minutes between agy quota reads (`agy --print /usage`); 0 = off
codex_quota_poll_min = 15       # minutes between Codex quota reads (`codex app-server`); 0 = off
quota_stale_min = 60            # minutes before quota data is treated as stale (also stale if newer package usage exists)
quota_retire_days = 14          # hide a (provider, window) pair with no data for more than N days; 0 = never hide
disabled_quota_providers = []   # exact quota providers hidden and skipped by active poll/refresh (e.g. ["opencode-go", "codex@wsl"])
block_on_stale_quota = false    # 0.11.0+: also block template spawns on stale/missing quota for a `block` provider budget
spawn_max_ram_pct = 95          # RAM used % that blocks spawn; omit (None) to disable (1..=100)
spawn_warn_cpu_pct = 95         # average CPU % that only warns, never blocks; omit (None) to disable
spawn_cpu_samples = 5           # CPU samples averaged for the warning (1..=30)
spawn_cpu_interval_ms = 1000    # ms between CPU samples (clamped to sysinfo's minimum update interval)
# spawn_min_free_disk_gb = 5    # min free GB on every disk that blocks spawn; absent (None) = off

[branches]
require_verdict = true            # check the verdict and match any stored workflow review reference
require_lane_receipt = false     # entries without a workflow run also need a passing agm gate run receipt

[workflow]
fast_template = "worker-fast"      # tier → hc template
mid_template = "worker-mid"
strong_template = "worker-strong"
reviewer_template = "reviewer"     # "" = no review stage
docs_template = ""                 # "" = no docs stage (default)
default_gate = ""                  # "" = none; fallback when no gate is supplied
gate_allow = []                    # additional full gate commands agents may submit
block_lint_bypass = true           # check lint suppressions, lint/CI config and protected paths before running the gate
require_commit_prefix = false      # with block_lint_bypass, require <task ID>: and exempt .agents/-only commits
strict_brief = false               # require all 12 harness brief fields at submit
max_brief_skills = 3               # ceiling for the brief `skills:` line (>= 1; none/empty = 0)
retire_workers = true
max_review_rounds = 2              # CHƯA ĐẠT verdicts before needs_attention (>= 1)
stage_timeout_min = 120            # working / reviewing / docs_updating (>= 1)
gate_timeout_min = 30              # one gate run (>= 1)
worktree_root = ""                 # "" = <parent of repo>/<repo dir name>.wt
gate_shell = ""                    # "" = platform shell; cmd, pwsh, powershell, sh or bash
regate_after_docs = true           # deprecated since 0.10.3; no effect, kept for old configs
update_branches = false            # update the BRANCHES.md entry when a run is ready
auto_resume = "off"                # "off" or "answered": resume a paused run after a reply

[skills]
paths = []                         # skill roots; each direct child dir with SKILL.md becomes a skill
builtin = true                     # include the built-in agm-* protocol skills

[templates."worker-mid"]
provider = "codex"                 # quota provider name (as in `agm quota`); enables provider `block` budgets
```

Skills from `[skills] paths` are served over MCP as `skill://` resources and can also be listed with `agm skills ls|resolve`. Relative or missing paths are skipped with a warning; a skill name is taken from front matter `name` or the directory name. `[skills].builtin` (default on) adds `agm-worker-protocol`, `agm-reviewer-protocol` and `agm-branch-ready-protocol`; a disk skill with the same name is shadowed with a warning, and `agm skills resolve` materializes the built-ins under `AGM_HOME/skills/builtin-0.8.0`. `[templates."<name>"] provider` is only an explicit mapping — nothing is inferred from a template's `command:`.

MCP and agent CLI submissions require the full gate command to match `default_gate` or a
`gate_allow` entry after whitespace normalization. The workflow runs the configured spelling.
Interactive users can submit custom gates.

Models without a declared price or context window show `?` — agm never invents a 0.

**OpenCode context windows.** For OpenCode models, a `[models."<providerID/id>"]` (or bare `[models."<id>"]`) entry in `providers.toml` always wins; otherwise agm reads the limit from OpenCode's own model catalog (`opencode api GET /api/model`, cached for the process). Nothing is guessed, so unknown models still show `?`. OpenCode sessions whose total token count is 0 (failed/empty assistant messages) are no longer flagged `unknown format?`.

**Environment variables** (optional):

| Variable | Default | Meaning |
|---|---|---|
| `AGM_HOME` | `~/.agmag` | Where `agm.db` and `providers.toml` live |
| `AGM_CODEX_DIR` · `AGM_CLAUDE_DIR` | `~/.codex/sessions` · `~/.claude/projects` | Where Codex / Claude Code logs are read from |
| `AGM_OPENCODE_DB` | `~/.local/share/opencode/opencode.db` | OpenCode database |
| `AGM_AGY_DIR` | `~/.gemini/antigravity-cli` | Antigravity CLI root directory |
| `AGM_CLAUDE_HOME` | `~` | Home directory containing `.claude/settings.json` (hook check for `manage`) |
| `AGM_HC_BIN` · `AGM_AGY_BIN` | `hc` · `agy` | Path to the `hc` / `agy` executables |

## 11. Safety and data

**Rules for stopping agents**

- **Codex and Claude are never stopped automatically** — not even during rotation. Agents and policy can only stop terminals that `hc get` confirms are OpenCode (allow-list); unknown apps → refused, with a suggestion routed to your inbox.
- The caller is classified as *agent when in doubt*: `HC_TERMINAL_ID` set but terminal unreadable, the terminal is an agent app, or no TTY → agent.
- Stopping Codex/Claude: you must type `y` at the terminal; `--yes` doesn't apply to them.
- `agm manage` and `agm cleanup` can only be run by the user and always require confirmation.
- The workflow engine stops only OpenCode workers, through the same authorization as `agm kill` (caller `agm-workflow`); it never calls `hc kill` directly.

**Data**

- agm **only reads** Claude/Codex logs, agy's `transcript.jsonl` + `conversation_summaries.db`, and `opencode.db` (only the two session/message tables — never the table holding credentials). Those tools' databases are opened `READ_ONLY`.
- Outside `~/.agmag/`, agm writes in only six places: `BRANCHES.md` and its lock file `.agents/.runtime/locks/branches.lock` (via `agm branch set` or the MCP tool `agm_branch_update`), the `statusLine` in `~/.claude/settings.json` (when you run `agm hook install`), a `.agents/handoff/` line in the repo's `info/exclude` (when rotating a managed Claude/Codex session; the hand-off file itself is written by the agent), the `agmag-ask` temp directory for `agm ask`, and git worktrees created by `agm workflow` (under `[workflow].worktree_root`, or `<parent of repo>/<repo dir name>.wt` by default) together with the copied `.agents/tasks/<id>.md`.
- Everything agm stores lives in `~/.agmag/agm.db` on your machine: tokens, quotas, ≤ 200-character summaries per turn, messages sent via `agm send`, the inbox, the intervention log. Nothing is sent anywhere.

## 12. Known limitations

- Sessions running in the HERDR APP are metered via logs, but only **herdr-core** terminals can be intervened on.
- agy tokens outside `antigravity-cli` (e.g. IDE sessions that don't write `transcript.jsonl`) can only be measured via `agm ask`.
- ChatGPT quota consumed by OpenCode isn't in any log; agm sees it indirectly via Codex's next `rate_limits` record.
- Provider budgets only warn; they don't block `spawn` yet (agm doesn't know which provider a template uses).
- `agm sys` matches agents by process name (no PID comes from herdr), so it counts every Claude Code/Codex/OpenCode/agy process on the machine, not only herdr terminals; a child counts for its nearest agent ancestor (a worker started by a CEO counts for the worker). Sizes use 1 GB = 1024³ bytes, like Windows Task Manager.
- Claude/Codex hand-off is a convention, not a write lock on the old session — if you keep typing in the old session, both may edit the same files.
- An agent with a TTY that clears `HC_TERMINAL_ID` and types `y` itself would theoretically be treated as the user (agm doesn't inspect the parent process tree).
- `agm tui` is a periodically redrawn panel + command line; no keyboard navigation yet.

## 13. Development

CI runs on GitHub Actions for every push and pull request. Linux and Windows run `cargo fmt --check`,
`cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked --no-fail-fast`; a Linux
harness job runs `python scripts/lint_harness.py` and the markdown/routing pytest suites.

Since 0.11.1, `scripts/agm-run.sh` picks its gates from marker files at the worktree root when `--gates` / `GATE_CMD` is not set:

| Marker | Language | Gates |
|---|---|---|
| `Cargo.toml` | rust | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast` |
| `pyproject.toml`, `setup.py`, `setup.cfg` | python | always `ruff check .` and `ruff format --check .`; `<PY> -m mypy .` when `mypy.ini`, `.mypy.ini` or `[tool.mypy]` exists; `pyright` when `pyrightconfig.json` or `[tool.pyright]` exists; tests with pytest when `pytest.ini`, `conftest.py`, `tests/conftest.py` or `[tool.pytest.ini_options]` exists, else `<PY> -m unittest discover -s tests` (or without `-s tests` when there is no `tests/`) |
| `package.json` | node | `<pm> run verify` when `scripts.verify` exists; otherwise `<pm> run lint`, `<pm> run typecheck` (only when present) and `<pm> test`. `<pm>` is `pnpm` with `pnpm-lock.yaml`, `yarn` with `yarn.lock`, else `npm` |
| `go.mod` | go | `test -z "$(gofmt -l .)"` (must print nothing), `go vet ./...`, `go test ./...` |

`<PY>` is `AGM_RUN_PYTHON`, else `python3`, else `python`. Every detected language runs in that order and the first failure stops the run, so no commit is kept. Test growth is summed over the detected languages. With no marker and no `--gates`, the gate **fails closed** with `no gates detected (...); pass --gates "CMD"` — a run cannot pass without a gate. Node counts only `it(` / `test(` lines, never `it.only(` / `test.only(`, and the worker prompt lists the detected gates instead of assuming Rust. A missing required Node `lint`/`test` script also fails closed with a message naming it; no gate uses `--if-present`.

Since 0.11.2 the runner calls `gate_summary` once before starting any `tasks` or `retake` run; when it fails it prints the message and exits 1 without a run record. `agm-run.sh` then commits, and runs `agm gate run` on that commit (lint-bypass guard plus gates). A gate failure with no extra changes still resets `--soft` to the pre-commit state; if the gate committed or dirtied the tree, the runner first runs `git reset -q --hard <runner-commit>` and then `git reset -q --soft <head_before>`, so the next model sees exactly the worker diff. Untracked files are never deleted, and gitignored files neither block the restore nor get deleted. Since 0.11.3 the restore reads every git list NUL-separated (`-z`), so quoted non-ASCII names such as `thư mục/é x.txt` cannot slip past the existence checks, and it refuses a deleted or type-changed tracked path whose parent inside the worktree is a symlink: `tracked path under a symlink at <parent>: <path>`. Pass `--entry REPO/SLUG` (or set `AGM_RUN_ENTRY`) to save a lane receipt that `agm branch set <ENTRY> status=ready` can require. `scripts/check_guardrails.py` and an independent review are still required before merge.

```powershell
cargo test                                    # ~190 tests
cargo clippy --all-targets
python -I tools/argon_review.py               # Gemini Argon (via agy) review per module group
python -I tools/sanitize_fixture.py <log.jsonl> <fixture.jsonl>   # sanitize a real log into a fixture
```

| Path | Contents |
|---|---|
| `src/parse/`, `src/ingest.rs`, `src/opencode.rs`, `src/agy.rs` | Read Codex/Claude/agy logs (jsonl) and OpenCode (SQLite) |
| `src/store/` | SQLite database (WAL, schema v13) shared by daemon and CLI |
| `src/daemon.rs`, `src/hc.rs`, `src/correlate.rs` | herdr-core events, `hc` client, terminal ↔ session matching |
| `src/actions.rs`, `src/policy.rs`, `src/rotation.rs`, `src/launch.rs`, `src/git.rs` | Guarded send/reply/spawn/kill, budgets, rotation & hand-off, `launch_spec`, git checks |
| `src/hook.rs`, `src/ask.rs` | Claude statusline hook, one-shot agy |
| `src/report.rs`, `src/dashboard.rs`, `src/main.rs`, `src/ops.rs`, `src/tui.rs` | Reports & statistics, TUI, CLI |
| `docs/superpowers/specs/` · `docs/superpowers/plans/` · `docs/reviews/` | Design, plans, review reports |
| `.agents/decisions/p0-research.md` | Verified log formats, hc events, statusline |
| [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md) · [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md) | Agent guide, herdr-core bot notes (Vietnamese) |
| [CHANGELOG.md](CHANGELOG.md) | Version history |
