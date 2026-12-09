# Verification Verdict — Wave 3b (`agm 0.11.1`)

- **Reviewer:** `agy` (`t18d`)
- **To:** Claude CEO (`t18f`)
- **Targets checked (read-only):**
  - `main` (`1ce2416`) & release branch `feat/agm-0.11.1-release` (`ff36bf8`, worktree `D:/Project/agmag.wt/agm-0.11.1-release`)
  - `docs/superpowers/plans/2026-12-09-agm-0.11.1-plan.md`
  - `.agents/handoff/verify-0.11.1/wave-{src,scripts,tests,docs}.diff`
  - `.agents/reviews/agm-0.11.1-{a-1,b-1,b-2,c-1}.md`
- **Overall verdict:** **CHANGE** (checks 1, 3, and 4 have concrete defects/sync items; check 2 is PASS).

---

## (1) `agm gate run` (`src/gate_cmd.rs`) vs workflow guard (`src/workflow/engine.rs`)

**CHANGE** — The lint-bypass diff scanner and `GateShell`/`ShellGate` reuse match `engine.rs`, but two parity/authorization gaps allow a manual worker to forge or bypass a lane receipt:

1. **CHANGE 1.1 — Worker receipt forgery (`role=worker` with `HC_TERMINAL_ID` is not blocked):**
   - **Where:** `src/main.rs:902-911, 1607-1637`, `src/gate_cmd.rs:156-163` (contrast `src/branches.rs:354-362`, `ensure_writer`).
   - **Gap:** `run_caller_allowed` only refuses callers with `AGM_RUN_ID` set (headless runs). An interactive worker spawned via `agm spawn ... --role worker` has `HC_TERMINAL_ID` set (`role = "worker"` in `terminals`) and `AGM_RUN_ID` unset, so it can invoke `agm gate run` directly and `gate_cmd.rs:157` unconditionally logs `actor = "user"`.
   - **Concrete failing input:** Spawn a manual-lane worker with `agm spawn worker-mid --task T1 --role worker --cwd /wt`. The worker commits broken code on `/wt`, then runs `agm gate run --worktree /wt --base HEAD --gates "true" --entry repo/slug`. Result: exit `0`, upserts a passing `lane_receipt` (`guard_ok = true`, `gate_exit = 0`, `head_sha = HEAD`) logged as `actor = "user"`, which satisfies `[branches].require_lane_receipt = true` at `status=ready`.
   - **Fix:** Refuse `role == "worker"` terminals (`ops::hc_terminal()` + terminal row check, mirroring `branches::ensure_writer`) from calling `agm gate run` (at least whenever `--entry` is set, or unconditionally), and log the actual caller terminal in `actions.actor` when present.

2. **CHANGE 1.2 — D6 guard parity gap (`.mypy.ini` and `pyrightconfig.json` unprotected):**
   - **Where:** `src/workflow/gate.rs:816-836` (`is_whole_file_config`) and `src/workflow/receipt.rs:93-118` (`is_config`), vs `scripts/agm-run.sh:145,148` and `agent-tutorial/scripts/check_guardrails.py:32`.
   - **Gap:** `gate.rs` and `receipt.rs` protect `mypy.ini` and `tsconfig*.json`, but omit `.mypy.ini` and `pyrightconfig.json`. Both files are now D6 typechecker markers read dynamically by `agm-run.sh` after the worker exits.
   - **Concrete failing input:** On a Python repo with `pyproject.toml` and `pyrightconfig.json` (or `.mypy.ini`), a worker introduces a type error and deletes `pyrightconfig.json` (or weakens `.mypy.ini` with `ignore_errors = True`). `scripts/agm-run.sh:336` computes `gate_summary` after the worker exits (dropping `pyright`), commits, and calls `agm gate run`. `lint_bypass_violations_with_files` returns `0` violations, so `guard_ok = true`, `ok = true`, and a passing receipt is saved.
   - **Fix:** Add `".mypy.ini"` and `"pyrightconfig.json"` to `is_whole_file_config` (`src/workflow/gate.rs:821-832`) and `is_config` (`src/workflow/receipt.rs:98-114`), with paired negative and boundary positive tests.

