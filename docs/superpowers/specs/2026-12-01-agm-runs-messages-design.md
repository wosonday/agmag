# agm runs: headless run records, English message kinds, old-message hiding and pruning

Date: 2026-12-01 · Target: agm 0.9.0 (schema v9) · Base: `feat/tui-ux` (agm 0.8.2, tab bar with a Messages tab).
Requested by the user (Vietnamese, translated): "the orchestration script must post reports into agm whenever a task
finishes (commit, gate failure, stop)"; "message kinds should move entirely to English"; "the `agm send` calls should
be made per headless run, for `opencode run`, `codex exec` and Copilot, so I can both control them and take the
requests back"; "add a way to hide or clean messages that are too old". The user asked for no further questions: the
decisions are listed under "Calls made by the author".

Plan: `docs/superpowers/plans/2026-12-01-agm-runs-messages-plan.md`.

## Intent

Since 2026-11-26 the orchestrator (Claude Code in a herdr pane) runs workers headless from shell scripts
(`opencode run`, `codex exec`, `copilot -p`). Those runs never call `agm send`, so the newest row in `messages` is days
old and the TUI's Messages panel shows nothing current. Progress lives only in a `STATUS.txt` in a temp directory that
the user does not see and that a reboot may delete. The user wants three things back:

1. **Visibility:** every headless run says, in agm, what it was asked and how it ended.
2. **Control:** the user can list runs, read one run's exact request and outcome, stop a batch, and re-dispatch
   ("take back") an unfinished request, with an answer attached if the run asked a question.
3. **A clean message list:** English kind names everywhere, and old messages out of the way (hidden in the TUI,
   prunable from the database on request).

## Goals

1. A durable record per headless run (`headless_runs`, schema v9) with tool, model, worktree, plan, task, parent
   (orchestrator terminal), the full prompt, status, exit code, commit and test counts.
2. A run identity `run:<id>` that `agm send` (CLI and MCP) uses as the sender when `AGM_RUN_ID` is set, so a headless
   worker's messages are attributed to the run, not to the orchestrator's terminal.
