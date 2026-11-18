# Agent-team working guide (version 3.2: Claude + Codex + OpenCode + Google Gemini + HERDR + herdr-mesh)

This guide applies to coding projects and other work (documents, reports, analysis). Project-specific rules (`CLAUDE.md`, `AGENTS.md`) always take precedence.

> **Update 3.2 (2026-11-18):** Google models take the Search/research role (Gemini through Antigravity CLI `agy`) and the new Media role (2D images, 3D assets and video through APIs) — sections 1 and 2.2. OpenCode v2 installation/upgrades (`@opencode/cli`, automatic updates, Windows background-service pitfalls) and v2 authentication storage — section 2.1. For MATHY-AI, the authoritative operating instructions are in `HARNESSING.md` §5.3 and §5.7.

> **Update 3.1 (2026-11-17, supplemented 2026-11-18):** section 4.2.1 adds results from running `hc` (herdr-core 0.1.21) on Windows 11: commands, JSON shapes, events and naming rules. Section 4.3 and "Not yet verified" were also added. Bot details (templates, scripts, cleanup) are in [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md).

## 0. Model overview

- **Each OpenCode session is a separate developer**, working in its own git worktree, so multiple features can progress without overwriting each other.
- **Mechanical work** (implementing a specification, small fixes, running tests, searching, renaming, updating documentation) goes to OpenCode. A session's model can be changed whenever Codex or Opus requests it.
- The **Architect** (Opus 5.5 Extra or Fable 5.2) decides the approach and risks.
- The **Reviewer** (Opus 5.5 High) reviews the result.
- **Codex** is the technical adviser and **manager of OpenCode sessions**: assigning work, monitoring, unblocking and switching models/sessions.
- **Every agent keeps a log and saves `.md` files on its working branch**, commits them with the code, and verifies changes with git before handoff (section 3.3).
- Agents communicate through **herdr-mesh** (an MCP server wrapping the herdr CLI). Sessions run and are observed through **HERDR TUI** (human-operated) and **herdr-core** (background bots).

### 0.1. Overall architecture

```text
                 HERDR (TUI for humans / core for bots)
                              |
                      HERDR-MESH (MCP)
                              |
              ORCHESTRATOR (Architect + Codex manager)
                              |
          +-------------------+-------------------+
          |                   |                   |
          v                   v                   v
   Research Agent       Developer Agent      Reviewer Agent
   (Search)             (Worker)             (Reviewer)
          |                   |                   |
   fast/research model  coding model (Codex     Opus High
   (e.g. Gemini)        or OpenCode model)     (GPT: second opinion)
          |                   |                   |
          +-------------------+-------------------+
                              |
              GIT WORKSPACE (one worktree + branch per session)
                              |
               TEST / VALIDATION (Audit: test, build, lint)
                              |
               FINAL REPORT (compiled by Codex, section 8)
```

How to read the diagram:

1. **HERDR** runs and displays all sessions; **herdr-mesh** is the sole inter-agent communication channel in this arrangement (section 3.2).
2. The **Orchestrator** combines two roles defined in section 1: Architect (approach, risks, criteria) and Codex (task breakdown, assignment, model changes). The Orchestrator does not perform the main implementation work itself.
3. The **three branches** correspond to the roles in section 1:
   - *Research Agent* = Search role (read-only). Use **Google models** (Gemini) through Antigravity CLI `agy` for web search/research; repository searches can use OpenCode `explore` with an inexpensive model (section 2.2).
   - *Developer Agent* = Worker role. This can be an OpenCode session at any tier, depending on difficulty. For hard tasks, Codex may open an additional Codex CLI session in its own worktree as a Strong-tier worker; the Codex manager still does not edit another worker's code.
   - *Reviewer Agent* = Reviewer role. Opus High by default. When an independent opinion is needed (security/data changes, or two consecutive FAIL reviews), add a parallel GPT review session. The final decision remains with the Opus High Reviewer and Architect.
4. **Git workspace:** all results go through branches/worktrees; no agent writes directly to the shared branch.
5. **Test / Validation** is the Audit gate in section 6. On failure, return to the Developer Agent and forward errors verbatim.
6. **Final report** follows section 8.

## 1. Roles and models

