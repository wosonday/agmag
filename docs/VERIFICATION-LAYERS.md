# Verification Layers, Downward Ratchet & Opt-In TLA+ Playbook

Operational reference for pushing defects out of Layer 7 agent prose/review into deterministic Layers 1–6 (inspired by Lauren Tan's AI Engineer framework). The deterministic tooling built around a codebase is the most reliable, token-efficient, vendor-neutral "Factory".

> **Risk-based rule:** The seven layers are complementary tools matched to failure risk, **not seven mandatory gates for every task**. Pure computation, simple CRUD, and UI edits skip Layer 4 completely.

---

## 1. Seven-Layer Map

| Layer | Purpose | Harness & Project Mechanisms |
|---|---|---|
| **1. Codebase shape** | Make invalid states unrepresentable and bad patterns hard to copy | Strict TS/Python/Rust types, `domain/` vs `io/`/`adapters/` boundaries, AST codemods, deleting dead code/legacy APIs, [templates/AGENTS.md](../templates/AGENTS.md) |
| **2. Static analysis** | Catch errors, boundary leaks, and suppressions before code executes | [ESLINT-CI-GUARDRAILS.md](ESLINT-CI-GUARDRAILS.md), `scripts/check_guardrails.py`, typecheckers (`tsc`, `pyright`/`mypy`), unused-export checks (`knip`, `vulture`) |
| **3. Testing** | Prove behavior against real boundaries rather than mocks | Integration/E2E > mock-heavy unit tests, snapshot/property-based/fuzz/mutation tests (Section 4) |
| **4. Formal methods** | Exhaustively explore event interleavings & stuck states | Opt-in small TLA+ / TLC statecharts for payment, queue, retry, workflow, and lock flows (Section 6) |
| **5. Runtime** | Enforce invariants in execution and capture verifiable artifacts | Runtime assertions, boundary schemas, Deterministic Simulation Testing (DST), structured logs/artifacts, feature flags/canary, `agm` guards |
| **6. Feedback loop** | Give agents fast, reproducible, fail-closed signals to self-fix | `lint_harness.py`, `check_guardrails.py`, `templates/check_brief.py`, `templates/check_review.py`, `agm ratchet report`, `agm >= 0.10` multi-language workflow gate / `audit_receipts`, `agm >= 0.11.1` `agm gate run` / `lane_receipts`, Fast vs Full CI gates |
| **7. Agent judgment** | Keep ONLY what Layers 1–6 cannot deterministically decide | Spec soundness, design trade-offs, naming intent, abstraction value, boundary `try/except` justification ([SKILL-ROUTING.md](SKILL-ROUTING.md)) |

---

## 2. Enforcement Map & Gate Integrity Contracts

Every rule in `harness:code-hygiene` ([ESLINT-CI-GUARDRAILS.md](ESLINT-CI-GUARDRAILS.md#21-mandatory-code-hygiene--minimal-tryexcept-contract)) must name a deterministic enforcer or explicitly remain `review` (Layer 7). `lint_harness.py` checks columns 1–2 only and enforces **`RESIDUAL_BUDGET = 3`** (`POLICY009` fails if `review` count exceeds budget; `POLICY010` fails if a referenced `script:<name>` is missing). Column 3 explains scope and target push-down.

<!-- harness:enforcement-map:start -->
| Rule | Enforced by | Residual reason |
|---|---|---|
| `try-except-scope` | `review` | Justification inside allowed I/O or orchestrator modules stays judgment; target path-scoped `domain/**` lint |
| `try-except-in-tests` | `eslint:no-restricted-syntax@tests+script:check_guardrails.py` | Path-scoped ESLint `TryStatement` ban plus `check_guardrails.py --check-test-try` Python AST check |
| `silent-catch-or-bare-except` | `eslint:no-empty+ruff:E722,BLE001` | Deterministic blocking of empty `catch` and bare/blind `except` outside documented boundaries |
| `dead-code-and-unused` | `eslint:no-unused-vars,no-unreachable+ruff:F,ERA+clippy:dead_code` | Local/commented dead code blocked statically; repo-wide unused exports use `knip`/`vulture` |
| `redundant-abstraction` | `review` | Distinguishing speculative pass-through wrappers from justified reuse remains Layer 7 judgment |
| `function-naming-intent` | `review` | Semantic clarity remains Layer 7 judgment; `id-denylist` blocks known generic placeholders |
| `function-naming-consistency` | `eslint:naming-convention+ruff:N+clippy:module_name_repetitions` | Language casing and redundant class/module prefixes checked statically |
| `lint-bypass-directives` | `script:check_guardrails.py+ruff:PGH004,RUF100+clippy:allow_attributes` | Multi-language diff guard blocks TS/JS, Python, and Rust suppressions plus config tampering |
<!-- harness:enforcement-map:end -->

Deterministic gate integrity rules (checked across all workflows, including [DIRECT-MODE.md](DIRECT-MODE.md)):

<!-- harness:verification:start -->
| Rule | Requirement | Scope |
|---|---|---|
| `audit-owner` | `script/CI` | Deterministic tools execute Audit; LLMs only interpret failures afterwards |
| `required-check-skips` | `fail` | Missing required tools in full verification (`HARNESS_REQUIRE_TOOLS=1`) fail rather than silently skipping |
| `comparison-base` | `explicit-valid` | PR base SHA or push `before..after`; invalid or missing base fails closed |
| `gate-inputs` | `code-and-config-bound` | Guardrails run before dependency installation; Audit and review evidence bind exact SHA and config |
| `exceptions` | `trusted-approval` | Config or suppression exceptions require trusted CI/CEO approval, never agent-edited briefs |
| `direct-mode-checks` | `same-deterministic-gates` | Direct Mode drops multi-agent orchestration and independent review, never Layers 1–6 checks |
<!-- harness:verification:end -->

---

## 3. Downward Ratchet (Gardener Loop) & Memory Format

1. **Tag review findings:** Every Blocker in `.agents/reviews/<ID>-<n>.md` carries a `class:` tag from a closed enum (`CODE_HYGIENE` keys plus `spec`, `security`, `scope`, `concurrency`, `other`), validated by [templates/check_review.py](../templates/check_review.py).
2. **Sprint ratchet scan:** At sprint end (alongside `/ponytail-debt`), Claude CEO runs **`agm ratchet report [.agents/reviews] [--threshold 2] [--json]`** as the primary built-in command when `agm >= 0.11.0` is installed (no DB or Python needed), or [templates/ratchet_report.py](../templates/ratchet_report.py) as the standalone / Direct Mode fallback (identical JSON output).
3. **Propose push-down:** When a finding class appears **>= 2 times** (or once with `severity: high` / `critical`), `argon-advisor` writes a `type: pushdown` proposal to `.agents/memory/inbox/<ID>-agy.md` specifying target layer (1–6), deterministic mechanism, negative + positive test cases, and stale Layer 7 prose to retire. Do not ratchet on a single minor occurrence.
4. **Tighten & retire prose:** On an approved `harness/*` task, add the check and tests, update `harness:enforcement-map`, decrement `RESIDUAL_BUDGET`, and remove retired prose from worker prompts and project `AGENTS.md`.
5. **Opt-in memory format for target projects:**
   - `.agents/memory/published/invariants.md`: `- INV-007 · enforced_by: lint:... | test:... | assert:... | tla+test:... | review · <rule>`
   - `.agents/memory/published/gotchas.md`: `- GOT-031 · checked: YYYY-MM-DD · status: open | pushed-down(<mechanism>) · <note>` (`pushed-down` entries collapse to one line; entries with `checked:` older than 14 days must be re-verified before relying on them).

---

## 4. Layer 3 & Layer 5 Guidance (Testing, Runtime Invariants & Gate Tiers)

- **Prefer real boundaries over mocks:** Favor integration, contract, and E2E tests on isolated temp fixtures or real subprocesses over mock-heavy unit suites. Reserve mocks for genuine fault injection (e.g., I/O errors) or external launchers.
- **Paired rejection tests:** Every new lint rule, guard, or invariant check requires both a **violating case** (proving failure) and a **nearby allowed case** (preventing false positives).
- **Advanced techniques (targeted, no blanket quotas):**
  - **Snapshot tests:** stable CLI diagnostics, JSON schemas, or serialized outputs—never snapshot volatile prose.
  - **Property-based & fuzzing:** parsers, round-trip serializers, and state transitions (`hypothesis`, `fast-check`, `proptest`, `cargo-fuzz`, or seeded stdlib fuzzing).
  - **Mutation testing:** scheduled or critical-module checks (`mutmut`, `stryker`, `cargo-mutants`) to catch weak assertions.
- **Runtime invariants & DST (Layer 5):** Promote critical `published/invariants.md` items into runtime assertions (`debug_assert!`, domain preconditions, boundary Zod/Pydantic schemas). For retry, queue, lock, or async state machines, prefer **Deterministic Simulation Testing (DST)** with injected clocks, seeds, and fault injectors over flaky `sleep` tests. Emit machine-readable logs, screenshots, or exit receipts so agents verify actual execution.
- **Fast vs Full Feedback Gates (Layer 6):** Keep a **Fast Gate** (seconds, offline, local feedback loop) for inner coding iterations, and a **Full Gate** (`HARNESS_REQUIRE_TOOLS=1`, real Git/Bash/toolchain integration) before merge/CI. Never report "fast passed" when required full checks were skipped.

---

## 5. Layer 7 Residual Rules (Keep Small & Backed by Evals)

Only these judgment areas legitimately stay in Layer 7:
- Requirement completeness, acceptance criteria, and the "3 worked examples including a failure case" in [BOT-CEO.md](../BOT-CEO.md#41-phân-loại-trước-khi-chạy-tránh-nặng-nề-cho-việc-nhỏ).
- Semantic naming intent (`function-naming-intent`), speculative vs justified abstractions (`redundant-abstraction`), and boundary `try/except` justification (`try-except-scope`).
- High-risk security, concurrency, and schema migration trade-offs.
- Whenever a Layer 7 rule is disputed or inconsistent across models, run a small reproducible eval before adding more prompt text.

### 5.1. Wave Verification

Use `agy` to verify the wave. If `agy` is out of quota or its terminal is non-idle, use Codex as the read-only verifier on the same bundle. Resolve findings and repeat verification rounds until the verifier returns `PASS`. An override requires the user's approval and a written reason in the review record, with evidence the verifier can judge in the next round. See [headless Codex verification](CODEX-ENGINEERING.md#6-headless-verification-with-codex).

---

## 6. Layer 4: Opt-In TLA+ / TLC Statechart Playbook

Inspired by `@poteto` (`pstack v0.15.36` `/statechart` + `/create-formal-verification-skill`). Treat slash commands as optional local patterns: resolve via `skill_refs` only if actually installed in the active CLI.

### 6.1. Applicability Gate

- **Use TLA+ / TLC ONLY for event-ordering, interleaving, retry, or stuck-state risks:** multi-step payments (hold/capture/refund/retry), async message queues (late, duplicate, or out-of-order events), idempotency and job retries, multi-state business workflows (orders, contracts, approvals), and distributed protocols (locks, leases, leader election — see `agmag/docs/tla/` models `BranchesFileLock`, `WorkflowLifecycle`, and `ManagedRotation`).
- **Do NOT use for:** pure computation, simple CRUD, or UI work. In [SKILL-ROUTING.md](SKILL-ROUTING.md#11-task-complexity-scoring-snc-rubric-for-tier-selection), `C = 2` means **assess suitability** (not automatic TLA+); conversely, event-ordering flows can opt in even when `C < 2`.

### 6.2. Six-Step Discipline

1. **Pick a high-consequence flow:** Target a flow where an ordering bug causes money loss, data corruption, or a permanently stuck state.
2. **Plain-language invariants first, then formalize:** Record each rule in `published/invariants.md` with a stable ID (e.g., `never capture twice`, `close only when settled`). Formalize **safety invariants + temporal liveness properties + deadlock expectations**, explicitly stating fairness assumptions and legitimate terminal states (checking deadlock alone does not prove liveness).
3. **Model what the code actually does:** Map TLA+ actions to real code/transaction boundaries—not idealized behavior—and include external faults (partner hold release, TTL expiry, duplicate/late messages, operator job retry). Keep current behavior distinct from proposed fixes.
4. **Keep the model tiny:** 1–2 entities and bounded retries so TLC finishes in seconds, enabling rapid edit-check iteration.
5. **Prove non-vacuity:** Verify key transitions are reachable and deliberately mutate the model so each critical property fails for the intended reason (catching vacuous specs where rules can never trigger).
6. **Reproduce every counterexample as a real test:** Convert each TLC counterexample trace into a failing integration/DST test on real code before claiming a code defect or fixing it. An unreproduced counterexample is only a hypothesis or a model-assumption mismatch.

### 6.3. Execution Receipt & Honesty Constraints

- **Required evidence:** Record code commit SHA, model/config path, TLC version, exact command, state bounds, enabled checks, completion summary, and log path. Missing tooling, timeout, or partial exploration means **incomplete (never green)**.
- **No property gaming:** Never weaken invariants or prune bad reachable states just to get a green TLC run.
- **Scoped claim only:** State *"TLC found no violations in this finite model under these assumptions"*—never *"the application is proven bug-free."*
- **Optional maintenance:** If the modeled flow changes frequently, package the model and TLC command as a repo-local check/skill re-run whenever mapped code, properties, or assumptions change.