3. **Non-blocking notes:**
   - `src/gate_cmd.rs:60-68` checks `git.rev_parse(wt, &req.base)` without verifying `git.is_ancestor(wt, &base_sha, &head_sha)`. Adding an ancestry precondition (exit 2, still allowing `base == head`) avoids silent reversed diffs if a caller passes a descendant or unrelated branch tip.
   - `files_allowed` is enforced in `src/workflow/engine.rs:127-144` and intentionally absent from `gate_cmd.rs` per the 0.11.1 design (`scripts/check_guardrails.py` + independent review remain required).

---

## (2) `ready` rule in `src/branches.rs` (`receipt_covers`, D4 workflow-wins)

**PASS**

- `src/branches.rs:583-599` (`receipt_covers`) cleanly factors out the shared coverage check for both `workflow_receipt` (`src/branches.rs:733-749`) and `lane_receipt` (`src/branches.rs:750-764`): requires `(!block_lint_bypass || guard_ok) && gate_exit == 0` and either `receipt_head == head` or `is_ancestor && changed_outside_agents.is_empty()`.
- `src/branches.rs:722-731, 750-764` enforces **[D4]** accurately: any non-cancelled workflow run takes precedence (stale workflow receipt blocks even when a passing lane receipt exists), cancelled workflow runs do not exempt an entry from `require_lane_receipt`, and default `require_lane_receipt = false` preserves existing behaviour.
- Verified test coverage in `tests/branches_test.rs` (`wave-tests.diff:64-193`) and `tests/config_test.rs` (`require_lane_receipt_defaults_false`).

---

## (3) `scripts/agm-run.sh` (`commit -> agm gate run -> reset --soft`, D5/D6 selection vs `agent-tutorial`)

**CHANGE** — Core D5/D6 gate selection, `%q` interpreter quoting, Node `--if-present` removal, Go `test -z "$(gofmt -l .)"`, and `reset --soft` diff preservation are solid, with two defects to fix:

1. **CHANGE 3.1 — `agm-run.sh` always fails when `[workflow].require_commit_prefix = true`:**
   - **Where:** `scripts/agm-run.sh:240, 355, 362`, `src/gate_cmd.rs:94-101`, `src/workflow/gate.rs:389-396`.
   - **Gap:** `agm-run.sh:240` commits with subject `"${PREFIX}: ${title}"` (default `"feat(<plan>): Task 1: ..."`), then `agm-run.sh:362` passes `--task "$N"` (e.g. `"1"`) to `agm gate run`. When `[workflow].require_commit_prefix = true`, `gate_cmd.rs:94-101` runs `commit_prefix_violations("1", ...)` and rejects every non-`.agents/` commit whose subject does not start with `"1:"`. Even `--prefix 1` cannot work for multi-task runs (`"1:codex" "2:codex"`).
   - **Concrete failing input:** Enable `require_commit_prefix = true` in `providers.toml`, then run `scripts/agm-run.sh tasks --worktree <wt> --plan plan.md --gates "true" "1:codex"`. Worker adds a test cleanly; `agm-run.sh` commits `"feat(plan): Task 1: ..."`; `agm gate run --task 1` exits 1 with `lint bypass blocked:\ncommit <sha>: subject must start with '1:'`; `agm-run.sh` runs `reset --soft` and fails every model.
   - **Fix:** Omit `--task "$N"` from `scripts/agm-run.sh:362` (since `agm-run.sh` itself creates the commit subject using `--prefix`, and `lane_receipts.task_id` is nullable and unused by `branches.rs`), OR decouple task metadata from commit-prefix enforcement. Add a regression test in `tests/run_script_test.rs` with `[workflow]\nrequire_commit_prefix = true`.

