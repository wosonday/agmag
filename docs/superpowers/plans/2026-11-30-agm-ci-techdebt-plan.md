# agm — CI and tech-debt follow-ups (branch `chore/ci-techdebt`, base agm 0.7.0)

## Global constraints (every task)

- Synchronous crate, no new dependencies; `cargo test --offline` must build.
- Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`.
- Keep each file's line endings (`git ls-files --eol`; `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are CRLF). No whole-file rewrites.
- Hard invariants: every MCP-reached action runs as `Caller::Agent` and fails closed; nothing may ever kill or interrupt a Claude Code or Codex process.

### Task 1: GitHub Actions CI (Linux + Windows)

Why: the `#[cfg(unix)]` code in `src/proc.rs` (gate process-group cleanup, `waitid(WNOWAIT)`, `killpg`) has never been compiled; only a Windows toolchain exists locally.

- Add `.github/workflows/ci.yml`: on `push` and `pull_request`; matrix `ubuntu-latest`, `windows-latest`; steps: checkout, `dtolnay/rust-toolchain@stable` with `rustfmt, clippy`, `Swatinem/rust-cache@v2`, `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked --no-fail-fast`. A separate `harness` job on ubuntu with Python 3.13: `python scripts/lint_harness.py` and `python -m pytest -q tests/test_harness_markdown.py tests/test_harness_routing.py tests/test_skill_routing.py tests/test_guardrail_examples.py`.
- Tests that need the herdr `hc` binary or real agent CLIs must already be isolated by env vars (`AGM_HC_BIN` etc.); if any test depends on a Windows-only tool (`cmd`, `taskkill`, `ping -n`), make sure it is `#[cfg(windows)]` or has a Unix branch. Do not delete tests.
- Add a short "CI" note to `README.md` (and `README_vi.md`).
- No new `#[test]` is required for this task. The orchestrator cannot run Linux here; the workflow runs after the user pushes.

### Task 2: review finding A2 — crash between review verdict and worker feedback

Source: Phase 2 review A (`docs/reviews/2026-11-30-phase2-A.deepseek-v4.1-flash-free.md`, finding 2).

`src/workflow/engine.rs` `review_fail` saves the run as `queued` (with `brief_extra = verdict`) and only afterwards delivers the feedback to the live worker. A crash in between leaves a `queued` run whose worker is still live; the next tick retires that worker and spawns a new one.

- On tick, a `queued` run that has a live worker terminal of its own (`run.terminal` live, fresh `hc.get` says `opencode`) and a pending `brief_extra` must first try `deliver_worker_feedback` to that worker (moving it back to `working`), and only spawn a new worker if delivery is impossible (worker gone or send failed).
- Keep all existing CAS/ordering guarantees (CAS winner sends; losers send nothing).
- Tests first: simulate the crash (run row `queued`, `brief_extra` set, worker terminal live in fake `Hc`) → tick delivers the feedback once, state `working`, no spawn, no retire; worker not live → current behaviour (spawn next worker with the verdict in its brief).

### Task 3: recovery never spawns beside an unverified old worker (Copilot review)

Source: Copilot review of 483130d (`docs/reviews/2026-11-30-ci-techdebt-copilot.md`, finding 1).

- `src/workflow/engine.rs` recovery paths (around the `queued`-with-live-worker handling and `retire`/spawn decisions): distinguish **confirmed gone** (store says finished, or a fresh `hc.get` succeeds and shows the terminal gone/exited) from **unknown or mismatched** (`hc.get` errors, or reports an app other than `opencode`). Only confirmed-gone allows spawning a replacement in the same worktree. Unknown/mismatched → move the run to `needs_attention` with a clear reason (`old worker <addr> unverified: <why>`), publish it once to the inbox, spawn nothing, kill nothing.
- Tests first (fake `Hc`): `hc.get` error on the old live worker → no spawn, run `needs_attention`, one inbox item; old terminal now reports `codex` → same; old terminal confirmed finished → spawn proceeds as before.

### Task 4: `agm sys --check` text output

`agm sys --check` currently prints JSON even without `--json`. Per the Phase 2b plan it must print `ok`, `ok (warn: <warnings>)` or `busy: <reasons>` (exit 0 / 0 / 7) and only print the JSON object with `--json`.
- Tests first: CLI test `agm sys --check --samples 1` stdout starts with `ok` or `busy:` (do not assert which); `--check --json --samples 1` still parses as JSON with `status`.
