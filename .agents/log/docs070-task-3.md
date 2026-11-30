# Task 3 — runtime lessons from the 2026-11-30 run

Added factual notes to three docs (no code, tests, or plan changes):

- `docs/COPILOT-GIT.md` §5 and `docs/WINDOWS-AGENT-RUNTIME.md` §5: one git command per `copilot -p` shell call (bundled PowerShell scripts are denied); read-only review flags (`--allow-tool 'shell(git diff)'`, `--deny-tool write`) and one-pass Blocker/Major review against `docs/reviews/`.
- `docs/WINDOWS-AGENT-RUNTIME.md` §11: `codex exec -s workspace-write` `CryptUnprotectData failed` and the approval needed for bypass; Modern Standby failing timeout tests, Kernel-Power 506/507, and the `SetThreadExecutionState` decimal `[uint32]2147483649` fix.
- `docs/CODEX-ENGINEERING.md` §3: route core tasks to `opencode-go/deepseek-v4.1-flash` and free Zen models when both OpenAI quotas are exhausted; a Codex probe costs ~15k tokens.

Gates: lint 0 errors; pytest 98 passed; cargo fmt, clippy `-D warnings`, and cargo test all pass.