2. **CHANGE 3.2 — `pyright .` vs `pyright` mismatch (`scripts/agm-run.sh:149`):**
   - **Where:** `scripts/agm-run.sh:149` vs `docs/superpowers/plans/2026-12-09-agm-0.11.1-plan.md:60` and all docs (`wave-docs.diff:21, 100, 187, 237, 243`).
   - **Gap:** `agm-run.sh:149` prints `'pyright .'`, whereas Plan D6 and every doc specify bare `'pyright'`.
   - **Concrete failing input:** A Python repository configures `pyrightconfig.json` with `{"include": ["src"]}` to exclude untyped scratch/migration directories outside `src/`. Running `pyright .` overrides `include` in `pyrightconfig.json` / `[tool.pyright]` and typechecks the entire root, failing on excluded directories; bare `pyright` respects `include` and defaults to the project root when `include` is unset.
   - **Fix:** Change `scripts/agm-run.sh:149` to `printf '%s\n' 'pyright'` and update the two assertions in `tests/run_script_test.rs` (`pyright_in_pyproject_runs_pyright` and `pyright_runs_when_configured`).

3. **Coupled with CHANGE 1.2:** Because `scripts/agm-run.sh:336` computes `gate_summary` after worker edits, CHANGE 1.2 (protecting `.mypy.ini` and `pyrightconfig.json`) is required to close the runner bypass path on Python repos.

4. **Non-blocking nits:**
   - `scripts/agm-run.sh:361` prints `note "run ${rid} COMMIT ${sha} ..."` before `agm gate run` runs; moving it after the `agm gate run` pass avoids a misleading `COMMIT` entry in `STATUS.txt` when `reset --soft` rolls back the commit.
   - `scripts/agm-run.sh:234, 302` calls `$(gate_summary)` inside `task_prompt` without checking its return code; on a Node repo missing `lint`/`test` or a Python repo missing an interpreter, the fail-closed message is embedded into the worker prompt and burns a worker run before line 336 fails closed. Pre-checking `gate_summary` before `start_run` saves that turn.

5. **Verified clean:** `reset --soft` keeps the uncommitted diff intact across fallback models (`gate_failure_after_commit_restores_worktree`); D5 Node lockfile selection (`pnpm`/`yarn`/`npm`), `scripts.verify` short-circuit, required `lint`/`test` fail-closed diagnostics, optional `typecheck`, zero `--if-present`, D6 `ruff`/`mypy`/`pytest`-vs-`unittest` selection, and Go `test -z "$(gofmt -l .)"` match `agent-tutorial` (`docs/VERIFICATION-LAYERS.md`, `docs/ESLINT-CI-GUARDRAILS.md`).

---

## (4) Docs match behaviour (`README.md`, `README_vi.md`, `docs/AGM-0.4.0-GUIDE.md` §12, `CHANGELOG.md`)

**CHANGE** — Docs are thorough and `CHANGELOG.md` is pure CRLF (`335` CRLF / `0` bare LF), with sync items tied to the fixes above plus minor wording nits:

1. **Sync with CHANGE 1.1 / 3.1 / 3.2:**
   - `CHANGELOG.md` (`wave-docs.diff:21`), `README.md` (`wave-docs.diff:100`), `README_vi.md` (`wave-docs.diff:187`), and `docs/AGM-0.4.0-GUIDE.md` §12.4 (`wave-docs.diff:237, 243`) already state `pyright` (which becomes exact once CHANGE 3.2 removes `.` in `scripts/agm-run.sh:149`).
   - `docs/AGM-0.4.0-GUIDE.md` §12.7 (`wave-docs.diff:261`): if CHANGE 3.1 removes `--task "$N"` from `scripts/agm-run.sh:362`, remove `--task "$N"` from the command quoted in §12.7.
   - `CHANGELOG.md` (`wave-docs.diff:13`), `README.md` (`wave-docs.diff:75`), `README_vi.md` (`wave-docs.diff:162`), and `docs/AGM-0.4.0-GUIDE.md` §12.5 (`wave-docs.diff:253`): if CHANGE 1.1 also blocks `role=worker` terminals (`HC_TERMINAL_ID`), document that both `AGM_RUN_ID` headless runs and `worker` terminals are refused.

