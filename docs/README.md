# Model-Specific Usage Guides


This directory specifies startup commands, permission boundaries, `agm`/`hc` usage, and quota-saving practices for each model/CLI in [AGENTS-TUTORIAL.md](../AGENTS-TUTORIAL.md), [BOT-CEO.md](../BOT-CEO.md), and [HERDR-CORE-BOT.md](../HERDR-CORE-BOT.md).

In the `agent-tutorial` Obsidian vault, start here for a role guide or open [AGENTS-TUTORIAL.md](../AGENTS-TUTORIAL.md) for the shared rules. Approved project decisions live in that project's `.agents/memory/published/`. The dated plans and specs under `superpowers/` record earlier design choices.

## Index

| Document | Model / Tool | Primary Role |
|---|---|---|
| [DIRECT-MODE.md](DIRECT-MODE.md) | User, `agy`, `gemini-api` | Opt-in reduced profile for small or learning projects without multi-agent orchestration |
| [SKILL-ROUTING.md](SKILL-ROUTING.md) | Claude, Codex, agy, OpenCode workers and Copilot | Canonical workflow/domain selection by phase, Ponytail composition, availability checks and Task Brief examples |
| [CONTEXT-ROTATION.md](CONTEXT-ROTATION.md) | Claude CEO and Codex High | Proactive rotation at 50%, safe handoff through 55%, earlier targets for context-heavy tasks and the AGM shared-threshold boundary |
| [CLAUDE-ARCHITECT-CEO.md](CLAUDE-ARCHITECT-CEO.md) | Claude Code (`claude-opus-5-5`, `claude-fable-5-2`) | Architect / BOT-CEO, lane budget allocation, high-risk escalations |
| [CODEX-ENGINEERING.md](CODEX-ENGINEERING.md) | Codex CLI / `openai/gpt-6.1-sol` | Hard engineering, fixes after 2 failed attempts, complex cross-reviews, single-lane management |
| [AGY-GEMINI-OPUS.md](AGY-GEMINI-OPUS.md) | Antigravity CLI `agy` | Hydrogen Low for lookups and short docs; Medium for long docs; High for routine review. Neon High for hard cases, Orchestrator (Argon) for harness advice, Opus High for co-design. Check IDs with `agy models`. |
| [GEMINI-API-CLI.md](GEMINI-API-CLI.md) | `gemini-api` (`google-gemini/gemini-api-cli` via `GEMINI_API_KEY`) | Separate-quota stateless CLI for PDF/screenshot/log analysis (`analyze`), crawl+extract summarization, media/transcription (`image`, `transcribe`), and background `deep-research` |
| [OPENCODE-WORKERS-REVIEWER.md](OPENCODE-WORKERS-REVIEWER.md) | OpenCode Free, Go Flash/Pro, scripts/CI | Free first for read-only evidence and qualified small edits; Go Flash for mid; Pro for strong tasks and fallback review |
| [NVIDIA-BACKGROUND.md](NVIDIA-BACKGROUND.md) | NVIDIA Kimi, Mistral, Nemotron | Read-only background synthesis; limited Windows log trials, no merge gate |
| [HARNESS-LINT.md](HARNESS-LINT.md) | Python 3.11+, standard library only | Links/anchors, Markdown structure, model IDs, routing and safety contracts |
| [AGM-0.4.0-GUIDE.md](AGM-0.4.0-GUIDE.md) | `agm` 0.4.0 → 0.11.4 | Upgrade & usage guide (Vietnamese): OS file lock, role-filtered MCP, multi-language workflows & receipts, `agm gate run` / `lane_receipts`, provider/stale quota blocks, `agm ratchet report` and headless runs |
| [COPILOT-GIT.md](COPILOT-GIT.md) | GitHub Copilot CLI (`copilot`) | Git version manager: reads `BRANCHES.md`, merges exact SHA, post-merge verification, reverts, cleans up worktrees/branches |
| [ESLINT-CI-GUARDRAILS.md](ESLINT-CI-GUARDRAILS.md) | ESLint (`--max-warnings 0`), Ruff + `pyright`/`mypy`, Clippy & `scripts/check_guardrails.py` | **Mandatory static guardrails for all models:** locks `harness:code-hygiene`, blocks TS/Python/Rust suppressions and config tampering before CI install, enforces module boundaries, and checks test `try/except` via AST |
| [VERIFICATION-LAYERS.md](VERIFICATION-LAYERS.md) | 7 verification layers, `templates/`, opt-in TLA+/TLC | **Layer 1–7 architecture & ratchet:** maps `harness:enforcement-map` (`RESIDUAL_BUDGET`), `harness:verification`, Gardener push-down loop, test-shape/runtime guidance, and the 6-step TLA+/TLC statechart playbook |
| [WINDOWS-AGENT-RUNTIME.md](WINDOWS-AGENT-RUNTIME.md) | `hc`, `opencode run`, `agy -p`, `copilot -p` on Windows | Verified runtime lessons: argv spawning, non-interactive permissions, default-deny read-only agents, headless reviews, Copilot permission rules, parallel-branch merges, worker-completion tracking, merge trials, quota-exhaustion fallback, Understand-Anything worktree builds |

