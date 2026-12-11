# Codex Guide — Senior Engineering & Single-Lane Management

> **Critical Quota Warning (verified in `agmag`):** OpenCode running `openai/gpt-6.1-sol` **shares the exact same ChatGPT (5h / 7d) subscription quota as Codex CLI** whenever both use the same OpenAI account (quota is tracked per OpenAI account, not per CLI). If two OpenAI accounts are stored in OpenCode, you can switch between them via `opencode auth switch openai "<label>"`, while still reserving `gpt-6.1-sol` for hard engineering/cross-reviews rather than routine reviews or administrative reports.

## 1. When to Use Codex (and When NOT To)

| Use Codex (`openai/gpt-6.1-sol`) | Do Not Use Codex (offload elsewhere) |
|---|---|
| **Hard engineering:** complex logic, multi-file refactors, DB migrations, performance tuning | **Mechanical 1–2 file tasks with tests:** `worker-fast` uses [OpenCode Free first](OPENCODE-WORKERS-REVIEWER.md#dispatch-with-opencode-free) for qualified edits |
| **Debugging after 2 failed attempts** by `worker-fast` / `worker-mid` | **Audit & lint/CI gating:** scripts/CI; approved free/local LLM only when needed |
| **Complex logic cross-reviews** (second opinion) when `agm quota` has headroom | **Routine Reviewer:** `agy` Hydrogen High by default. Use Neon High when Hydrogen wrote the code; qualified OpenCode Pro is the fallback when `agy` is unavailable. |
| **Orchestration in single-lane projects** (when **not** using `BOT-CEO.md`) | **Middleman orchestration under `BOT-CEO.md`:** BOT-CEO calls `agm spawn` directly; omit `codex-mgr` |
| — | **Final reports `.agents/reports/<ID>.md`:** use `gemini-4-hydrogen-low` |

## 2. Two Ways to Run Codex

1. **Via OpenCode v2 per task (recommended for strong workers):**
   ```powershell
   $null | opencode run --standalone --model openai/gpt-6.1-sol "..."
   ```
   On Windows PowerShell, prefix `$null |` and pass `--standalone` so `opencode run` does not hang waiting on stdin and picks up the active credential cleanly ([Windows runtime](WINDOWS-AGENT-RUNTIME.md#2-opencode-run-is-non-interactive)). Or attach to `worker-strong.md` when escalating a specific worktree (`agm spawn worker-strong --task <ID> --role worker --cwd <worktree>`).
2. **Interactive Codex CLI (`codex-mgr` in single-lane projects, or strong worker):**
   - Launch in `herdr-core` (named `codex-mgr` or `w-<ID>-<n>`).
   - For long-lived sessions such as `codex-mgr`, the user enables `agm manage codex-mgr` once. Codex High requests `agm rotate <own-terminal>` at 50% context used (normally 40% for context-heavy work). AGM 0.9.0+ also applies `interactive_ctx_rotate` to idle managed Codex/Claude sessions; OpenCode workers use `ctx_rotate`. See [Context Rotation](CONTEXT-ROTATION.md) for the handoff reserve and how to preserve active task IDs.
   - Select skills for the active role from [Skill Routing](SKILL-ROUTING.md), rather than loading a fixed startup bundle. Managers use `writing-plans`; use `using-git-worktrees` when isolation needs creating or checking, and parallel-dispatch skills only for authorized independent work.

## 3. Controlling ChatGPT 5h / 7d Quota

- Check quota before starting heavy Codex sessions:
  ```powershell
  agm quota
  ```
- **Recommended threshold:** if `codex 7d` has under **20–30% left** (`agm quota` shows the remaining share), reserve Codex for genuine blockers. For `worker-strong`, use a capable Go model within allocation or another approved source; never fall back to unapproved pay-as-you-go APIs.
- Free Flash and Go Flash are separate endpoints; switching between them is not a capability upgrade. Pro Go needs its own coding trial for suitable strong work; use a different Reviewer family when Pro authored code. [Background NVIDIA](NVIDIA-BACKGROUND.md) supplies synthesis/proposals, not workers or review gates.
- Note in `agm`: quota consumed by OpenCode via `openai/gpt-6.1-sol` does not appear in OpenCode's own DB; it surfaces on the next `rate_limits` entry written by Codex CLI for whichever account Codex CLI is signed into. `agm quota` does **not** track or separate the remaining 5h / 7d quota of a second OpenAI account stored only in OpenCode.
- **Quota exhausted on both OpenAI accounts (verified 2026-11-30):** route core tasks to `opencode-go/deepseek-v4.1-flash` and free OpenCode Zen models. A Codex probe costs ~15k tokens, so check availability once instead of probing per task.

### Switching OpenAI Accounts in OpenCode (v2.4.2)

Verified on Windows (`opencode v2.4.2`) across two stored OpenAI accounts (`"OpenAI"` and `"OpenAI 2"`):

1. Inspect configured credentials and switch the active OpenAI account:
   ```powershell
   opencode auth list
   opencode auth switch openai "OpenAI 2"
   ```
2. Continue the same OpenCode session across account switches using `-c` (or `-s <session-id>`) with `--standalone` and closed stdin (`$null |`):
   ```powershell
   opencode auth switch openai "OpenAI 2"
   $null | opencode run --standalone -m openai/gpt-6.1-sol "<task prompt>"

   opencode auth switch openai "OpenAI"
   $null | opencode run --standalone -c -m openai/gpt-6.1-sol "<follow-up prompt>"
   ```
   Conversation history lives in `opencode.db` and remains intact after switching accounts.

Operational limits to respect:
- **Global state, not per-session:** `opencode auth switch` flips the machine-wide active `openai` credential in `opencode.db`. Do not switch mid-flight while another concurrent OpenCode session expects the previous OpenAI account.
- **No active marker in `auth list`:** `opencode auth list` prints `stored` for every account without marking which one is active; rely on an explicit `opencode auth switch` exiting `0` before launching a run.
- **No automatic failover:** OpenCode CLI has no built-in auto-switch on `429` or quota exhaustion. Any retry/failover loop in scripts must explicitly call `opencode auth switch` between attempts (exit-code/output handling on `429` is not automatically handled by `opencode` or `agm`).
- **TUI and shared background service unverified:** switching was verified across sequential `--standalone` `opencode run` calls, not while an interactive TUI or shared background `opencode service` session is already open.

## 4. Shared Context, Memory & Ponytail Policy

- **Trace impact:** find the symbol, callers and tests at the reviewed SHA. Use UA as an optional index for unfamiliar flows; a missing edge is not proof of no callers. Never write `.ua/` from a worker worktree.
- **Shared Memory permissions (`Propose, write task findings`):** Read `.agents/memory/published/` as canonical truth. Write task-level findings to `.agents/log/<ID>.md` and cross-task proposals to `.agents/memory/inbox/<ID>-codex.md`—never edit `.agents/memory/published/` directly. Do not forward raw chat history; use standardized short reports.
- **Workflow by work type:** feature logic uses `test-driven-development`; unresolved bugs use `systematic-debugging`; fixes from review use `receiving-code-review`. Add an appropriate domain skill, such as `rust-best-practices`, and preserve final `verification-before-completion`. One workflow plus one domain is a default, not a hard count limit.
- **Review responsibilities:** managers arrange the existing independent review with `requesting-code-review`; reviewers use `code-review` and domain knowledge. Resolve actual installed IDs/paths in `skill_refs`; a plugin available to Codex is not automatically available to OpenCode.
- **Ponytail (`full` for development/review, `off` / `lite` for design/planning; never `ultra` by default):**
  - **Codex Reviewer:** Ponytail supplements complexity/reuse checks per [ESLINT-CI-GUARDRAILS.md](ESLINT-CI-GUARDRAILS.md#21-mandatory-code-hygiene--minimal-tryexcept-contract) and [Function Naming Conventions](ESLINT-CI-GUARDRAILS.md#22-function-naming-conventions-all-languages). Flag unnecessary `try/except` in domain logic or tests, blind `except Exception`, dead branches, speculative single-use wrappers, and vague/non-English/inconsistent function names. Invoke `ponytail-review` only when available and useful; it does not replace `code-review` or add another mandatory review stage.
  - **Codex Developer:** Keep changes complete and targeted; keep `try/except` strictly at core boundaries (use precondition checks / `.get()` / `pytest.raises` elsewhere), name functions with clear English action verbs following the language case convention without repeating class/module context, reuse existing helpers, and avoid defensive bloat without dropping the selected workflow, domain constraints or verification.

## 5. Worktree & Git Discipline

- When acting as an engineering worker in a worktree: edit only files listed in `.agents/tasks/<ID>.md`, log steps in `.agents/log/<ID>.md`, prefix commits with `<ID>:`, never touch `BRANCHES.md`, `.agents/memory/published/`, or `.ua/`, and never merge/push.
- When acting as manager (single-lane): do not edit worker code directly; check `agm inbox --json`, escalate worker models after 2 failures, verify `git status` / `git diff --stat`, update `BRANCHES.md` via `agm branch set` (when used), and hand off branch + final SHA to `copilot-git` via `agm send copilot-git --type ASSIGN --task <ID> ...`.
- Like Claude, interactive Codex sessions are **never auto-killed by `agm`**—only the user (TTY + `y`) can stop them.

## 6. Headless Verification with Codex

In Bash, run headless `codex exec` with `< /dev/null`. With stdin left open, it prints `Reading additional input from stdin...` and waits until the timeout.

For a read-only verification round, use `-o <file>` to write the verdict outside the worktree. Tell Codex in the prompt to make no edits and run no state-changing Git commands or Cargo commands. Afterwards, run `git status --porcelain` in the worktree and confirm it is clean.