| Level | Role | Suggested model | Tool | Permissions | Work |
|---|---|---|---|---|---|
| 1 | Architect | Opus 5.5 Extra or Fable 5.2 | Claude Code (`/model`) | Read-only | Approach, risks, acceptance criteria; diagnose hard bugs; assess READY before release |
| 2 | Reviewer | Opus 5.5 High | Claude Code | Read-only | Review correctness, scope and conventions; report PASS/FAIL, with Critical/Major/Minor issues, locations and fixes |
| 2 | Technical manager (Codex) | Codex (strongest available model) | Codex CLI | Read, limited write (coordination files only; never workers' code) | Turn the Architect's approach into tasks; assign and supervise OpenCode sessions; advise; switch models/sessions; merge after Audit passes |
| 3 | Worker | Chosen by Codex for the difficulty (section 2) | OpenCode in its own worktree | Edit only the assigned scope | Implement code or content to specification; report changes and self-checks |
| 4 | Search | **Google Gemini** (`gemini-3.8-flash` for speed, `gemini-4-argon` for depth) | Antigravity CLI `agy --mode plan --sandbox`; repository searches: OpenCode `explore` | Read-only | Find code, sources and data; return locations with evidence (URL or file:line) |
| 4 | Media | **Google** (Gemini Image / Nano Banana, Gemini Omni) | API (OpenRouter or Gemini API) through scripts | Write only to a temporary media directory | Generate 2D images, concept images for 3D assets, and video to specification (section 2.2) |
| 4 | Audit | Fast, inexpensive model | OpenCode (separate worktree) | Run commands; do not edit source code | Run test/build/lint or check data, templates and spelling; report ALL PASS/FAIL |

Notes:

1. Specific OpenCode model names are configured by the user in `opencode.json` (`provider/model` format). This guide specifies **tiers** (Fast / Medium / Strong), not fixed names.
2. Define each OpenCode role as an agent in `.opencode/agents/<name>.md`, with its own `model` and permissions (`edit`, `bash`). A model switch then requires changing one line. (MATHY-AI currently uses singular `.opencode/agent/`; follow the directory recognized by the installed OpenCode version.)

### 1.1. Skills by role

Skills explain **how to work**; task files specify **what to do**. Project rules and `tasks/<ID>.md` win in a conflict.

**Mandatory limits when starting a session:**

1. Load only **1 to 3 skills** at session startup.
2. **Workers may load at most 2 skills.**
3. If another skill is needed, **replace** an old one (or start a new session); do not keep accumulating skills.
4. Codex (or the Architect) chooses skills by task type and records them in the `skills:` field of `.agents/tasks/<ID>.md`, e.g. `skills: test-driven-development, verification-before-completion`. The session uses only the listed skills.
5. Do not load "invoke a skill before every action" skills for workers, Audit, Search or bots. They pull design and question-and-answer flows into mechanical tasks and can leave background sessions waiting for human input.

| Role | Skills at startup | Suggestions (choose for the phase) |
|---|---|---|
| Architect | 1 to 3 | `brainstorming` while understanding requirements; `system-design` or `architecture` for design/decisions; switch skills when changing phases |
| Codex manager | 1 to 3 | `writing-plans`, `dispatching-parallel-agents`, `using-git-worktrees`; replace an unused skill with `testing-strategy` or `requesting-code-review` when needed |
| Reviewer | 1 to 2 | `code-review`, `verification-before-completion` |
| Worker | **1 to 2** | See task types below |
| Audit | 0 to 1 | `verification-before-completion` |
| Search | 0 to 1 | GitNexus's "exploring" skill, if used |
| Bot | 0 | Only `hc` is needed |

**Worker skills by task type (at most 2):**

| Task type | Skills |
|---|---|
| New feature with a clear specification | `test-driven-development` + `verification-before-completion` |
| Bug fix | `systematic-debugging` + `verification-before-completion` |
| Fixing a FAIL review | `receiving-code-review` + `verification-before-completion` |
| Simple mechanical work (rename, format, documentation) | 1 skill or none |

**Attaching and enforcing skills:**

1. Keep shared skills in the repository (one source). OpenCode reads `.opencode/skills`, `.claude/skills`, `.agents/skills`. **[CHECK]** Codex's skill path.
2. Limit each role with an allowlist in its startup instructions (template body) and the `skills:` field. If the tool supports per-agent skill permissions, use those too. **[CHECK]** with OpenCode.
3. The dispatch script rejects tasks listing more than 2 worker skills (see `HERDR-CORE-BOT.md`, section 1.5).
4. Validate by running the same sample task with and without skills; keep skills that reduce FAIL reviews or revision rounds. The 1–3 and at-most-2 limits are empirical and need tuning against actual results.

## 2. OpenCode worker model tiers and switching

| Tier | When to use | Examples |
|---|---|---|
| Fast | Repetitive, clear, low-risk tasks | Search, test/lint, rename, format, documentation updates |
| Medium | Ordinary coding with a clear specification | Add an endpoint, write tests, local refactoring |
| Strong | Hard work in a narrow scope, or a session that failed at a lower tier | Complex logic bugs, multi-file changes, performance optimization |

Switching rules:

1. Codex or Opus may **request a model change or new session** when: a worker fails two revision attempts; the task is clearly harder than expected; or it is easier than expected (downgrade to save cost).
2. Keep the same worktree and branch when changing models. Reassign with a summary (completed work, remaining work, verbatim errors) in the task file (section 3.2), then notify through herdr-mesh.
3. Only Codex or Opus may change a worker's model. Workers may not change it themselves.

### 2.1. Worker model providers (OpenCode, Ollama, OpenRouter)

OpenCode runs workers; models come from **providers** configured in `opencode.json`. Enter API keys through `/connect` or `opencode auth login`, not in the repository. Model IDs use `provider_id/model_id`.

**Installing and updating OpenCode (verified 2026-11-18, Windows 11):**

1. Install v2 with `npm install -g @opencode/cli`. The npm package `opencode-ai` is the **old v1 line**; the `curl` installer can also leave v1 in `~/.opencode/bin`. Check `opencode --version` (must be 2.x) in **every** shell (PowerShell, Git Bash).
2. Enable automatic updates by adding `"update": "auto"` to `~/.config/opencode/opencode.json` (other values: `"notify"`, `"disable"`).
3. On Windows, **fully exit OpenCode before upgrading**: the `opencode serve --service` background service holds the `.exe` open, causing `opencode upgrade` / `npm i -g` to hang and potentially remove the `opencode` command. Upgrading also stops all running worker sessions.
4. v2 stores authentication in SQLite at `~/.local/share/opencode/opencode.db` (see `opencode debug paths`), **no longer** in `auth.json`. Scripts needing authenticated-provider information must use `opencode auth list` (or a separate declaration file), not `auth.json`.

**Three sources:**

| Source | Connection | Advantages | Drawbacks / notes |
|---|---|---|---|
| **Local Ollama** | Configure provider `ollama`, package `@ai-sdk/openai-compatible`, `baseURL` `http://localhost:11434/v1`, and list models in `models`; or run `ollama launch opencode` for automatic configuration | No token fees; code stays on the machine | Hardware-dependent. Ollama recommends a minimum 64k context window for OpenCode; increase `num_ctx` if tool calls fail |
| **Ollama Cloud** | Get an API key at ollama.com (Settings, Keys), run `opencode auth login` and choose Ollama Cloud; or `ollama launch opencode`. Endpoint `https://ollama.com`, environment variable `OLLAMA_API_KEY`. Cloud models have a `:cloud` suffix | Large models without a local GPU; Ollama suggests `glm-4.7:cloud` for OpenCode | Code goes to an external service; concurrent cloud-model limits depend on the plan (see below) |
| **OpenRouter** | `/connect`, then find OpenRouter; add model slugs under `provider.openrouter.models` in `opencode.json`; use `openrouter/<slug>` | One key for many models; choose downstream providers using each model's `options.provider` | Code goes to an external service; quality and pricing depend on the model and downstream provider |

**Ollama Cloud plans and limits (changeable; recheck ollama.com/pricing):** the pages consulted conflict. Some list concurrent cloud-model counts (Free 1, Pro 3, Max 10); others say Ollama switched to token billing on 2026-08-31, with Pro at USD 20 including USD 60 usage, Max at USD 100 including USD 300, and a USD 0 pay-as-you-go tier. Therefore `MAX_WORKERS` (see `HERDR-CORE-BOT.md`) **must not exceed the current plan's concurrency limit**, if that limit still applies.

**Mapping sources to model tiers (section 2):** these are suggestions. Verify model names against the current catalog because they change frequently.

| Tier | Suggested source |
|---|---|
| Fast | Local Ollama (small model), or an inexpensive Ollama Cloud / OpenRouter model |
| Medium | Ollama Cloud or a coding model on OpenRouter |
| Strong | A strong OpenRouter model (or Ollama Cloud if available), or escalation to Codex/Claude under section 2 |

**Repository configuration (example; replace with real models):**

```text
# opencode.json (no API keys)
{
  "$schema": "https://opencode.ai/config.json",
  "provider": {
    "ollama": {
      "npm": "@ai-sdk/openai-compatible",
      "name": "Ollama (local)",
      "options": { "baseURL": "http://localhost:11434/v1" },
      "models": { "qwen3-coder": { "name": "qwen3-coder" } }
    },
    "openrouter": {
      "models": { "qwen/qwen3-coder": {} }
    }
  }
}
```

```text
# .opencode/agents/worker-fast.md (likewise worker-mid.md, worker-strong.md)
---
description: Fast-tier worker
mode: subagent
model: ollama/qwen3-coder
---
```

For Ollama Cloud, do not hand-write configuration; run `opencode auth login` or `ollama launch opencode`, then get the exact ID using `opencode models` (**[CHECK]** actual provider ID).

**Usage rules:**

1. **Codex or Opus decides provider changes**, not workers (section 2, switching rules). If a provider is rate-limited or fails, Codex switches to another at the same tier, keeps the worktree and records the change in the log.
2. **Sensitive data:** tasks involving security or data (section 5, rule 2) must use local models, or obtain user consent before sending code to a cloud provider.
3. **API keys:** keep them only in OpenCode's authentication store (`opencode auth login`) or bot-service environment variables (`OLLAMA_API_KEY`, `OPENROUTER_API_KEY`, `GEMINI_API_KEY`); never put them in the repository, task files or logs.
4. **Cost:** the user decides budgets (section 3.1); the bot limits concurrent workers and sessions through `bot.env`.
5. **Choose models with reliable tool calling:** workers must edit files and run commands reliably. Before using a new worker model, run a sample task: edit a worktree file, run tests, log the work and commit. Models that fail this trial must not receive real work.
6. A task file may specify `tier: nhanh | vừa | mạnh` (Fast / Medium / Strong); the bot selects the corresponding template (`worker-fast`, `worker-mid`, `worker-strong`). These existing tier values are retained for script compatibility.

### 2.2. Google models: search/research, 2D/3D images, video

The user assigns Google models three responsibilities: **information search and research**, **image generation** (including for 2D/3D assets) and **video generation**. There are two calling paths:

| Responsibility | Call through | Models (checked 2026-11-18) | Notes |
|---|---|---|---|
| Search / research | Antigravity CLI `agy` (`search_web` tool) | `gemini-3.8-flash-{low,medium,high}` (fast), `gemini-4-argon-{low,medium,high}` (deep synthesis), `gemini-4-hydrogen-{low…xhigh}` (heavy reasoning), `gemini-pro-orchestrator-g1-pro` (multi-subagent orchestration) | Tested. Availability depends on the Google account plan: inspect with `agy models` |
| 2D images | HTTP API: OpenRouter (`OPENROUTER_API_KEY`) or Gemini API (`GEMINI_API_KEY`) | `google/gemini-nano-banana-2.1`, `google/gemini-3-pro-image`, `google/gemini-3.1-flash-image` | `agy` CLI has **no** image-generation tool (Antigravity IDE does, for manual use) |
| Video | Same API path | `google/gemini-omni-1.2-flash` (OpenRouter); Veo requires Gemini API or Vertex AI | Per-generation billing; expensive |
| 3D | No Google model directly generates 3D assets | (a) Gemini concept image → Hugging Face image-to-3D Space; (b) Gemini writes three.js/glTF code | Choose for the task |

**Research — command example (unattended, verified):**

```bash
cd <temporary-directory-outside-repo>
agy --model gemini-4-argon-medium --mode plan --sandbox --print-timeout 600s --output-format json \
  -p "<question>. Cite a source URL for every conclusion. Do not modify files." > research.json
# research.json: {"status":"SUCCESS","response":"…","usage":{…},"conversation_id":"…"}
```

**Google-model-specific rules:**

1. **Research is a lead, not established fact.** In a 2026-11-18 trial, Gemini reported the wrong npm package version despite citing the correct URL. Codex/Architect must cross-check every number, version and price against the original source (`npm view`, official pages) before adding it to a task file.
2. `agy` has its own permissions and **does not** read OpenCode agent permissions. Always run `--mode plan --sandbox` in a temporary directory outside the repository; never use `--dangerously-skip-permissions`.
3. To discover image/video models, OpenCode lists only text models; use `https://openrouter.ai/api/v1/models` and filter `architecture.output_modalities` for `image` or `video`.
4. Media generation: task files must state the **maximum number of generations**; try flash-image before pro. Save results in a temporary directory; commit only selected files, through the branch owning the destination directory.
5. Outbound data follows section 2.1, rule 2: no secrets or customer data.

## 3. Coordination and communication

### 3.1. Responsibilities

- **User:** decides business requirements, permissions, data and costs; approves releases.
- **Architect:** understands requirements, proposes the approach and acceptance criteria; does not perform the main implementation work.
- **Codex:** breaks the approach into tasks, provides a complete assignment (goal, editable scope, constraints, acceptance criteria, report format), tracks progress and unblocks workers.
- **Only one session edits a given file/section at a time.** Codex partitions work so worktree scopes do not overlap.
- If the tool cannot create separate sessions, one AI takes each role in turn, in the correct order.

### 3.2. Communication through herdr-mesh

herdr-mesh is an MCP server wrapping the herdr CLI so agents can read other agents' panes, hand off context, coordinate and start new agents. It is not tied to one agent type. Therefore:

1. **Installation:** install globally, then run `herdr-mesh install` for automatic agent detection and registration. Every agent is a separate MCP client, so register each one (Claude Code, Codex, OpenCode). For Claude Code, `claude mcp add -s user herdr-mesh herdr-mesh` can be used.
2. **Scope:** herdr-mesh connects only agents **running in the same herdr** (section 4.3). Destinations are **running agent names** or **pane IDs**.
3. **Agent names:** lowercase letters, digits, `-`, `_` only, starting with a letter, maximum 32 characters. Convention: `arch`, `review`, `codex-mgr`, `w-<feature>-<number>` (workers), `bot-<event>` (bots). `hc run --name` enforces the same character/length limits (verified), so **task IDs must be lowercase** for `w-<ID>` to be valid.
4. **Sending:** use `herdr_relay` (paste and submit in one step); do not type into a pane and forget to submit.
5. **Before sending:** check the destination's state. If `working`, wait for `idle`, `done` or `blocked`; do not inject text into an active prompt. Send one short message about one task at a time. When reading results, take only the new response, not the entire pane, to conserve context.
6. **Durable information belongs in files, not just messages.** Messages are signals and pointers. Save specifications, decisions, check results and handoff summaries in `.agents/tasks/<ID>.md` in the worktree/branch; messages only point there. Reason: the public documentation consulted does not establish durable message-history storage in herdr-mesh.
7. **Write locks (optional):** the `herdr-mesh-safe` fork adds controller, reviewer and writer leases. This fits the "one session per file/section" rule; consider it if tool-enforced ownership is needed.

Mandatory message format (short; one message, one task):

```text
[TYPE] GIAO | BÁO CÁO | LỖI | HỎI | CHẶN | ĐẠT | CHƯA ĐẠT
[ID] task-123    [BRANCH] feat/feature-name
[TASK FILE] .agents/tasks/task-123.md
[SUMMARY] one or two sentences
[CHECK RESULTS] counts (for a report message)
```

The existing message codes remain unchanged: `GIAO` = assign, `BÁO CÁO` = report, `LỖI` = error, `HỎI` = ask, `CHẶN` = blocked, `ĐẠT` = pass, `CHƯA ĐẠT` = fail. With `agm send --type`, quote values containing spaces.

Errors found by Audit/Reviewer are forwarded **verbatim** (through the task file) to the original worker, via Codex.

### 3.3. Branch-local records and git verification

Principle: **git is the source of truth for what changed; `.md` files record why and what was verified**. Both live on the same branch and travel together.

**Directory layout (files use task IDs to avoid merge conflicts):**

```text
.agents/
  tasks/<ID>.md         # specification: goal, editable scope, constraints, acceptance (Codex)
  log/<ID>.md           # append-only work log; never rewrite earlier entries (worker)
  reviews/<ID>-<n>.md   # review n: PASS/FAIL, issues, locations, fixes (Reviewer)
  decisions/<ID>.md     # design decisions, risks, rationale (Architect/Codex)
  reports/<ID>.md       # final branch report, section 8 (Codex)
```

**Writing rules:**

1. **One writer per file** (as shown above), following the "one section, one editor" rule. Workers do not edit `tasks/`; propose specification changes in `log/` and notify Codex.
2. **Logs are append-only.** Correct mistakes with a new entry below; do not remove or rewrite old entries.
3. **Commit early and in small increments.** Every meaningful step (finishing a part, before a risky experiment, before handoff) gets a commit **containing both code and the corresponding log entry**. Commit messages start with `<ID>:`.
4. **Management records its work too:** Architect in `decisions/`; Codex in `tasks/`, `reports/`, and a coordination log for model/session changes; Reviewer in `reviews/`. Everyone commits on their current branch.
5. Do not record secrets (keys, passwords, personal data).

**Sample log entry:**

```text
## 2026-11-17 21:05 · w-login-1 · step 2/4
- Completed: ...
- Files changed: src/a.ts, src/b.ts
- Checks: `npm test` → 42 passed / 0 failed
- Decision: ... (reason)
- Blocker/Question: ...
- Previous commit: <short-hash>
```

**Git verification (mandatory at every handoff):**

1. The sender runs `git status` (no uncommitted files, including `.md`), `git diff --stat <base-branch>...HEAD` and `git log --oneline <base-branch>..HEAD`.
2. Compare "Files changed" in the log with the actual diff. Any file outside `tasks/<ID>.md` scope, or an unlogged change, is a **Major** issue (FAIL).
3. **Audit** also checks that every commit has a log entry, `.md` files are committed and recorded check commands reproduce the same results.
4. **Reviewer** reads `git diff <base-branch>...HEAD` with `tasks/` and `log/`, not reasoning outside those files, to remain independent.
5. **Codex** repeats these checks before integration. Forward issues verbatim through `reviews/` or the log, then return to the worker.
6. To inspect a task's history, use `git log -- .agents/log/<ID>.md` or `git log --oneline <branch>`; to undo a step, use `git revert` and add a correction entry.

Keep `.agents/` in the repository by default when integrating into the shared branch; Codex may exclude it from a release if it should not be distributed.

### 3.4. Worker lifecycle: task-scoped, with context in files

Because state lives in `.agents/` and git, workers are **replaceable** and short-lived by default.

| Role | Lifecycle |
|---|---|
| Search, Audit | Spawn and terminate per request; stateless |
| Worker | One task; retain across tasks only for the same feature and code area |
| Reviewer | Fresh session per review for independence; provide previous review findings in files |
| Bot (herdr-core) | Long-lived, tiny context; coordinates events and starts workers |
| Architect, Codex | Long-lived per feature; compress context periodically and record decisions in files |

**Terminate and replace a worker (same worktree and branch) when:** the task is complete or integrated; two revision attempts fail (a fresh perspective plus a model-tier upgrade); context exceeds half the window (an empirical threshold to tune); model or scope changes; or the worker repeats mistakes or relies on stale assumptions.

**Handoff to a new session:** before termination, the old worker (or Codex) logs completed work, remaining work, verbatim errors and settled decisions, and **commits** everything. The new session starts by reading `tasks/<ID>.md`, `log/<ID>.md` and branch `git log`.

### 3.5. Subagent rules

1. **Only the Architect and Codex may spawn agents.** Workers, Reviewer, Audit and bots may not spawn agents on their own. Maximum depth: one level.
2. **Two types:** *in-session subagents* (short-lived, read-only, bounded output; for search, summaries, comparison) and *separate HERDR sessions* (longer-lived, separate worktrees; for code changes).
3. **Communication limits:** workers message only `codex-mgr`, never each other; Codex mediates coordination. Each subagent gets one task, minimal tools and a predefined report format.
4. **Limits:** maximum concurrent sessions and token budget per session (section 4.2). herdr-mesh allows agent creation through instructions, so unbounded sessions and costs are possible; `herdr-mesh-safe` leases can help.

### 3.6. Code context layer: GitNexus (selected)

GitNexus is **not a task manager**. It indexes code into dependency graphs, call chains and execution flows exposed through MCP. `.agents/` and git still manage tasks.

**License:** GitNexus uses PolyForm Noncommercial. This project is currently noncommercial, so it may use it. If it becomes commercial, revisit the license or switch to an MIT alternative such as codebase-memory-mcp.

**1. Agent support**

| Agent | Support |
|---|---|
| Claude Code | MCP, skills, hooks |
| Codex | MCP, skills, hooks (install with `gitnexus setup -c codex`) |
| OpenCode | MCP and skills, no hooks |

**2. Installation (once, on a separate branch, by Codex)**

1. Install globally for fast MCP startup and to avoid first-run `npx` timeouts: `npm install -g gitnexus`.
2. From the repository root: `gitnexus analyze`, then `gitnexus setup` (detects Claude Code, Codex, OpenCode and writes MCP configuration).
3. For manual OpenCode configuration, add a `gitnexus` server under `mcp` in `~/.config/opencode/config.json`, type `local`, command `["gitnexus", "mcp"]`.
4. **Important:** `analyze` also installs skills, registers Claude Code hooks and creates/updates `AGENTS.md`, `CLAUDE.md`. Run on a branch, inspect `git diff`, preserve project rules, then commit (section 3.3). Do not let the tool overwrite these instructions.
5. A shared server for multiple clients can run with `gitnexus mcp --http`.

**3. Tool assignments**

| Role | Recommended GitNexus tools |
|---|---|
| Architect | `impact`, `context`, `generate_map` for approach and risk assessment |
| Reviewer | `detect_changes`, `impact` to check diff impact |
| Worker | `impact` before edits; `rename` for renames; `trace` for debugging |
| Search | `query`, `context` |
| Audit | Not needed |

**4. Keep the index current**

1. OpenCode has no hook, so it receives no automatic refresh reminder. After each integration into the shared branch, Codex (or the bot) runs `gitnexus analyze`.
2. Every worktree is a separate working tree: when creating one, run `gitnexus analyze` inside it and verify that the index matches the branch. The main documentation does not explicitly cover worktrees; it says that omitting `branch` queries the checked-out working tree's index and `--branch` can pin a branch.
3. Watch memory use on large repositories; avoid simultaneous `analyze` runs on low-memory machines.
4. Record each refresh and its result in the log (section 3.3).

**5. Post-installation validation (before real work):** test three operations on this repository: find callers of a function, assess a change's impact, and rename a symbol. Test from Claude Code, Codex and OpenCode. Record results in `.agents/decisions/`.

**Fallback:** if GitNexus fails (worktree index drift, excessive memory), try codebase-memory-mcp (MIT) or Serena (LSP-based semantic tools).

## 4. HERDR: TUI for humans, core for bots

### 4.1. HERDR TUI (human-operated)

- Open Claude Code, Codex and OpenCode side by side, inspect states (working / blocked / done) and intervene.
- Remote control: the server runs HERDR TUI; use **Moshi** (iOS/Android) to connect and attach. HERDR TUI supports remote attachment over SSH; sessions continue after disconnecting.
- Architect, Reviewer and Codex sessions should run here so the user can read and respond.

### 4.2. herdr-core (background bots)

- A **bot** is an agent configured to run continuously and react to predefined events (new issue, user request, pushed branch, recurring schedule).
- On an event, the bot follows this sequence:
  1. Create a git worktree + branch: `git worktree add ../wt-<feature> -b feat/<feature>`.
  2. Start an OpenCode session there with the task's agent and model.
  3. Name it `w-<feature>-<number>` and notify `codex-mgr` through `herdr_relay`.
  4. On completion/blocking, send `BÁO CÁO` / `CHẶN`; **never merge automatically**.
- Mandatory unattended-bot safeguards: maximum concurrent sessions, per-session cost/token limits, explicit OpenCode `edit`/`bash` permissions (block destructive commands and writes outside the worktree), and an emergency stop.
- Clean up worktrees only after their branches are integrated or canceled.
- First evaluate community plugins implementing steps 1–2 (e.g. `herdr-symphony`: reads issues, creates worktrees, starts one OpenCode agent per issue) rather than building from scratch.
- Follow project worktree-path conventions (e.g. MATHY-AI uses `../MATHY-AI.wt/<slug>`); `../wt-<feature>` is only a default. Templates and dispatch/watch/cleanup scripts: [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md).

### 4.2.1. hc on a real machine (verified 2026-11-17, hc 0.1.21, Windows 11)

herdr-core's CLI is `hc`. Three quick checks:

```powershell
hc run --bg --name demo ping -n 600 127.0.0.1   # background; returns JSON with "address":"t10", "state":"live"
hc ls                                          # list live terminals
hc read demo --lines 10                         # read the last 10 lines without attaching
```

Observed behavior (differences from, or clarifications of, public documentation):

| Item | Actual result | Consequence |
|---|---|---|
| Core | Already running; `hc server start\|stop\|status\|restart` exists. `hc server status` returns `live`, `finished`, `uptime_ms`, `version` | A startup service can use `hc server start`; behavior after reboot still needs testing |
| Output | JSON by default when piped; `run` and `read` print text | Scripts can use `jq`/`ConvertFrom-Json` without parsing tables |
| `hc ls` shape | An **object** `{"hidden_finished": n, "terminals": [...]}`, **not an array** | Count workers with `jq '.terminals \| length'` (fixed in `dispatch.sh`, HERDR-CORE-BOT.md §1.5) |
| Parent–child relationship | `hc run` inside a terminal automatically sets that terminal as `parent` (e.g. `t3` → `t9` → `t10`); `hc get` shows `die_with_parent: true` by default | Workers that must survive a bot restart require `--outlive-parent` |
| Status reporting | Claude Code has `reported: true`, `status: {app: "claude-code", state: "working", msg: "..."}`. Ordinary programs (`ping`, `pwsh`) have `reported: false`, `status: null` | Claude Code reports state, enabling `hc events`/`hc wait`. OpenCode/Codex were not yet verified; use `ready: quiet` or a marker |
| Terminal names | `--name` accepts only 1–32 characters `a-z 0-9 - _`, no uppercase | Task IDs must be lowercase (`test-1`, not `TEST-1`); `dispatch.sh` checks this |
| Location | Terminals have `where` (e.g. `"MATHY-AI / 1"`); `demo` inherits the parent's `where`. A terminal created with `--label` had no `where` in its `created` event | Useful for workspace/tab location; filter by `--label`, not `where` |
| Events | `hc events --json`: first line is snapshot `{"channel", "seq", "terminals"}`; later lines use JSON-RPC `{"method":"event","params":{"type":"created"\|"finished", "terminal", "seq", "data"}}`. `finished` includes `data: {exit_code, reason, signal}` | `watch.sh` reads `.params.type`; handle `finished`, not just status |
| Templates | `hc templates` returns `{"templates": []}` | Create `worker-fast`, `worker-mid`, `worker-strong`, `auditor`, `researcher` yourself (HERDR-CORE-BOT.md §1.4) |
| Cleanup | `hc kill <t>` terminates; `hc rm <t>` removes a finished terminal (`{"removed":"t10"}`); `hc ls --all` includes finished terminals (`exit_code`, `reason`); `hc run --rm` removes after exit | Use `--rm` for short commands (Audit, Search). **Not** for workers: `hc read` is needed to inspect errors after exit |
| Child-exit notification | On child exit, `hc` types a note into the parent agent: `<hc>t10 demo exited (exit 0). Last lines: ... Read: hc read t10</hc>`, with the last output lines | Parent agents know a worker exited without a watcher loop. Disable per terminal with `hc run --no-notify`, or globally with `notes = false` in `config.toml` |

Other commands present in `hc --help` but absent from older documentation:

- `hc wait <t>`: wait until a terminal stops working (`--children all|any` waits for children). **Use instead of `sleep`.** `--output X` waits for output X, but help explicitly says it is **for programs, not agents**. For agent completion, use reported status, or let the agent exit and handle `finished`.
- `hc interrupt <t>`: send the interrupt key and report the result. `hc keys <t> enter|esc|up|ctrl+c`: send keys.
- `hc put <t> <file>`: send a file alongside the destination terminal.
- `hc exec [--on m] <cmd>` and `hc file read|write|edit`: run commands or edit files without opening a terminal, including remotely.
- `hc keep <t>`: replace a lost program with a shell. `hc label <t> k=v`: label an existing terminal.
- Configuration `~/.config/herdr-core/config.toml`: `notes = false` disables automatic notes to parents; `draft_wait` is the delay in seconds for incoming messages while the user is typing.

**Windows note:** the sample scripts in HERDR-CORE-BOT.md target bash/`jq`/`systemd`/`flock`. The test machine lacked `jq` (`winget install jqlang.jq`). On Windows, port them to PowerShell and use Task Scheduler instead of `systemd` (proposed, untested).

### 4.3. Important communication-scope limitation

HERDR TUI and herdr-core (including the desktop app built on core) currently **do not share a backend**: agents on one side are absent from the other. Since herdr-mesh wraps herdr's CLI, **it cannot message across those two sides**. Options, in priority order:

1. **One herdr for the whole team (try first):** place communicating agents (Architect, Reviewer, Codex, workers) in the same herdr, then verify that bots can create sessions there.
2. **Separate sides, handoff through git/task files:** the bot writes `.agents/tasks/<ID>.md` and pushes its branch; Codex in the TUI reads the branch/file and assigns further work. Slower, but independent of messaging.
3. Do not depend on future TUI/core unification; check versions when upgrading.

**Observation 2026-11-17:** on core 0.1.21, `hc ls` simultaneously showed open Claude Code sessions, `pwsh` shells and `hc run` terminals, each with a workspace/tab name in `where`. Within core, the "whole team in core" arrangement works (HERDR-CORE-BOT.md §1.8, model A): agents communicate with `hc send` and wait with `hc wait`, without herdr-mesh. Visibility of these terminals in HERDR TUI remains unverified.

## 5. Task assignment rules

1. Search → Search agent. Verification → Audit. Editing/drafting → Worker. Assignment/model changes → Codex.
2. Call the **Architect** for major structural changes; security/data work; bugs unresolved after two fixes (including after a model-tier upgrade); and before release.
3. Call **Codex** for task breakdown, model selection/switching, technical unblocking and branch integration.
4. Call the **Reviewer** after Audit passes, for each branch/section.
5. If the issue remains after the Architect's diagnosis, stop and ask the user.

## 6. Release gates (in this order)

**Save / commit on worktree branch** → **Audit: all pass** → **Reviewer (Opus High): pass** → **Codex integrates into the shared branch and repeats Audit there** → **Preview (if there is a UI)** → **Architect: READY** → **Release (user approval)** → **Verify the real environment**

- If any gate fails, fix, save a new version and restart from Audit.
- If checks cannot run, state why; do not report a pass.
- Before each gate, perform git verification from section 3.3 (no uncommitted files, log matches diff, no out-of-scope edits).
- Bots and workers may not release; only Codex integrates, and only the user approves release.

## 7. Non-code work

Keep the same team and gates. Architect outlines; Codex partitions sections; each worker drafts one separate section (own worktree/file); Search gathers sources and data; Audit checks figures, templates and spelling; Reviewer reviews content. "Commit" means saving a numbered version; "release" means delivering the final version. Preserve the layout of user-provided templates.

## 8. Final report

Codex compiles a concise report in `.agents/reports/<ID>.md` on the branch: changes, contributors (session/model), verification counts, Reviewer/Architect conclusions, unverified items and remaining work.

> **Usage:** put this entire guide in your project's `AGENTS.md` (Codex, OpenCode) and `CLAUDE.md` (Claude Code); each bot session also reads it at startup. Assign work with "Task: ...".

## Not yet verified (test on a real machine)

1. ~~Exact herdr-core event-trigger commands/configuration.~~ **Partly verified (section 4.2.1):** `hc` commands, `hc ls`/`hc get`/`hc events` JSON (`created`, `finished`), parent–child relationships, Claude Code status reporting, `hc server`, `hc rm`, `--rm`, `--no-parent`, `--no-notify`, naming rules. **Still to check:** status-event `data` shape; OpenCode/Codex status reporting; `hc wait --output` with OpenCode workers; core/worker recovery after reboot; Windows bot scripts.
2. Whether herdr-mesh works with herdr-core or only HERDR TUI, and compatibility with the installed herdr version (a fork targets herdr 0.9.5, with a fix noted as awaiting upstream). This is not blocking if using "whole team in core" (section 4.3).
3. Whether herdr-mesh messaging works across machines (SSH attachment) or only locally.
4. Durable message storage (not documented; hence important information must be written to files under section 3.2).
5. OpenCode registration with herdr-mesh (installer auto-detection needs testing).
6. Providers: actual Ollama Cloud provider ID (`opencode models`); models with reliable worktree tool calling; Ollama Cloud concurrency/pricing (conflicting pages and changes on 2026-08-31).
10. Google models (section 2.2): image/video API scripts are not yet written or tested with real generations; per-generation prices; interactive `agy` OSC 7501 reporting; usable Hugging Face image-to-3D Spaces.
7. GitNexus: index correctness across worktrees (not explicit in main docs); how `analyze` overwrites/merges `AGENTS.md`/`CLAUDE.md` (inspect `git diff`); manual refresh required without OpenCode hooks.
8. Section 3.4 thresholds (e.g. context over half full) and section 1.1 skill limits (1–3, workers at most 2) are empirical, without verified sources; tune against actual results.
9. OpenCode agent directory: this guide uses `.opencode/agents/`, while MATHY-AI uses `.opencode/agent/`; confirm which the installed version recognizes, or whether it supports both.

## References

- herdr-mesh (MCP wrapper for herdr CLI, per-agent registration, agent-name/pane-ID destinations, `herdr_relay`): https://github.com/runchr-works/herdr-mesh ; https://github.com/wquesadac/herdr-mesh
- herdr-mesh-safe (controller/reviewer/writer leases): https://glama.ai/mcp/servers/pfoe5pzsjj
- Safe herdr agent messaging (check state, wait for idle/done/blocked, `herdr agent prompt`): https://claudskills.com/skills/herdr-agent-comms/SKILL.md
- Community worktree + OpenCode plugins (herdr-symphony, worktender): https://github.com/yigitkonur/awesome-herdr/blob/main/README.md
- herdr-core (`hc`): local `hc --help`, `hc <command> --help`, `hc --skill`; https://github.com/herdrdev/herdr-core ; actual test results in section 4.2.1
- HERDR (TUI/core/app architecture, remote attachment): https://herdr.dev/app ; https://www.eesel.ai/blog/herdr ; https://notes.dsebastien.net/30+Areas/33+Permanent+notes/33.02+Content/Herdr ; https://betterstack.com/community/guides/ai/herdr-ai-agent/
- GitNexus (MCP code knowledge graph, agent support, license, hooks): https://github.com/abhigyanpatwari/GitNexus ; https://unpkg.com/gitnexus@latest/README.md ; https://socket.dev/npm/package/gitnexus
- OpenCode model providers: https://mintlify.com/ollama/ollama/integrations/opencode ; https://git.joshthomas.dev/mirrors/opencode/commit/883ed4d424082a8b132d6c7ba985161bb0d7e7a7 (Ollama Cloud addition) ; https://openrouter.ai/docs/cookbook/coding-agents/opencode-integration ; https://www.developersdigest.tech/setup/openrouter/opencode ; https://opencode.ai/v1/docs/providers.md
- Ollama Cloud plans/pricing (conflicting; recheck): https://registry.ollama.ai/cloud ; https://www.spheron.network/blog/ollama-cloud-pricing/ ; https://www.lilachbullock.com/is-ollama-free/
- OpenCode (per-model agents/permissions, `.opencode/agents/`, `opencode.json`): https://opencode.ai/docs/agents/ ; https://opencode.ai/docs/config.md
- Local OpenCode v2 (2026-11-18): `opencode --version`, `opencode debug paths`, `opencode upgrade --help`, `npm view @opencode/cli version`
- Antigravity CLI: local `agy --help`, `agy models` (agy 1.5.10, 2026-11-18)
- Google image/video models through OpenRouter: https://openrouter.ai/api/v1/models (`architecture.output_modalities`)