## Shared Context, Memory & Ponytail (v4.0)

- **Code lookup:** start from source, callers and tests at the reviewed SHA. Use [Understand-Anything](https://github.com/Egonex-AI/Understand-Anything) for unfamiliar flows if the repository maintains a graph. Workers receive scoped paths, never a full graph dump. Only the CEO refreshes a shared graph on `main`.
- **Shared Memory & Handoff:** Pass short task reports instead of raw chat history. Approved decisions, invariants and gotchas live in `.agents/memory/published/`; the handoff file is `.agents/memory/HANDOFF.md`. **Claude CEO** publishes decisions; **Codex** proposes and records task findings; **Agy** proposes, reviews and flags conflicts; **workers** write task logs.
- **Ponytail ([DietrichGebert/ponytail](https://github.com/DietrichGebert/ponytail)):** design/planning uses `off` / `lite`; Codex/agy implementation and review use `full`; workers use compact rules; **no `ultra` by default**. Keep it separate from [workflow/domain skill selection](SKILL-ROUTING.md): normally one workflow + one domain, justified phase additions allowed, final verification retained.

## Quick Quota Check Before Dispatch

Claude CEO follows the [shared budget policy](../AGENTS-TUTORIAL.md#311-điều-phối-kinh-phí-ai). `agm 0.11.4` reads Claude, Codex, `agy`, and OpenCode Go (`5h`/`7d`/`mo`) via `agm quota --refresh`; verify Extra Usage and billing rules in the [Go Console](https://opencode.ai/console/go):

```powershell
agm quota --refresh           # % LEFT of plan windows (Claude, Codex, agy, OpenCode Go)
agm cost --by source          # token share across claude / codex / opencode / agy
agm cost --by model           # per model (OpenCode as provider/id) with USD at list API prices and a bold SUM row
```

Health before dispatch: `agm sys --check` exits 0 (warnings included) or 7 when RAM/disk is over the spawn threshold. Long tasks can run through `agm workflow submit|ls|show|resume|cancel`; skills resolve via `agm skills ls|resolve` or MCP `skill://` resources.

| Situation | Load-balancing action |
|---|---|
| Go near its limit, exhausted or unverified | Near its limit: reserve capacity for review/rework and priorities. Exhausted/unverified: use a capable approved source or mark blocked; never enable Extra Usage autonomously |
| `codex` 7d under 20–30% left | Reserve `openai/gpt-6.1-sol` for genuinely hard engineering; if a second OpenAI account is configured in OpenCode, switch sequentially via `opencode auth switch openai "<label>"` with `--standalone` and closed stdin (see [Codex Guide](CODEX-ENGINEERING.md#switching-openai-accounts-in-opencode-v242); `agm quota` still tracks only Codex CLI's own account); routine review uses `agy` `gemini-4-hydrogen-high` first, OpenCode Go as fallback |
| `claude` 5h/7d rising fast | Open an interactive `agy` Opus High session inside the repo (`--mode plan --sandbox`, keeping `conversation_id` for prompt cache) to offload design/task splitting; hard-case review goes to `agy` `gemini-4-neon-high`, and Claude only after Neon fails; never open Claude for routine reviews |
| OpenCode Free returns `429` or is unavailable | Stop the attempt. Use the approved Go allocation or mark the task blocked; do not cycle aliases or drop `-free`. |
| NVIDIA `429`, timeout or late output | Do not rotate aliases to bypass quota or layer retries; the CEO checks the previous task/deadline and SHA/snapshot before use |
| `agy` or `opencode-go` quota tight for research, docs/log summaries, or media | Offload PDF/screenshot/log analysis, crawl+extract summarization, transcription, and external `deep-research` to `gemini-api` (`GEMINI_API_KEY`, separate pool from `agy`; see [GEMINI-API-CLI.md](GEMINI-API-CLI.md)); keep `Reviewer` and `Audit` gates intact |

Pin `opencode/deepseek-v4.1-flash-free` for Free. `opencode-go/deepseek-v4.1-flash` and `opencode-go/deepseek-v4-pro` use Go allowance. See [Free dispatch and qualification](OPENCODE-WORKERS-REVIEWER.md#dispatch-with-opencode-free) before transferring work between sources.

## Verify Documents Before Handoff

```powershell
python -B scripts/lint_harness.py
python -B -m unittest discover -s tests -v
```

Run from the `agent-tutorial` root. Lint needs only Python; the full test suite also uses Git and Bash for isolated guardrail fixtures. Neither command needs an API key. See [lint coverage and limitations](HARNESS-LINT.md).
