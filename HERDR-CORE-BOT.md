# Background bots with herdr-core, message rules and GitNexus synchronization

Companion to `AGENTS-TUTORIAL.md` (sections 3.2, 3.3, 3.6, 4.2, 4.3). Project-specific rules take precedence in a conflict.

Scope: (1) commands/configuration for event-driven herdr-core bots and agent startup instructions; (2) message retention and cleanup; (3) GitNexus synchronization when worktrees live inside the project under `.wt/`.

> **Confidence:** the `hc` commands below come from public herdr-core documentation. **[CHECK]** marks inferences or undocumented behavior that must be tested on a real machine (`hc <command> --help`) before unattended use. **[VERIFIED 2026-11-17]** marks actual tests with hc 0.1.21 on Windows 11 (see `AGENTS-TUTORIAL.md` section 4.2.1).

---

## Part 1. Event-driven bots with herdr-core

### 1.1. What herdr-core provides (verified from documentation)

herdr-core's CLI is `hc`. This guide uses:

| Command | Purpose |
|---|---|
| `hc run [--bg] [--name N] [--cwd D] [--label K=V] [--outlive-parent] <command-or-template> [task]` | Run a program/template. `--bg` returns immediately. Names must be unique among live terminals. **[VERIFIED]** Names accept only 1–32 characters `a-z 0-9 - _` (**no uppercase**). Other flags: `--rm` (remove after exit, once a waiting parent has received the exit code), `--no-parent` (do not assign a parent), `--parent T`, `--no-notify` (do not type child-exit notes into its parent), `--keep`, `--timeout S`. |
| `hc ls [--all] [--label K=V] [--json]` | List live terminals (`--all` includes finished ones). **[VERIFIED]** Returns an object `{"hidden_finished": n, "terminals": [...]}`, not an array; JSON is the default when piped. |
| `hc send [--if idle\|working] [--wait] <terminal> <text>` | Paste text into the destination terminal and press Enter. |
| `hc read <terminal> [--lines N]` | Read screen/history without attaching. |
| `hc wait [<terminal>] [--children any\|all] [--output <string>] [--timeout S]` | Wait for a program/child agent, or until output contains a string. |
| `hc events [--terminal T] [--children-of T] [--label K=V] [--json]` | Stream changes; one JSON event per line when piped. **[VERIFIED]** Line shapes: §1.6. |
| `hc get <terminal>` | Snapshot a terminal's state. |
| `hc attach <terminal>` | Take over a terminal (Ctrl+\ to detach). |
| `hc kill <terminal>` | Terminate a program. |
| `hc rm <terminal>` | Remove a finished terminal. **[VERIFIED]** Present in `hc --help`. |
| `hc server start\|stop\|status\|restart` | Control core. **[VERIFIED]** `status` returns `live`, `finished`, `uptime_ms`, `version`. |
| `hc templates` | List templates. |
| `hc --skill` | Print agent instructions (dispatch, wait, report, cleanup). |
| `hc machine add <ssh-host>` / `hc run --on <machine>` | Run remotely over SSH. |

Behavior to remember:

1. **Children terminate with their parent** unless `--outlive-parent` is used. **[VERIFIED]** `hc run` inside a terminal automatically assigns that terminal as `parent`; `hc get` shows `die_with_parent: true` by default.
2. **Programs report their own status** through OSC 7501; core does not infer it from screen content or identify agent vendors. Programs that do not report have no status. Documented states: `idle`, `working`, `done`, `blocked`, `error`.
3. Agents in core keep running after a window closes, but **stop when the machine reboots or core stops**.
4. Configuration: `~/.config/herdr-core/config.toml`; templates: `~/.config/herdr-core/templates/`.

**Verified [VERIFIED 2026-11-17]:** `hc server start` exists; Claude Code **reports status** (`reported: true`, `status: {app: "claude-code", state: "working", msg: ...}`); ordinary programs (`ping`, `pwsh`) do not (`reported: false`, `status: null`); `hc templates` was initially empty.

