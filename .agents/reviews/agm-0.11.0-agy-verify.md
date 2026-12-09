# AGY Verification Verdict — `verify-0.11.0` (Wave 3 / `v0.11.0`)

Date: 2026-12-09. Reviewer: `agy` (Gemini 4 Neon High, read-only — no `agmag` code edits, no git commands).
Reviewed bundle: `plan.md`, `laneA-task1.diff`, `laneB-task2-3.diff`, `laneC-task4.diff`, `ratchet.rs`, `agm-run.sh`, `12-ceo-2026-12-09-agm-0.10.3.md`, plus `D:\.harnessing\agent-tutorial` harness docs.

---

## (1) D1 `[policy].block_on_stale_quota` vs Quota Rules

**OK** — No conflict with `AGENTS-TUTORIAL.md`, `BOT-CEO.md`, or `HERDR-CORE-BOT.md`.

- **Alignment with fail-closed budget policy:** `AGENTS-TUTORIAL.md:176` states *"Nếu dữ liệu stale hoặc thiếu → không coi là còn hạn mức, nhờ người dùng xác nhận"* (referenced by `BOT-CEO.md:11`). Implementing `[policy].block_on_stale_quota` (`src/config.rs:230,265`, default `false`) scoped to `action == "block"` provider budgets (`src/policy.rs:127-148,160-165`) makes that policy mechanically enforceable for template spawns (`agm spawn`, workflow stage spawns, OpenCode rotations) without breaking existing `0.9.0`/`0.10.3` configs on upgrade.
- **CEO override on `agm-0.11.0-a-1.md` is sound:** Checking `quota_is_stale` before `effective_used_percent` (`src/policy.rs:90-99`) is correct. A passed reset timestamp on an old observation means usage *since* the reset is unknown; treating it as `ProviderQuota::Stale` is the right fail-closed behavior and keeps `provider_percent` unchanged.
- **Stable wait reason verified:** `provider_quota_unknown` (`src/policy.rs:141-144`) returns a fixed message with no age/timestamp, preventing per-tick `workflow_wait` log spam (`tests/workflow_test.rs:414-448`).
- **Exempting managed Claude/Codex successors (`successor_blocked`, `src/policy.rs:167`) is consistent:** Per `docs/CONTEXT-ROTATION.md:50-52` and `AGENTS-TUTORIAL.md:187`, managed rotation hands off an already-running session at 40–50% context to preserve state (not to start new worker spend), and 0.10.3 established that provider-blocked idle rotations wait with no deadline. Blocking them on stale quota would risk stranding live sessions indefinitely.
- **Doc note for Task 5 / harness sync:** Explicitly state the scope split in `docs/AGM-0.4.0-GUIDE.md:503,556` (template spawns block when `block_on_stale_quota = true`, managed Claude/Codex successors intentionally do not) and document the unblock action (`agm quota --refresh` or setting `block_on_stale_quota = false`, as in `plan.md:277`).

---

## (2) D3 `agm ratchet report` Parity vs Closed Class Enum & `VERIFICATION-LAYERS.md §3`

**OK** — Keep `agm ratchet report` as a pure, database-free Rust port of `templates/ratchet_report.py`; do **not** enforce the closed `class:` enum inside `agm ratchet report`. Point `VERIFICATION-LAYERS.md §3` to **both**.