2. **Non-blocking wording/version nits:**
   - `README.md` (`wave-docs.diff:105`) and `README_vi.md` (`wave-docs.diff:192`): *"so no commit is made"* / *"và không commit"* contradicts *"commits, then runs `agm gate run` ... resets `--soft`"* in the same paragraph; *"so no commit is kept"* / *"và không giữ lại commit"* would match Task 5 accurately.
   - `scripts/agm-run.sh:2` header comment still says `(agm 0.11.0)`.

3. **Verified clean:** `Cargo.toml` is `0.11.1`, `tests/cli_test.rs` and `tests/mcp_test.rs` pin `0.11.1`, `release_docs_cover_lane_receipts` is present, and `CHANGELOG.md` is pure CRLF.

---

## Round 2 — Re-verification of `9317513` (`fix-9317513.diff`)

**Round 2 verdict:** **CHANGE (1-char broken anchor in `docs/AGM-0.4.0-GUIDE.md:4`; all code, script, test, and CRLF fixes PASS — no Round 3 needed once fixed).**

- **1.1 Worker terminal refusal (`src/gate_cmd.rs:52-61, 171`, `src/main.rs:1619`, `tests/cli_test.rs:259-330`) — `PASS`:**
  - `HC_TERMINAL_ID` resolving to `role == "worker"` fails closed with exit `2` before running any gate or saving any receipt; non-worker (`reviewer`) passes and records `actor = caller_terminal`; plain CLI records `actor = "user"`.
- **1.2 Typechecker config guard parity (`src/workflow/gate.rs:825-826`, `src/workflow/receipt.rs:110-111`, `tests/gate_cmd_test.rs:425-484`) — `PASS`:**
  - `.mypy.ini` and `pyrightconfig.json` are protected in both `is_whole_file_config` and `is_config`, verified with edit/delete negative tests and `.bak` boundary positive tests.
- **1.3 `--base` ancestry check (`src/gate_cmd.rs:81-83`, `tests/cli_test.rs:339-375`) — `PASS`:**
  - Descendant `--base` exits `2` without running the gate or saving a receipt; `--base HEAD` boundary passes.
- **3.1 & 3.2 `scripts/agm-run.sh` (`scripts/agm-run.sh:2, 149, 361, 370`, `tests/run_script_test.rs:321, 735, 841, 1302-1303, 1334-1353`) — `PASS`:**
  - `--task "$N"` removed so `[workflow].require_commit_prefix = true` passes (`commit_prefix_config_does_not_break_runner`); bare `pyright` emitted and covered in `run_script_test.rs`; `COMMIT` log moved after passing gate; header updated to `0.11.1`.
- **4 Docs & CRLF (`CHANGELOG.md`, `README.md`, `README_vi.md`, `docs/AGM-0.4.0-GUIDE.md`) — `CHANGE` (1 broken anchor):**
  - `CHANGELOG.md` stays pure CRLF (`336` CRLF / `0` LF-only), and `README.md`, `README_vi.md`, `CHANGELOG.md`, and `docs/AGM-0.4.0-GUIDE.md` §12.5/12.7 match the new code.
  - **Defect (`docs/AGM-0.4.0-GUIDE.md:4`):** Heading 12 changed to `## 12. agm 0.11.x (Đợt 3)` (`#12-agm-011x-đợt-3`, updated in TOC at line 23), **but line 4 still links to `[§12](#12-agm-0110-đợt-3)`**.
  - **Concrete failing input:** Running `python scripts/lint_harness.py` (the CI harness job) fails on the dead anchor `#12-agm-0110-đợt-3`.
  - **Fix:** Change `#12-agm-0110-đợt-3` to `#12-agm-011x-đợt-3` at `docs/AGM-0.4.0-GUIDE.md:4`. No Round 3 verify needed after this 1-character fix.