3. The runner posts the authoritative outcome for each run (REPORT on commit, ERROR on failure, BLOCKED "STOP" to the
   user's inbox when a task ran out of models); workers may add their own REPORT/QUESTION.
4. `agm run ls|show|prompt` to read runs back, `agm run start --retake-of <id> [--note …]` to re-dispatch, and
   `agm run cancel --batch` to stop a script after its current worker.
5. A maintained runner, `scripts/agm-run.sh` (`one`, `tasks`, `retake`), replacing the ad hoc scratchpad script.
6. English message kinds stored in the database (`ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL`), old rows
   migrated, Vietnamese codes still accepted as input.
7. The TUI (full screen and `--plain`) hides messages older than `[tui].messages_max_age_h` (default 72) with a
   one-line notice and a toggle; `agm messages prune --older-than <age>` deletes old rows after the user confirms.

## Non-goals

- agm launching or supervising worker processes (`agm run exec`): agm records, the script launches (see approaches).
- Killing a running headless worker from agm. `agm run cancel` stops the batch after the current worker; nothing in
  this change adds a kill or interrupt path.
- A PowerShell twin of the runner script.
- Changes to the workflow engine's state machine, to `agm board`, or to the tab bar (no new tab).
- herdr's own status kind (`terminals.kind`, shown as `BLOCKED (…)`): it comes from hc events, not from `agm send`.
- Review-file verdict words in `.agents/reviews/*.md` (`ĐẠT` in review prose): not message kinds, not parsed by agm.
- Translating the rest of the message body (`[ASSIGN] [ID x] từ t1: …` keeps `từ`) or other Vietnamese UI strings.
- Automatic pruning by the daemon.
- Editing the synced copy in `D:\.harnessing\agent-tutorial` (synced later, outside this repo).

## Anti-goals (a failure even if it works)

- A headless run gaining any user power, or any power beyond a restricted worker: it must never be classified as
  `Caller::User`, never kill or interrupt anything (Claude and Codex included), never spawn, approve, prune, reply,
  dismiss, change policy or manage branches.
- A message from or to a run being typed into a herdr terminal (the orchestrator's Claude pane in particular).
- The inbox filling with routine REPORT/ERROR rows from runs.
- Losing an open inbox item, or a message an active workflow run still reads, through pruning.
- Breaking a workflow run in flight because a message was written with a Vietnamese code by a not-yet-restarted 0.8.x
  daemon after the migration.
- Weakening `actions::authorize`, or breaking `agm tui --plain`.

## Current state (code facts, verified on `feat/agm-runs-messages` at `ba7d83c`)

Kinds:

- `src/actions.rs`: `KINDS` holds the seven Vietnamese codes; `KINDS_EN` pairs English names with them;
  `kind_to_english` / `kind_from_english` map between them; `normalize_done_kind` accepts both.
- `actions::send` validates `kind` against `KINDS` only, and `ops::send` (CLI) passes `--type` through unchanged. So
  **`agm send --type REPORT` fails today** despite the help text (checked with the installed 0.8.1 in a temp
  `AGM_HOME`: `loại tin 'REPORT' không hợp lệ`). MCP `agm_send` (`mcp.rs` `call_tool`) and the TUI `send`
  (`dashboard::split_kind`) do translate English names first.
- Code that matches or writes Vietnamese codes: `workflow/engine.rs` (`advance_stage` match on `HỎI|CHẶN`,
  `BÁO CÁO|ĐẠT|LỖI`, `ĐẠT`, `CHƯA ĐẠT`; SQL `kind = 'CHƯA ĐẠT'` in `is_queued_review_verdict`; sends `CHƯA ĐẠT`,
  `LỖI`, `ĐẠT`), `workflow/meta.rs` (worker/reviewer/docs briefs), `policy.rs` (`LỖI`), `rotation.rs` (`[GIAO]` in
  two prompts), `history.rs` (`--kind` filter), `board/state.rs` (compose default `GIAO`), `dashboard.rs`
  (`split_kind`, `KINDS_EN` in the help and `usage`), `main.rs` (send help), built-in skills
  `assets/skills/agm-worker-protocol/SKILL.md` and `agm-reviewer-protocol/SKILL.md`, and the harness docs.
- `messages_fts` (v8) is an external-content FTS5 table kept in sync by triggers on INSERT, DELETE and
  `UPDATE OF kind, to_t, text`. An `UPDATE messages SET kind = …` keeps FTS correct without a rebuild.
- `inbox` rows have no message id; for `source = 'message'` the text is `format_message`'s body, which starts with
  `[<kind>]`.

Identity and authorization:

- CLI sender: `ops::send` uses `HC_TERMINAL_ID` or `"user"`. MCP sender: `mcp_actor` uses `caller_terminal`
  (`HC_TERMINAL_ID`) or `"agent"`, never `"user"`.
- `actions::detect_caller` / `classify_caller`: `User` only with a TTY and a calling terminal that is not an agent;
  anything uncertain is `Agent`. `authorize` (kill/interrupt) lets an Agent stop only a freshly verified OpenCode
  terminal. `require_human` guards user-only commands. MCP `restricted_role` limits worker roles to `agm_send`,
  `agm_quota`, `agm_branch_get`.
- A headless child started from the orchestrator's pane inherits its `HC_TERMINAL_ID` and has no TTY. Today it is
  already an `Agent`, but anything it sends is recorded as coming from the orchestrator's terminal, and
  `agm send <terminal>` would type into a live herdr pane.

Storage and TUI:

- Schema v8 (`store/mod.rs` `SCHEMA_VERSION = 8`); migrations are additive, run in one `BEGIN IMMEDIATE`, and use
  `add_column_if_missing` / `CREATE … IF NOT EXISTS`.
- `task_runs` (workflow engine): primary key `task_id`, one row per task, advanced by the daemon, which spawns herdr
  terminals for it.
- `Config` is `deny_unknown_fields` and has no `[tui]` table.
- The TUI snapshot loads the 50 newest messages (`SNAPSHOT_MESSAGES`); `--plain` prints 5. The Workflows section is
  rendered once by `dashboard::render_section_body` for both `--plain` and the full-screen app (`draw_bridged`).
- `agm cleanup` is the rotation cleanup (handed-off terminals), user-only with a typed `y/N`.

The ad hoc runner (`run_tasks.sh` in the session scratchpad) loops over `N:model,model…` specs: waits for
`agm sys --check`, runs the worker with `timeout 3000`, checks for changes, runs fmt/clippy/test, requires the
`#[test]` count to grow (except listed tasks), commits, tries the next model with the gate tail appended, and stops
the batch when every model failed. It writes only `STATUS.txt` and per-worker logs.

## Run identity

### Approaches considered

- **A. Pseudo-terminals (`terminals` row with address `run:12`).** The Terminals table, last-message column and
  party labels would work at once. Rejected: the daemon reconciles `terminals` with hc events, `authorize` and
  cleanup call `hc get` on addresses, rotation/linking assume herdr sessions, and ghost rows would appear among real
  panes.
- **B. Reuse `task_runs`.** Rejected: one row per task (a task has several attempts, one per model), and the daemon
  advances every active row, spawning herdr terminals for it.
- **C. New `headless_runs` table, party name `run:<id>`, identity through the environment variable `AGM_RUN_ID`
  (chosen).** Small, isolated, no interaction with the daemon. The environment variable reaches every process the
  worker starts (its shell, `agm send`, and the `agm mcp` server OpenCode launches), so prompts stay tool-agnostic.
  A command-line flag (`agm send --run 12`) would have to be repeated by the model and is no harder to forge.

`AGM_RUN_ID` is an attribution label, not a security boundary: a worker can unset it. The security boundary stays
what it is today (a headless process has no TTY, so it is an Agent), and the rules below only ever restrict further.

### Data model (schema v9)

```sql
-- v9: headless runs (opencode run / codex exec / copilot -p) recorded by `agm run`.
CREATE TABLE IF NOT EXISTS headless_runs (
    id           INTEGER PRIMARY KEY,
    tool         TEXT NOT NULL,             -- opencode | codex | copilot | other
    model        TEXT,
    worktree     TEXT NOT NULL,             -- absolute working directory of the worker
    plan         TEXT,                      -- plan path, relative to worktree
    task         TEXT,                      -- plan task number or task id ("3", "login-7")
    title        TEXT,                      -- "Task 3: Schema v9"
    batch        TEXT,                      -- one runner invocation; groups runs and is the cancel unit
    parent       TEXT NOT NULL,             -- orchestrator terminal (HC_TERMINAL_ID), or 'user' / 'agent'
    retake_of    INTEGER,                   -- run this one re-dispatches (no FK: pruning may remove it)
    prompt       TEXT NOT NULL,             -- the full request given to the worker (<= 64 KiB)
    log_path     TEXT,
    status       TEXT NOT NULL,             -- running | done | failed | abandoned
    reason       TEXT,                      -- gates | no_changes | no_tests | exit | timeout | question | cancelled
    exit_code    INTEGER,
    commit_sha   TEXT,
    tests_before INTEGER,
    tests_after  INTEGER,
    detail       TEXT,                      -- failure tail, <= 4000 chars
    started_ms   INTEGER NOT NULL,
    finished_ms  INTEGER,
    updated_ms   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_headless_runs_status ON headless_runs(status);
CREATE INDEX IF NOT EXISTS idx_headless_runs_batch ON headless_runs(batch);
CREATE INDEX IF NOT EXISTS idx_messages_ts ON messages(ts_ms);
```

Plus, in Rust within the same migration: `add_column_if_missing("messages", "run_id", "INTEGER")`,
`CREATE INDEX IF NOT EXISTS idx_messages_run ON messages(run_id)`, the English-kind rewrite (below), then
`PRAGMA user_version = 9`. Every statement is idempotent, so re-running the v9 step on a database that already has
the table and column is harmless (the migration test relies on that).

`MessageRow` is not changed (it is built literally in many tests). `run_id` is written by a new
`Store::add_run_message(&MessageRow, run_id)` and read by `Store::messages_for_run(run_id)`.

Run batch cancellation uses the existing `settings` table (key `run_cancel:<batch>`, value = epoch ms): no extra
table.

### How `agm send` uses it

- `ops::run_env()` reads `AGM_RUN_ID` (non-empty). `runs::parse_run_env` accepts `run:<n>` or `<n>`.
- CLI `agm send` inside a run: sender = `run:<n>`. MCP inside a run: `caller_terminal = Some("run:<n>")`, so
  `mcp_actor` returns it.
- `actions::send` routes on the parties, after normalising `kind` to its canonical English name:
  - **from `run:<n>`** → `runs::send_from_run`: the run must exist and be `running` (else an error, so a stray
    send after the run finished is visible). Destination `parent` resolves to the run's parent; `task` defaults to
    the run's task. The message is **recorded only** (status `recorded`, `run_id = n`), never typed into a terminal.
    If the destination is `user` and the kind is `QUESTION` or `BLOCKED`, an inbox item is opened with terminal
    `run:<n>` (status `inbox`); a REPORT/ERROR/PASS/FAIL/ASSIGN addressed to `user` is recorded only.
  - **to `run:<n>`** (from anyone else) → recorded only, `run_id = n`, no hc call.
  - **to `parent` outside a run** → error ("`parent` only works inside a headless run").
  - a sender that starts with `run:` but does not parse → error.
  - everything else → today's behaviour.

### Authorization rules (fail-closed)

1. **Presence decides.** Any non-empty `AGM_RUN_ID`, valid or not, makes the process a run caller.
2. **Command allowlist** (`main.rs`, checked before dispatch): a run caller may use only `send`, `inbox`, `ps`,
   `quota`, `log`, `ls`, `cost`, `scan`, `branch get`, `skills ls|resolve`, `workflow ls|show`,
   `run ls|show|prompt|check`, `mcp`, `sys`, `hook statusline`. Everything else (including `run start|finish|cancel`,
   `spawn`, `kill`, `interrupt`, `rotate`, `manage`, `cleanup`, `messages prune`, `done`, `reply`, `approval`,
   `policy`, `budget`, `branch set`, `workflow submit|resume|cancel`, `daemon`, `tui`, `board`, `ask`,
   `hook install`) fails with `headless run run:<n> may not use '<cmd>'`.
3. **Caller classification.** `ops::caller()` returns `Caller::Agent(Some("run:<n>"))` for a run caller before
   any TTY or terminal check (never `User`).
4. **`authorize`** refuses kill/interrupt for any caller whose name starts with `run:`, whatever the target app
   (stricter than the Agent rule, which allows verified OpenCode terminals). Refusals are logged as today.
5. **MCP.** A run caller's MCP server is forced to role `worker` (`agm_send`, `agm_quota`, `agm_branch_get` and
   `resources/*` only), whatever `--role` says.
6. **`agm reply`** on an inbox item whose terminal is `run:<n>` fails with a hint to re-dispatch with the answer
   (a headless run cannot read input). `agm done` works as usual (user action).
7. `agm run start|finish|cancel` are open to the user and to agents (the orchestrator script is an Agent) but not to
   runs (rule 2), so a worker cannot finish its own run or start nested ones.

## Runner shape

### Approaches considered

- **A. `agm run exec -- <cmd>`: agm launches and supervises the worker.** One command, the run can never be left
  `running`. Rejected for this release: agm would own process supervision (stdin/stdout plumbing, timeouts,
  Windows process-tree termination), which is a new kill path and the largest code; the gates and commits would
  still need a script.
- **B. Keep ad hoc scripts per session.** Rejected: nothing reaches agm, and scripts in the scratchpad are lost.
- **C. Record primitives in agm + one maintained bash script (chosen).** agm gets `agm run start|finish|ls|show|
  prompt|cancel|check`; `scripts/agm-run.sh` launches tools, runs gates, commits, and calls agm at each step. The
  smallest Rust change that gives the user control, and the script is versioned and tested.

One bash script, no PowerShell twin: the orchestrator already drives workers from Git Bash, the three tool CLIs are
invoked the same way there, the script also runs under WSL/Linux, and two copies would drift.

### `scripts/agm-run.sh`

```
scripts/agm-run.sh one   --tool opencode|codex|copilot --model M --worktree DIR --title TEXT
                         [--task ID] [--plan PATH] [--batch B] (--prompt TEXT | --prompt-file F) [-- TOOL-ARGS…]
scripts/agm-run.sh tasks --worktree DIR --plan PATH [--batch B] [--prefix "feat(x)"] [--no-test-growth "0 14"]
                         [--gates "CMD"] "N:MODEL[,MODEL…]" …
scripts/agm-run.sh retake RUN_ID [--models "MODEL[,MODEL…]"] [--note TEXT]
```

- `MODEL` is `codex` (default model `gpt-6.2-sol`, override `AGM_RUN_CODEX_MODEL`), `codex:<model>`,
  `copilot:<model>`, or an OpenCode `provider/model` (`--standalone` added for `openai/*`, as today).
- Tool commands (unchanged from the ad hoc runner): `codex exec --dangerously-bypass-approvals-and-sandbox -m M -C DIR
  PROMPT`, `opencode run [--standalone] --model M PROMPT` in DIR, `copilot -p PROMPT --model M TOOL-ARGS…` in DIR;
  each with `</dev/null`, `timeout ${AGM_RUN_TIMEOUT:-3000}`, output to the run log, and `AGM_RUN_ID=run:<id>` in
  the worker's environment only (the script itself never exports it).
- `one` = start → launch → `finish` by exit code (`done` on 0, else `failed --reason exit|timeout`). Used for
  Copilot reviews and merges, which report their own verdict with `agm send parent --type PASS|FAIL`.
- `tasks` = the ad hoc loop, plus agm calls: `agm run check --batch` before each worker (stop when `cancelled`);
  `agm run start` per model attempt; after the worker, `agm run show <id> --json` → if `"asked": true` the run is
  finished `failed --reason question` and the task stops (no point trying the next model without the answer);
  otherwise the gates decide `done` (commit, tests before/after) or `failed` (`no_changes`, `no_tests`, `gates`
  with the gate log tail). When the last model fails, `finish --stop` puts one BLOCKED item in the user's inbox and
  the script exits 1. A trap finishes a still-running run as `abandoned --reason cancelled` on exit or Ctrl+C.
- `retake` = `agm run start --retake-of RUN_ID [--note …]` for each model in `--models` (default: the old run's
  tool/model), same gates as `tasks` when the old run had a plan task, `one` semantics otherwise.
- The prompt the script gives every worker ends with:

  ```
  You run headless as $AGM_RUN_ID; nobody reads your terminal. When you finish, run:
    agm send parent --type REPORT "<1-2 lines: files changed, tests added>"
  If you cannot continue without a decision, run:
    agm send user --type QUESTION "<question>"
  and stop. Use no other agm command.
  ```

- Test hooks: `AGM_BIN` (agm binary, default `agm`), `AGM_RUN_TOOL_OVERRIDE` (a program run instead of the tool,
  given the prompt as `$1`), `AGM_RUN_SKIP_HEALTH=1`, `--gates "CMD"`.
- `STATUS.txt` stays (it is what the orchestrator tails), each line now also carries the run id.

## CLI and MCP surface

```
agm run start  --tool T --worktree DIR (--prompt TEXT | --prompt-file F) [--model M] [--task ID] [--title TEXT]
               [--plan PATH] [--batch B] [--log PATH] [--retake-of N [--note TEXT]]
               → prints the id (JSON: {"id": 12, "run": "run:12"}); records ASSIGN  parent → run:12
agm run finish N --status done|failed|abandoned [--reason R] [--exit CODE] [--commit SHA] [--tests B:A]
               [--detail TEXT | --detail-file F] [--stop]
               → records the outcome message; --stop also opens one BLOCKED inbox item
agm run ls     [--all] [--batch B] [--task ID] [--limit N]      (default: running + finished in the last 24h)
agm run show N [--json]       → fields, full prompt, messages, retake chain, re-dispatch hint; JSON adds "asked"
agm run prompt N [--note TEXT] → the raw prompt (plus the note), for piping into a tool by hand
agm run cancel --batch B      → the batch stops before its next worker (the running worker is not touched)
agm run check  --batch B      → prints `active` or `cancelled`
agm messages prune --older-than <N>d|<N>h [--dry-run]
agm send <TO> --type ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL …   (Vietnamese codes still accepted)
```

- `--retake-of N` copies tool, model, worktree, plan, task, title and prompt from run N unless given; `--note`
  appends `\n\nUser note (retake of run:N): <note>` to the prompt. The new run's `retake_of = N`.
- `finish` only moves a `running` run; a second finish is an error (`run:12 is already done`).
- `ls` marks a run `running (stale?)` when it has been running for more than 2 hours (no process tracking).
- Human output of `ls`/`show` comes from `runs::ls_text` / `runs::show_text` in the library, reused by the TUI
  command `run [<id>]`.
- MCP: no new tool. `agm_send` keeps its English enum, gains the run routing through `actions::send`, and its
  description says `to="parent"` works inside a headless run. Vietnamese codes stay accepted by `agm_send` for old
  clients.

## Message flow per tool

| Step | Who | Message (from → to, kind) | Delivery |
|---|---|---|---|
| Run starts | `agm run start` (script) | parent → `run:N`, ASSIGN, `"<title> · <tool>/<model> · prompt: agm run show N"` | recorded |
| Worker reports | worker (`agm send parent`, CLI or MCP) | `run:N` → parent, REPORT (PASS/FAIL for reviewers) | recorded |
| Worker needs a decision | worker (`agm send user`) | `run:N` → user, QUESTION or BLOCKED | inbox |
| Committed | `agm run finish --status done` | `agm-run` → parent, REPORT, `"run:N Task 3 committed 3f2a9c1 · tests 412→418 · codex/gpt-6.2-sol"` | recorded |
| Failed | `agm run finish --status failed` | `agm-run` → parent, ERROR, `"run:N Task 3 failed (gates): <last 15 lines, ≤ 1200 chars>"` | recorded |
| Abandoned | trap / user | `agm-run` → parent, ERROR, `"run:N abandoned (cancelled)"` | recorded |
| Task out of models | `agm run finish --stop` | `agm-run` → user, BLOCKED, `"STOP: Task 3 - all models failed (last run:N, gates). Retake: scripts/agm-run.sh retake N"` | inbox |

- OpenCode (`opencode run`): CLI `agm send` from its shell tool, or MCP `agm_send` if the global `agm` MCP server is
  mounted (it inherits `AGM_RUN_ID`; if a client ever strips the environment, the MCP send would be attributed to the
  orchestrator's terminal, which is why the prompt says "run" the command, see open risks).
- Codex (`codex exec`): CLI `agm send` (no MCP in headless codex).
- Copilot (`copilot -p … --allow-tool …`): CLI `agm send`; the script's `--allow-tool` list for reviews must include
  the shell so it can run `agm send` (documented in the script's usage).
- The runner's outcome (`agm-run`, from `agm run finish`) is the authoritative one; workers' self-reports are shown
  but never change a run's status (a free model once claimed PASS with failing `cargo fmt`).

### Example timeline (`tasks`, Task 3 with two models)

```
10:02:11  t1q → run:41      ASSIGN    Task 3: Schema v9 · codex/gpt-6.2-sol · prompt: agm run show 41
10:31:40  run:41 → t1q      REPORT    store/runs.rs + schema_v9.sql, 6 tests
10:33:05  agm-run → t1q     ERROR     run:41 Task 3 failed (gates): error: unused import `params` …
10:33:07  t1q → run:42      ASSIGN    Task 3: Schema v9 · opencode/deepseek-v4-pro · prompt: agm run show 42
10:58:12  agm-run → t1q     REPORT    run:42 Task 3 committed 3f2a9c1 · tests 412→418
11:20:30  run:43 → user     QUESTION  Keep `kind_from_english` as a deprecated alias or remove it?   (inbox #88)
11:20:41  agm-run → t1q     ERROR     run:43 Task 4 failed (question)
```

The user answers by re-dispatching: `scripts/agm-run.sh retake 43 --note "remove it"`, then `agm done 88`.

## Inbox policy

Only items that need the user enter the inbox:

- a run's QUESTION or BLOCKED addressed to `user`;
- the runner's STOP (`finish --stop`, kind BLOCKED), one per stopped task.

Never: ASSIGN, worker REPORT/PASS/FAIL, outcome REPORT/ERROR. They stay in Messages and in `agm run show`. This keeps
the CEO rule "the inbox only holds user decisions" (CEO dismisses processed reports) true without any `agm done`
bookkeeping for runs.

## English message kinds

- Canonical stored kinds: `ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL` (`actions::KINDS`).
- `actions::LEGACY_KINDS` pairs each with its Vietnamese code; `canonical_kind(input)` accepts English (any ASCII
  case) and Vietnamese (exact or upper-cased), trimmed, and returns the canonical name. `kind_aliases(canonical)`
  returns both spellings for SQL `IN (…)` filters. `KINDS_EN` and `kind_from_english` are removed (callers move to
  `canonical_kind`).
- Readers are tolerant: every match on a stored kind goes through `canonical_kind` (engine, done filter, history
  filter, display, TUI), and the engine's SQL uses `kind IN ('FAIL', 'CHƯA ĐẠT')`. This keeps a run safe while an old
  0.8.x daemon still writes Vietnamese rows into a v9 database (an old binary opens a newer schema without
  complaint).
- Writers are English: `actions::send` stores `canonical_kind(kind)` (this also fixes `agm send --type REPORT`),
  engine/policy/rotation/briefs/skills use the English names, the forwarded body reads `[REPORT] [ID x] từ t1: …`.
- Migration (v9), built from `LEGACY_KINDS` (one source of truth):

  ```sql
  UPDATE messages SET kind = CASE kind WHEN 'GIAO' THEN 'ASSIGN' … WHEN 'CHƯA ĐẠT' THEN 'FAIL' END
   WHERE kind IN ('GIAO', 'BÁO CÁO', 'LỖI', 'HỎI', 'CHẶN', 'ĐẠT', 'CHƯA ĐẠT');
  UPDATE inbox SET text = '[' || <english> || ']' || substr(text, instr(text, ']') + 1)
   WHERE source = 'message' AND kind = <vietnamese> AND text LIKE '[' || <vietnamese> || ']%';
  UPDATE inbox SET kind = <english> WHERE source = 'message' AND kind = <vietnamese>;
  ```

  The FTS triggers update `messages_fts`. Stored codes are byte-identical to the Rust constants (0.8.x only stored
  exact matches), so plain `=` comparisons are enough. Inbox rows from other sources (`request` with verbs such as
  `kill`) are untouched.
- Docs: `AGENTS-TUTORIAL.md`, `HERDR-CORE-BOT.md`, `BOT-CEO.md`, `README.md`, `README_vi.md`,
  `docs/AGM-0.4.0-GUIDE.md` (agm_send table), the two built-in skills. `AGM-UPGRADE-SPEC.md` and `docs/reviews/*`
  are historical and stay. A test guards that the operational docs no longer teach `--type` with a Vietnamese code.

## Old messages

### Hiding (TUI)

- `providers.toml`: `[tui] messages_max_age_h = 72` (`0` = never hide). New `Config.tui: TuiCfg` (serde default).
  Note: older agm binaries reject an unknown `[tui]` table (`deny_unknown_fields`); documented in the changelog.
- Snapshot gains `messages_window: MessagesWindow { cutoff_ms: Option<i64>, max_age_h: u64, older: u64,
  newest_ms: Option<i64> }` (`older` = `COUNT(*)` of messages before the cutoff, `newest_ms` = newest message
  overall). The 50 loaded messages are filtered at render time, so the toggle needs no reload.
- Full screen: `GlobalState.show_old_messages` (session only, starts `false`); key `a` with the Messages panel
  focused (Overview or Messages tab) toggles it (no command starts with `a`); app-only command `msgs [all|recent]`
  (`msgs` alone toggles). Notice line, muted, first line of the panel:

  ```
  ╭ Messages ───────────────────────────────────────────────────────────────╮
  │ no messages in 72h (last 5d ago) · 37 hidden · a: show all                │
  ╰──────────────────────────────────────────────────────────────────────────╯

  ╭ Messages ───────────────────────────────────────────────────────────────╮
  │ agm-run → claude-main REPORT 4m  run:42 Task 3 committed 3f2a9c1 · …      │
  │ run:42 → claude-main REPORT 6m  store/runs.rs + schema_v9.sql, 6 tests    │
  │ 37 older than 72h hidden · a: show all                                    │
  ╰──────────────────────────────────────────────────────────────────────────╯

  ╭ Messages (all) ─────────────────────────────────────────────────────────╮
  │ showing all messages · a: last 72h only                                   │
  ```

  With recent messages the notice is the last line, otherwise the first. `AGM_ASCII=1` uses ` - ` for ` · `.
- `--plain`: RECENT MESSAGES shows the newest 5 inside the window; when none, `(no messages in 72h · last 5d ago ·
  37 hidden)`. No toggle in `--plain` (the old rows are one `agm log --grep` away).

### Runs in the TUI

The Workflows section (shared renderer, so full screen and `--plain`) lists headless runs under the engine rows:
running runs, then runs finished in the last 24 hours, at most 10.

```
╭ Workflows (1 flow · 3 runs) ─────────────────────────────────────────────╮
│ task          tier      att state           terminal              age     │
│ login-7       mid         2 reviewing       wf-login-7-r1          12m    │
│ RUNS                                                                      │
│ run:43 #4     codex       - running         gpt-6.2-sol             3m    │
│ run:42 #3     opencode    - done 3f2a9c1    deepseek-v4-pro        25m    │
│ run:41 #3     codex       - failed gates    gpt-6.2-sol            57m    │
╰───────────────────────────────────────────────────────────────────────────╯
```

TUI command `run [<id>]` (shared dispatcher, so `--plain` too) shows `agm run ls` or `agm run show <id>` text in the
Output panel. No new tab, no row selection.

### Pruning (CLI)

`agm messages prune --older-than <N>d|<N>h [--dry-run]`, minimum 24h:

- **User only:** `require_human` (TTY, calling terminal not an agent, no `AGM_RUN_ID`) and one typed `y/N`
  confirmation showing the counts; `--yes` does not exist. `--dry-run` prints the counts and is allowed for agents
  (read-only), not for runs (allowlist).
- In one `BEGIN IMMEDIATE` transaction, with `cutoff = now - age`:
  - delete messages with `ts_ms < cutoff`, **except** messages of a `running` headless run and messages whose
    `task` is the `task_id` of a non-final workflow run (the engine re-reads verdict messages by id);
  - delete inbox items resolved before the cutoff; **open items are always kept**, whatever their age;
  - delete headless runs finished before the cutoff (`status <> 'running'`).
- `actions` (audit log) is untouched. The FTS delete trigger keeps `messages_fts` in sync; after commit,
  `INSERT INTO messages_fts(messages_fts) VALUES ('optimize')`.
- Logged as action `messages_prune` with the counts. Output: `Pruned 1234 messages, 56 resolved inbox items, 12 runs
  older than 30d (kept 3 messages of active runs/workflows; 4 open inbox items untouched).`
- Not folded into `agm cleanup`, which is about handed-off terminals and takes terminal targets.

## Calls made by the author

1. Run identity = new `headless_runs` table + party `run:<id>` + env `AGM_RUN_ID`; no reuse of `terminals` or
   `task_runs`; `messages.run_id` added, `MessageRow` unchanged.
2. Any non-empty `AGM_RUN_ID` makes a run caller (even if invalid); run callers get a command allowlist, `Agent`
   classification, no kill/interrupt at all, MCP role `worker`.
3. Messages from or to runs are recorded only, never typed into a terminal.
4. `parent` is a destination alias inside a run; outside a run it is an error.
5. agm records, the script launches; no `agm run exec`, no kill of a running worker; `run cancel` is cooperative
   (batch stops before its next worker).
6. One bash script `scripts/agm-run.sh` (`one`, `tasks`, `retake`), no PowerShell twin; tool command lines kept as in
   the ad hoc runner.
7. The runner's outcome (`agm-run`) is authoritative; worker self-reports never change run status.
8. Inbox: only run QUESTION/BLOCKED to `user` and the STOP item. Everything else is Messages-only.
9. A run that asked a question is finished `failed (question)` and its task stops; the answer travels as a retake
   note.
10. `agm reply` refuses run items with a retake hint; `agm done` works.
11. English is canonical in the DB; Vietnamese accepted as input everywhere and tolerated on read; the message body
    keeps `từ`.
12. Migration rewrites `messages.kind`, `inbox.kind` and the `[KIND]` prefix of message inbox texts.
13. `KINDS_EN` / `kind_from_english` removed in favour of `KINDS` + `LEGACY_KINDS` + `canonical_kind`.
14. TUI hides by age (`[tui].messages_max_age_h`, default 72h, 0 = off) with a notice; toggle `a` / `msgs`
    (session only); `--plain` filters without a toggle.
15. Prune is CLI-only, user-only, confirmed, minimum 24h, keeps open inbox items and messages active runs/workflows
    still need, also prunes old resolved inbox items and finished runs, leaves `actions` alone.
16. Runs show in the Workflows section and via the `run` TUI command; no new tab.
17. A run running for more than 2h is labelled `stale?` in listings; no pid tracking.
18. This plan is executed with the existing ad hoc runner (the installed 0.8.x `agm` cannot attribute runs yet);
    `scripts/agm-run.sh` is used from 0.9.0 on.
19. Test helpers that spawn the `agm` binary remove `AGM_RUN_ID` from the child environment, because the workers
    that run the tests are themselves headless runs from 0.9.0 on.

## Open questions

None changes what gets built. Open risk, checked in the release task's manual run: whether OpenCode passes its
environment to the MCP servers it launches. If it does not, an MCP `agm_send` from an OpenCode run is attributed to
the orchestrator's terminal; the prompt therefore tells workers to run the CLI command, and the fix would be an
`environment` entry in the global `opencode.json`.

## Testing

- Pure: `canonical_kind` (both spellings, case, whitespace, unknown), `kind_aliases`, `parse_run_party` /
  `parse_run_env`, outcome text and tail, `parse_age`, `MessagesWindow` notice text (ASCII and Unicode).
- Store: v8 → v9 migration of a database with Vietnamese messages and inbox rows (kinds, inbox prefix, FTS
  `integrity-check`, idempotent re-run), run CRUD and the `running`-only finish, prune keep/delete rules.
- Behaviour: engine advances on English and Vietnamese worker kinds; `actions::send` routing (from/to runs, parent,
  inbox policy, finished run refused); `reply` refused for run items; `authorize` refuses run callers.
- CLI (spawned binary, temp `AGM_HOME`): `agm send --type REPORT` works; `AGM_RUN_ID` allowlist (send ok; kill,
  spawn, run finish, messages prune refused); `agm run start/finish/ls/show/prompt/cancel/check`; prune needs a TTY
  user.
- MCP: run caller sees only the worker tools; `agm_send` from a run is recorded with `run_id`.
- TUI: Messages notice and toggle (TestBackend), `msgs` command, Workflows run rows (full screen and `--plain`).
- Script: `bash -n` and content checks everywhere; end-to-end with a stub tool on Unix (done path, STOP path,
  question path).
- Manual (Windows, herdr, after the 0.9.0 build): one `scripts/agm-run.sh tasks` batch with an OpenCode and a codex
  model; the TUI shows ASSIGN/REPORT rows and the runs; `agm run show` prints the prompt; `run cancel` stops the
  batch; `agm messages prune --older-than 30d --dry-run` then for real.