**Verified [VERIFIED 2026-11-18]:** meanings of `--rm` and `--no-parent` (table above); `created` and `finished` event JSON (§1.6); `hc wait --output` is for **programs**, not agents, according to `hc wait --help`.

**Not yet verified [CHECK]:** whether the first `hc` call starts core automatically (core was already running during testing); status-event `data` shape (not captured because the test program did not report status); Codex/OpenCode OSC 7501 reporting.

### 1.2. What counts as a bot event

herdr-core **does not have its own scheduler or webhook system** according to the documentation consulted. The two main event paths are task arrival and terminal changes; supporting triggers fit around them:

| Event source | Detection | Bot action |
|---|---|---|
| **New task file** in `.agents/inbox/` (from the user, Architect or Codex) | Directory polling (or `inotifywait`) | Create a worktree and start a worker template |
| **Terminal status change** (`done`, `blocked`, `error`) | `hc events --json` | Notify `codex-mgr` through `hc send` |
| **Branch integrated** | Git `post-merge` hook calls a script | Refresh GitNexus (part 3), clean worktrees |
| **Scheduled** | `cron` or `systemd timer` | Cleanup (section 2.4) |
| **External issue/webhook** | Separate script writes to `.agents/inbox/` | Same as the first row (outside this guide's scope) |

All task sources therefore converge on **placing a task file in `.agents/inbox/<ID>.md`**.

### 1.3. Per-project configuration: .agents/bot.env

```bash
# .agents/bot.env (commit to git; no secrets)
PROJECT_DIR=/path/to/project
BASE_BRANCH=main
WT_DIR=.wt                  # worktrees inside the project
MAX_WORKERS=3               # maximum concurrent workers; do not exceed the cloud plan's concurrency limit
MANAGER=codex-mgr           # Codex manager terminal name
RUNTIME_DIR=.agents/.runtime
RUNTIME_TTL_DAYS=7          # remove temporary files older than this (empirical threshold)
GITNEXUS_SYNC=none          # none | main | worktree (part 3)
```

Add to the project's `.gitignore`:

```text
.wt/
.agents/.runtime/
```

### 1.4. Agent templates (startup instructions and bot connection)

A template is **one `.md` file** in `~/.config/herdr-core/templates/`. Its filename is its template name. The header (between `---` lines) contains `key: value` fields (not full YAML; do not quote values). The body contains startup instructions; core appends the task after a blank line. Available fields: `command` (required), `description`, `ready` (`quiet` if the agent does not report OSC 7501), `submit`, `stop`, `paste_gap_ms`.

**`worker.md`** (OpenCode worker):

```text
---
description: Worker. Complete exactly one task in one worktree.
command: opencode
ready: quiet
---
You are a worker. Follow this order:
1. Run `hc --skill` once to learn reporting and cleanup.
2. Read root AGENTS.md, then `.agents/tasks/<ID>.md` (ID is in the task below).
3. Load/use only the skills in the task file's `skills:` field (at most 2). Do not add others.
4. Edit only the allowed task scope. Do not spawn other agents.
5. For each small step, append to `.agents/log/<ID>.md`, then commit (message starts with `<ID>:`).
6. Outgoing messages must be one to three lines and point to a file; do not paste long content.
7. When done or blocked, send exactly one message to the manager using the task's `hc send` command, then stop.
```

**`auditor.md`** (Audit, checks only):

```text
---
description: Audit. Run test/build/lint and compare the log with git diff. Do not edit code.
command: opencode
ready: quiet
---
You are Audit. Do not edit source code. Use at most 1 skill listed in the task file, if any.
Run the task's checks, `git status`, `git diff --stat`, and compare "Files changed" in the log with the actual diff.
Write one result entry to `.agents/log/<ID>.md`, then report ĐẠT HẾT (ALL PASS) or CHƯA ĐẠT (FAIL) to the manager with `hc send`.
```

**`researcher.md`** (Search, read-only). Since 2026-11-18 this role uses **Google models through Antigravity CLI `agy`** (see `AGENTS-TUTORIAL.md` section 2.2):

```text
---
description: Search/research. Read-only. Cite a source URL for every conclusion.
command: agy --model gemini-4-argon-medium --mode plan --sandbox
ready: quiet
---
You are a Search agent. Do not modify or create files. Use search_web for information outside the repository.
Return a list: conclusion — source URL (or repository file:line). Quote numbers, versions and prices verbatim from sources.
Mark uncertainty as "unverified"; do not guess. When finished, send exactly one message to the manager with `hc send`, then stop.
```

- Repository-only searches can still use OpenCode `explore` with an inexpensive model; external research uses `agy`.
- **[VERIFIED 2026-11-18]** `agy --mode plan --sandbox --print-timeout 150s --output-format json -p "…"` runs unattended
  (returns `{"status":"SUCCESS","response":…}`), so the bot can invoke it once rather than opening an interactive terminal.
  **[CHECK]** interactive `agy` OSC 7501 reporting (keep `ready: quiet` if absent); whether `agy` can call `hc send`.
- `agy` **does not** read `.opencode/agent/*.md`: run it in a temporary directory outside the repository, not a worktree containing unmerged code.
- Gemini research has reported a wrong version despite a source URL (2026-11-18); Codex/Architect must verify it before use.

Notes:

0. Create `worker-fast.md`, `worker-mid.md`, `worker-strong.md` (same body as `worker.md`; different `command` to choose OpenCode agent/model tier; see `AGENTS-TUTORIAL.md` section 2.1 for providers).
1. Select OpenCode models by adding options to `command` (e.g. `command: opencode <model-options>`) or using agents in `.opencode/agents/`. **[CHECK]** exact flags with `opencode --help`. MATHY-AI currently defines agents in singular `.opencode/agent/` and runs `opencode run --agent mathy-<profile> --model openai/…` on OpenCode **v2** (npm `@opencode/cli`, v2.3.2 verified 2026-11-18; v2 has no `--dir`, so `cd` into the worktree). Match the installed version's directories and flags.
2. For Claude Code or Codex as a Strong-tier worker, create a separate template (`worker-strong.md`) with `command: codex` or `command: claude`. Core only requires `command` to name an installed interactive agent command.
3. Use `ready: quiet` if the agent does not report OSC 7501: core waits for output to settle rather than a status signal.
4. Agents in core should read `hc --skill` to learn dispatch/reporting (already step 1 in the worker template).

### 1.5. Dispatch script: .agents/bot/dispatch.sh

```bash
#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../bot.env"
cd "$PROJECT_DIR"

ID="$1"; TPL="${2:-worker}"
# Terminal name w-<ID>: hc accepts 1-32 characters a-z 0-9 - _, no uppercase [VERIFIED]
[[ "$ID" =~ ^[a-z0-9][a-z0-9_-]{0,29}$ ]] || { echo "Invalid ID '$ID': a-z 0-9 - _ only, at most 30 characters" >&2; exit 4; }
TASK=".agents/tasks/$ID.md"
[ -f "$TASK" ] || { echo "Missing $TASK" >&2; exit 1; }

# Model tier (task file's `tier:` field) -> template
# Keep existing tier values for compatibility: Fast / Medium / Strong.
tier=$(sed -n 's/^tier:[[:space:]]*//p' "$TASK" | head -1)
case "$tier" in
  nhanh)       TPL=worker-fast ;;
  vừa|vua)     TPL=worker-mid ;;
  mạnh|manh)   TPL=worker-strong ;;
esac

# Worker skill limit: at most 2 (task file's `skills:` field)
skills=$(sed -n 's/^skills:[[:space:]]*//p' "$TASK" | head -1)
n=$(printf '%s' "$skills" | tr ',' '\n' | sed '/^[[:space:]]*$/d' | wc -l)
[ "$n" -le 2 ] || { echo "Workers allow at most 2 skills; found $n" >&2; exit 3; }

# Worker count [VERIFIED: hc ls returns {hidden_finished, terminals:[...]}; count .terminals]
live=$(hc ls --json --label role=worker | jq '.terminals | length')
[ "$live" -lt "$MAX_WORKERS" ] || { echo "At the $MAX_WORKERS worker limit; queued"; exit 2; }

WT="$WT_DIR/$ID"
git worktree add "$WT" -b "feat/$ID" "$BASE_BRANCH"

if [ "$GITNEXUS_SYNC" = worktree ]; then
  ( cd "$WT" && flock /tmp/gitnexus.lock gitnexus analyze )   # one analysis at a time
fi

hc run --bg --name "w-$ID" --cwd "$PROJECT_DIR/$WT" \
  --label role=worker --label task="$ID" --outlive-parent \
  "$TPL" "Task: $ID. Skills: ${skills:-none}. When done or blocked, run: hc send $MANAGER \"[BÁO CÁO] $ID done, see .agents/log/$ID.md\""
```

Design notes:

1. `--outlive-parent` keeps workers alive through bot restarts.
2. `--label` enables filtering `hc ls` and `hc events` by role.
3. The task includes the reporting `hc send` command, following herdr-core's documented agent-reporting pattern.
4. Workers do not merge or release (section 6 of the main guide).

### 1.6. Watch script: .agents/bot/watch.sh

```bash
#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../bot.env"
cd "$PROJECT_DIR"; mkdir -p "$RUNTIME_DIR" .agents/inbox .agents/inbox/done

# Part A: new task files -> dispatch (check every 10 seconds)
( while true; do
    for f in .agents/inbox/*.md; do
      [ -e "$f" ] || continue
      id=$(basename "$f" .md)
      mv "$f" ".agents/tasks/$id.md"
      .agents/bot/dispatch.sh "$id" worker || echo "$(date -Is) dispatch $id failed/queued" >> "$RUNTIME_DIR/bot.log"
    done
    sleep 10
  done ) &

# Part B: terminal state changes -> notify manager
# [VERIFIED] First line: snapshot {"channel":..,"seq":..,"terminals":[..]} (no .params.type -> skip);
# subsequent lines: {"jsonrpc":"2.0","method":"event","params":{"type":..,"terminal":"t12","seq":..,"data":{..}}}
hc events --json --label role=worker | while read -r line; do
  echo "$line" >> "$RUNTIME_DIR/events.jsonl"          # temporary; cleaned up in part 2
  type=$(jq -r '.params.type // empty' <<<"$line")
  term=$(jq -r '.params.terminal // empty' <<<"$line")
  case "$type" in
    finished)   # [VERIFIED] data: {exit_code, finished_ms, reason: "exited"|"killed", signal}
      code=$(jq -r '.params.data.exit_code' <<<"$line")
      [ "$code" = 0 ] && msg="[BÁO CÁO] $term exited (exit 0)" \
                      || msg="[CHẶN] $term failed (exit $code). See: hc read $term --lines 50"
      hc send --if idle "$MANAGER" "$msg" ;;
    status)     # [CHECK] data shape; hc get returns status = {app, state, msg}, so try both forms
      st=$(jq -r '.params.data.status.state // .params.data.state // .params.data.status // empty' <<<"$line")
      case "$st" in
        blocked|error) hc send --if idle "$MANAGER" "[CHẶN] $term $st. See: hc read $term --lines 50" ;;
        done)          hc send --if idle "$MANAGER" "[BÁO CÁO] $term done" ;;
      esac ;;
  esac
done
```

Note: if the bot (or `codex-mgr`) is a worker's **parent**, `hc` already types `<hc>tN … exited …</hc>` into the parent on worker exit. Start workers with `--no-notify` to avoid duplicate notifications, or omit the `finished` branch above.

**Fallback when an agent does not report OSC 7501:** use an output marker. Instruct the worker to print `[[DONE <ID>]]`, then have the bot run `hc wait w-<ID> --output "[[DONE <ID>]]" --timeout 3600`. `--output` finishes when output printed **after waiting begins** contains the marker; blocked/error/exit can also end the wait. **Warning [CHECK]:** `hc wait --help` describes `--output` as "for programs, not agents". Test with an actual OpenCode worker before relying on it. Otherwise the safer fallback is to have the worker **exit** when done and handle `finished` (verified), or use automatic parent notifications.

### 1.7. Running the bot continuously

Core stops on reboot, so a startup service is needed. Example user `systemd` unit:

```ini
# ~/.config/systemd/user/herdr-bot.service
[Unit]
Description=Project herdr-core bot

[Service]
ExecStart=/path/to/project/.agents/bot/watch.sh
Restart=always
RestartSec=5

[Install]
WantedBy=default.target
```

Enable with `systemctl --user enable --now herdr-bot`. Core starts with `hc server start` **[VERIFIED: command exists]**; add `ExecStartPre=hc server start` to ensure core starts before the bot. **[CHECK]** automatic core startup on the first `hc` call.

**Prerequisites:** these scripts require `bash`, `jq`, `git`, `flock`. The 2026-11-18 test machine (Windows 11, Git Bash) **lacked `jq`**: install using `winget install jqlang.jq`, or port JSON parsing to PowerShell `ConvertFrom-Json`. The `watch.sh` event logic was tested in PowerShell on real events and returned correct results.

**Windows** (without `systemd`, `flock`, `inotifywait`): port the scripts to PowerShell and use Task Scheduler ("At log on" trigger) to run `hc server start`, then the watcher. Proposed, not tested.

Mandatory safety limits (main guide section 4.2): `MAX_WORKERS`, explicit OpenCode `edit`/`bash` permissions, no writes outside the worktree, and an emergency stop (`systemctl --user stop herdr-bot`, then `hc kill` workers).

### 1.8. Remote control through Moshi

For teams in core, connect to the server with SSH or Moshi, then use `hc ls`, `hc read <terminal> --lines 100`, `hc attach <terminal>` (Ctrl+\ to detach), `hc send <terminal> "..."`. Choose between:

| Arrangement | How | Advantages | Drawbacks |
|---|---|---|---|
| **A. Whole team in core** | Run `codex-mgr`, Architect and Reviewer with `hc run --bg --name ...`; message with `hc send` | One system, no TUI/core split | No TUI interface; herdr-mesh may not work because it wraps `herdr` CLI **[CHECK]** |
| **B. TUI for humans, core for bots** | Humans in TUI; bots in core; handoff through files (`.agents/inbox/`, `.agents/tasks/`, `.agents/log/`) and git | Keeps the TUI | No direct cross-side messages; slower |

Recommendation: try A for bots and workers first; `hc send`/`hc events`/`hc wait` already connect agents without herdr-mesh.

---

## Part 2. Messages: preserve what matters, clean up the rest

Principle: **messages are temporary signals; durable content belongs in git files**. `hc send` pastes directly into the receiving agent's prompt, so each message consumes recipient context (an inference); keep messages short.

### 2.1. Two layers

| Layer | Contents | Storage | Lifecycle |
|---|---|---|---|
| **Durable** | Specifications, decisions, log milestones, check results, reviews, final reports | `.agents/tasks/`, `log/`, `decisions/`, `reviews/`, `reports/` (committed) | Retained with git |
| **Temporary** | `hc send` messages, progress updates, raw events, terminal output | Core terminals, `.agents/.runtime/` (not committed) | TTL cleanup |

### 2.2. Sender rules

1. Every message is **one to three lines**, one task, with a file path instead of long content.
2. `GIAO`, `LỖI`, `CHẶN`, `ĐẠT`, `CHƯA ĐẠT` messages are pointers only; full content must already be in durable files **before sending**. These existing codes mean assign, error, blocked, pass and fail.
3. Do **not** send progress-only messages ("working", "finished reading"); state is already available through `hc get` and `hc events`.

### 2.3. Promoting information to durable storage

Before cleaning up a message or output segment, write it to a durable file (log or `decisions/`) and commit if it contains:

1. A decision or rationale.
2. An error (verbatim) and its resolution.
3. Check results with counts.
4. A scope, model or session change.

The recipient performs promotion (workers in `log/`, Codex in `decisions/`), following the one-writer-per-file rule.

### 2.4. Cleanup: .agents/bot/cleanup.sh

Run periodically (daily `cron`) and after branch integrations.

```bash
#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../bot.env"
cd "$PROJECT_DIR"

# 1) Old temporary files (runtime directory only; never committed files)
find "$RUNTIME_DIR" -type f -mtime +"$RUNTIME_TTL_DAYS" -delete

# 2) Integrated, clean worktrees -> remove
git worktree list --porcelain | awk '/^worktree /{print $2}' | grep "/$WT_DIR/" | while read -r wt; do
  br=$(git -C "$wt" rev-parse --abbrev-ref HEAD)
  git merge-base --is-ancestor "$br" "$BASE_BRANCH" || continue        # not integrated: keep
  [ -z "$(git -C "$wt" status --porcelain)" ] || continue              # uncommitted changes: keep
  [ "$GITNEXUS_SYNC" = worktree ] && ( cd "$wt" && gitnexus clean ) || true
  git worktree remove "$wt"
  git branch -d "$br"                                                  # -d refuses unmerged branches
done
git worktree prune
```

3. **Finished core terminals:** inspect with `hc ls --all` (`state: "finished"`, `exit_code`, `reason`); remove with `hc rm <terminal>` **[VERIFIED: command exists]**. Example: `hc ls --all --json | jq -r '.terminals[] | select(.state=="finished") | .address' | xargs -r -n1 hc rm`. **[CHECK]** meaning of `hc run --rm`. Do not clean terminals still `working` or `blocked`.
4. Cleanup removes only things **already integrated and committed**, or **outside git**. Never delete `.agents/tasks|log|decisions|reviews|reports`.

---

## Part 3. GitNexus synchronization for worktrees in .wt/

### 3.1. Whether synchronization is needed depends on the project

GitNexus indexes working trees. Its main documentation does not explicitly discuss git worktrees; it says omitting `branch` queries the checked-out working tree's index and `--branch` can pin an index to a branch. Choose a per-project synchronization policy through `GITNEXUS_SYNC` in `bot.env`:

| Value | Meaning | When to use |
|---|---|---|
| `none` | No GitNexus for branch workers | Small projects; local changes spanning few modules; low-memory machines |
| `main` | Index only the shared branch; refresh after integration; workers use it **for reference only** | Medium projects; workers need structure but changes are small |
| `worktree` | Separate index per worktree; refresh at creation and after structural changes | Large projects, interconnected modules, refactoring, renames, shared-interface changes; Reviewer needs branch `detect_changes` |

Quick selection:

1. Worker edits **one file/module** without changing shared function signatures → `none` or `main` is enough.
2. **Renames, signature changes, splitting/merging modules** → use `worktree` for that task (a task-file flag can specify `gitnexus: worktree`).
3. Low memory or many workers → prefer `main`, with only one `analyze` at a time (`dispatch.sh` already uses `flock`).

### 3.2. Because .wt/ is inside the project

1. **Add `.wt/` to `.gitignore`**, or the shared branch's `git status` will show worktrees as untracked directories.
2. **The shared-branch index must not scan `.wt/`**, or every function appears multiple times and `impact` results are wrong. **[CHECK]** whether GitNexus respects `.gitignore`; otherwise configure `.wt/` exclusions before running root `analyze`.
3. Do not commit GitNexus's index directory either. **[CHECK]** its actual name after `gitnexus analyze`, then add it to `.gitignore`.
4. Agent search tools (grep, glob) at the project root may descend into `.wt/` and return duplicates; `.gitignore` helps tools that honor it. Instruct root agents not to read `.wt/` otherwise.

### 3.3. When to refresh the index

| Policy | When | Command |
|---|---|---|
| `main` or `worktree` | After integrating a branch into the shared branch (`post-merge` hook) | Root `gitnexus analyze` |
| `worktree` | On worktree creation | `gitnexus analyze` in `.wt/<ID>` (in `dispatch.sh`) |
| `worktree` | After structural changes (add/delete/rename files, change signatures), before using `impact` again | `gitnexus analyze` in that worktree |
| `worktree` | Before worktree removal | `gitnexus clean` in that worktree (in `cleanup.sh`) |

OpenCode has no GitNexus hooks (only MCP and skills), so **the bot or Codex refreshes manually** as above. Log every refresh in `.agents/log/<ID>.md`, following the main guide's section 3.3.

Sample executable git `post-merge` hook (`.git/hooks/post-merge`):

```bash
#!/usr/bin/env bash
source "$(git rev-parse --show-toplevel)/.agents/bot.env"
[ "$GITNEXUS_SYNC" = none ] && exit 0
cd "$PROJECT_DIR" && flock /tmp/gitnexus.lock gitnexus analyze
.agents/bot/cleanup.sh
```

---

## Part 4. Checks before unattended operation

Follow this order and record results in `.agents/decisions/bot-setup.md`:

1. `hc --version`; `hc templates` lists `worker-fast`, `worker-mid`, `worker-strong`, `auditor`, `researcher`; `hc --skill` prints instructions. (2026-11-17: `hc 0.1.21`, templates still empty.)
2. `hc run --bg --name t-test opencode`, then `hc get t-test`: check **status reporting**. If `reported` is false, use `ready: quiet` and the marker fallback (section 1.6).
3. Run `hc events --json | head -5` while a terminal changes state: **record the real JSON shape** and adjust `watch.sh`'s `jq`. (2026-11-18: captured `created` and `finished`, not yet a reporting agent's status event, e.g. Claude Code.)
4. Place `.agents/inbox/test-1.md` (lowercase: names reject uppercase): verify `.wt/test-1`, `feat/test-1`, `w-test-1` are created. Place `TEST-2.md`: `dispatch.sh` must reject it with exit code 4.
5. Verify that a worker can send `hc send codex-mgr` and the message reaches the correct destination.
6. Integrate the test branch, then run `cleanup.sh`: worktree/branch removed; committed `.agents/*` files retained.
7. With `GITNEXUS_SYNC=worktree`, run `gitnexus analyze` inside `.wt/test-1`, verify branch-correct `impact`, and verify the root index has no duplicate worktree content.
8. Stop the bot service and test a machine reboot: verify bot/core startup and what happens to running workers.

## References

- herdr-core (`hc`, templates, agent dispatch, OSC 7501, `--skill`, `hc events`): https://github.com/herdrdev/herdr-core ; https://github.com/herdrdev/herdr-core/blob/master/docs/commands.md ; https://github.com/herdrdev/herdr-core/blob/master/docs/templates.md ; https://github.com/herdrdev/herdr-core/blob/master/schema/README.md ; https://herdr.dev/app
- GitNexus (`analyze`, `clean`, working-tree scope, `--branch`, memory limits, hooks): https://github.com/abhigyanpatwari/GitNexus ; https://unpkg.com/gitnexus@latest/README.md
- git worktree (`git worktree add/remove/prune`): official git documentation, `git help worktree`.