- **Why keep it a pure port (`src/ratchet.rs:38-171`):**
  - Closed-enum validation belongs at the **review/merge gate** (`templates/check_review.py:13-27` and `agm branch set status=ready`), not in the sprint-end aggregator. Projects scanning historical reviews (e.g., `agmag`'s 64 existing reviews) or extending local classes should still aggregate cleanly without exit-2 failures.
  - Exact JSON parity with `D:\.harnessing\agent-tutorial\templates\ratchet_report.py:12-65` ensures scripts parsing `--json` get identical results whether `agm` or the Python template ran.
  - CEO override on `agm-0.11.0-b-1.md` is verified against `templates/ratchet_report.py:13` (`SEVERITY_RE` uses `re.match` without trailing `\b`/`$`, so prefix matching on `high`/`critical` in `src/ratchet.rs:80-85` matches Python behavior). If we tighten `high|critical` to exact word matching or ignore fenced code blocks later, update **both** `ratchet_report.py` and `src/ratchet.rs` together so they never diverge.
  - Also verified Lane B Task 2 (`src/main.rs:1488-1495`): piped JSON for `agm run ls/show` while keeping `start`/`finish`/`cancel`/`prompt`/`check` text-default preserves `scripts/agm-run.sh` parsing (`tests/runs_cli_test.rs:557-568`).
- **How `VERIFICATION-LAYERS.md §3` (`line 58`) should reference it:**
  - Point to **both**, with clear role separation: `agm ratchet report [.agents/reviews] [--threshold 2] [--json]` as the **primary** built-in command in `agm >= 0.11.0` repos (no Python/DB required), and `templates/ratchet_report.py` as the **standalone / Direct Mode fallback** (maintained in exact JSON parity). Mirror this dual pointer in `BOT-CEO.md:119` and `HERDR-CORE-BOT.md:193`.

---

## (3) D4 `scripts/agm-run.sh` Multi-Language Gates vs `ESLINT-CI-GUARDRAILS.md` & `VERIFICATION-LAYERS.md`

**CHANGE** — Lane C (`laneC-task4.diff`, `scripts/agm-run.sh`) has **2 concrete bugs to fix before merging** plus **2 documented scope gaps** against `docs/ESLINT-CI-GUARDRAILS.md` and `docs/VERIFICATION-LAYERS.md`.

### Required changes before merging Lane C
1. **Hardcoded Rust worker prompt in `task_prompt()` (`scripts/agm-run.sh:160-165`):**
   - `scripts/agm-run.sh:162` still hardcodes: `"in the Rust repo at $WT"` and `"Run the gates yourself before finishing: cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test --offline --no-fail-fast"`.
   - On Python, Node, or Go repositories, `agm-run.sh tasks` literally tells the worker it is in a Rust repo and instructs it to run `cargo`!
   - **Fix:** Make `task_prompt()` language-neutral (or render the detected language/gate command / `$GATE_CMD` dynamically) and add a test in `tests/run_script_test.rs` confirming a non-Rust task prompt does not mention Rust/`cargo`.
2. **Node test counter rewards `.only(` (`scripts/agm-run.sh:51`, `tests/run_script_test.rs:293,298`):**
   - `scripts/agm-run.sh:51` uses `pattern='^[[:space:]]*(it|test)(\.only)?\('`.
   - Counting `it.only(` / `test.only(` as valid test growth actively rewards a classic AI test-cheating bug (skipping the rest of the suite so `npm test` passes falsely).
   - **Fix:** Drop `(\.only)?` from `scripts/agm-run.sh:51` (`pattern='^[[:space:]]*(it|test)\('`) and update `tests/run_script_test.rs:293,298` to assert `.only(` is **not** counted toward test growth.

### Scope gaps vs `ESLINT-CI-GUARDRAILS.md` & `VERIFICATION-LAYERS.md` (fix or explicitly document)
3. **Python typecheck, Node `--if-present` silent skips, and `pnpm`/`yarn`:**
   - **Python (`scripts/agm-run.sh:106`):** Runs `ruff check . && ruff format --check . && "$py" -m pytest -q`. Per `docs/ESLINT-CI-GUARDRAILS.md:280,288`, Ruff is **not** a typechecker (`pyright` or `mypy --strict` is required when configured), and Python stdlib repos like `agent-tutorial` use `unittest` rather than `pytest`.
   - **Node (`scripts/agm-run.sh:107`):** `npm run --if-present lint && npm run --if-present typecheck && npm test` silently exits `0` when `lint` or `typecheck` is missing or named differently (e.g. `verify` / `check`), which weakens `VERIFICATION-LAYERS.md:45` (`required-check-skips: fail`). Hardcoding `npm` also ignores `pnpm-lock.yaml` / `yarn.lock` (many Windows repos use `pnpm`).
   - **Recommendation:** Either add lockfile-based PM selection (`pnpm-lock.yaml` → `pnpm`, `yarn.lock` → `yarn`, else `npm`) and optional `pyright`/`mypy` detection when their config markers exist, **or** explicitly document in `scripts/agm-run.sh:310-316` and Task 5 docs that auto-detected gates are a minimal baseline and repos using `pnpm`/`yarn`, `mypy`/`pyright`, `unittest`, or a `verify` script **must pass `--gates` / `GATE_CMD`**.
4. **No lint-bypass / config-tampering guard before auto-commit (`scripts/agm-run.sh:262-278`):**
   - Unlike `agm workflow` (which runs `block_lint_bypass` + config/scope checks), `scripts/agm-run.sh` auto-commits (`:274`) without checking for newly added `eslint-disable`/`@ts-ignore`/`# noqa`/`# type: ignore`/`#[allow]` or lint-config edits (`docs/ESLINT-CI-GUARDRAILS.md:202,281`).
   - **Recommendation:** Document clearly in `scripts/agm-run.sh` usage / `docs/AGM-0.4.0-GUIDE.md` that `agm-run.sh` is an inner worker loop and does **not** replace `scripts/check_guardrails.py` / `agm workflow` / independent review (or pass `scripts/check_guardrails.py` inside `--gates`).
   - *(Minor note: `scripts/agm-run.sh:9` defaults `CODEX_MODEL` to `gpt-6.2-sol`, while `agent-tutorial` docs currently reference `openai/gpt-6.1-sol` — confirm intended default before Task 5 docs.)*

---

## (4) Exact Harness Files & Sections in `D:\.harnessing\agent-tutorial` to Update for `0.10.3 + 0.11.0`

**CHANGE** — Sync these 10 files in `D:\.harnessing\agent-tutorial` once `0.11.0` is released (keep `AGENTS-TUTORIAL.md` `<= 220` lines and run `python -B scripts/lint_harness.py` + `HARNESS_REQUIRE_TOOLS=1 python -B -m unittest discover -s tests -v`):

1. **`docs/AGM-0.4.0-GUIDE.md`** (main changelog & operator guide):
   - Lines `1, 3, 12, 118, 160`: bump current version `0.9.0` → `0.11.0`; add TOC entries for `§13` (`0.10.0–0.10.3`) and `§14` (`0.11.0`).
   - Lines `37, 72–82, 271, 396, 401, 412` (**STALE**): still describe the old `0.4.0–0.9.0` directory lock (`.agents/.runtime/locks/branches`, 60 s stale reclaim, `branches.stale-*`, POSIX micro-gap). Mark as historical (0.4.0–0.9.0) and point to `§13` for the `0.10.2` OS file lock (`BranchesFileLock` / `File::try_lock`, immediate kernel release on crash, non-interlocking between `0.9` dir lock & `0.10+` file lock and between Windows & WSL).
   - Lines `261, 536` (**STALE**): still claim `ready` guard does not read review verdicts or check Audit. Update for `0.10.0+` `[branches].require_verdict`, workflow `audit_receipts`, and `gate_sha`.
   - Lines `444, 459` (**STALE**): still state `block_lint_bypass` is JS/TS-only and `max_review_rounds = 3`. Update for `0.10.0–0.10.1` multi-language guardrails (TS/JS, Python + INI `setup.cfg`/`tox.ini`, Rust, `files_allowed` scope gate schema v11, `strict_brief`, `config_hash`, updated 3 built-in skills).
   - Lines `503, 556` (**STALE**): state stale/missing quota never blocks. Update for `0.11.0` `[policy].block_on_stale_quota` (D1: opt-in for template spawns/workflow stages/OpenCode rotations, NOT managed Claude/Codex `successor_blocked`).
   - Line `530` (**STALE**): `[workflow].regate_after_docs` is **deprecated (no effect in 0.10.3)**; `ready` always requires a gate at HEAD or `.agents/`-only diff since `gate_sha`.
   - Line `571` (**STALE**): states `agm run ls` prints text when piped without `--json`. Update for `0.11.0` D2 (`run ls/show` now print JSON when piped).
   - Add **`§13. agm 0.10.0 – 0.10.3`** (multi-language workflow gate + INI/scope + `strict_brief`, `require_verdict` + `audit_receipts`, `BranchesFileLock`, schema v12 `retire_pending`/`drain_retire`/`retire_manual`/`gate_sha`/`resume --extra-round`, atomic `R1 start()`, `spawn_wait_max_min = 30`, `waiting_idle`, deprecated `regate_after_docs`, 3 verified TLA+ models) and **`§14. agm 0.11.0`** (`block_on_stale_quota`, piped JSON `run ls/show`, `agm ratchet report`, `agm-run.sh` multi-language gates).
2. **`AGENTS-TUTORIAL.md`** *(must stay `<= 220` lines; currently 216)*:
   - Lines `7, 184, 212`: bump `0.9.0` → `0.11.0`; briefly mention `agm ratchet report`.
   - Line `202` (**STALE**): still states guard *"không đọc verdict và không kiểm Audit"*. Update to reflect `agm >= 0.10.x` `[branches].require_verdict` + workflow `audit_receipts` (`gate_sha`), while noting manual non-workflow lanes still check verdict/Audit via `templates/check_review.py` + `scripts/check_guardrails.py`.
3. **`BOT-CEO.md`**:
   - Lines `3, 80`: bump `0.9.0` → `0.11.0`.
   - Line `92` (**STALE**): still describes old directory lock `.agents/.runtime/locks/branches` with 60 s reclaim → update to `0.10.2+` OS file lock (no 60 s reclaim; Windows/WSL do not interlock).
   - Lines `93, 115` (**STALE**): narrow the *"chưa tự đọc verdict/Audit"* note to manual non-workflow lanes (or when `require_verdict = false`).
   - Line `112`: note `agm workflow submit` validates Brief/SNC when `[workflow].strict_brief = true`.
   - Line `119`: cite `agm ratchet report` alongside `templates/ratchet_report.py`.
4. **`HERDR-CORE-BOT.md`**:
   - Lines `3, 14, 313`: bump `0.9.0` → `0.11.0`; add `agm ratchet report` and `agm workflow resume <ID> --extra-round` to §1.1 (`line 14`).
   - Lines `49–59` (`[policy]` example): optionally list `spawn_wait_max_min = 30` and `block_on_stale_quota = false`.
   - Line `193` (`argon-advisor.md`): mention `agm ratchet report` alongside `templates/ratchet_report.py`.
5. **`docs/VERIFICATION-LAYERS.md`**:
   - Line `19` (§1 table Layer 6): add `agm ratchet report` and `agm >= 0.10` multi-language workflow gate / `audit_receipts`.
   - Line `58` (§3 step 2): point to `agm ratchet report` (primary in `agm >= 0.11.0`) + `templates/ratchet_report.py` (standalone fallback).
   - Line `103` (§6.1): optionally cite `agmag/docs/tla/` (`BranchesFileLock`, `WorkflowLifecycle`, `ManagedRotation`) as verified reference models.
6. **`docs/COPILOT-GIT.md`**:
   - Line `35` (**STALE**): remove *"it reclaims locks older than 60 s"* → update to `agm >= 0.10.2` OS file lock (automatic kernel release on crash).
7. **`docs/CONTEXT-ROTATION.md`**:
   - Lines `17, 50–52`: document `0.10.3` `[policy].spawn_wait_max_min = 30` (`needs_attention`, source kept live), `waiting_idle` inbox warning for non-idle pending sources, and that provider-blocked idle rotation waits without a deadline (and is exempt from `0.11.0` `block_on_stale_quota`).
8. **`docs/README.md`**:
   - Lines `22, 36`: bump `0.9.0` → `0.11.0`.
9. **`docs/CODEX-ENGINEERING.md` (`line 24`) & `docs/WINDOWS-AGENT-RUNTIME.md` (`line 18`)**:
   - Update `AGM 0.9.0` → `AGM 0.9.0+` (and in `WINDOWS-AGENT-RUNTIME.md` note `0.11.0` piped JSON for `agm run ls/show` + WSL/Windows file locks do not interlock across `/mnt/c`).
10. **`docs/superpowers/specs/2026-12-08-agm-ready-verdict-and-lock-spec.md`** (`line 3`):
    - Update status header from *"Upstream proposal only"* to *"Implemented upstream in `agmag` v0.10.0–v0.10.3 (`require_verdict`, workflow `audit_receipts`, `BranchesFileLock`); manual-lane receipt deferred to v0.11.1"*.

*(Note: `harness:*` contract tables in `scripts/harness_routing.py` do not need breaking edits; `templates/ratchet_report.py` stays for standalone repos.)*
