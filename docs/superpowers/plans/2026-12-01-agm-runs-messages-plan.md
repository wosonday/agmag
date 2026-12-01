# agm 0.9.0 — headless runs, English message kinds, old-message hiding and pruning — implementation plan

> For the implementing agent: work task by task in the order below. Each task is one commit on
> `feat/agm-runs-messages`. Write the listed failing tests first, run them and watch them fail, implement, then run
> the gates. Do not start a task whose dependencies are not merged and green. Steps use checkbox (`- [ ]`) syntax.

**Prerequisite:** branch `feat/agm-runs-messages` from `feat/tui-ux` at `ba7d83c` (agm 0.8.2) or later;
`cargo run --offline -- --version` prints `agm 0.8.2`.

**Goal:** agm 0.9.0 — a durable record per headless run (`agm run …`, party `run:<id>`, `AGM_RUN_ID`), authoritative
run outcomes in Messages/inbox, a maintained runner `scripts/agm-run.sh`, English message kinds stored in the
database, old messages hidden in the TUI and prunable with `agm messages prune`.

**Design (normative):** `docs/superpowers/specs/2026-12-01-agm-runs-messages-design.md`. Where this plan and the
design disagree, the design wins; report the conflict in the commit message. Implement the "Calls made by the author"
as written.

**Tech stack:** Rust 2024, rusqlite (bundled SQLite with FTS5), clap 4, serde/serde_json, ratatui 0.30, tempfile (dev).
Bash for the runner script. No new crate.

**How to run this plan:** with the existing ad hoc runner (`run_tasks.sh`), not with `scripts/agm-run.sh`: the
installed agm is 0.8.x and cannot attribute runs yet (design, call 18). Task 14 (release) has no test growth: run it
with `NOTEST="14"`.

## Global constraints (apply to every task)

- No new dependency; `Cargo.toml` dependency tables unchanged (only `version`, in Task 14). Must build `--offline`.
- After every task, all three must pass from the worktree root:
  ```
  cargo fmt --check
  cargo clippy --all-targets -- -D warnings
  cargo test --offline --no-fail-fast
  ```
- Never weaken `actions::authorize`, `actions::require_human`, `detect_caller` or MCP `restricted_role`; only add
  restrictions. Add no call to `Hc::kill`, `Hc::interrupt`, `actions::kill`, `actions::interrupt`,
  `execute_cleanup_batch`, and no process spawning in `src/` for runs (the script launches workers).
- A message from or to `run:<n>` is never passed to `Hc::send`.
- `agm tui --plain` keeps working; the full-screen mouse stays navigation-only (the existing tests
  `overview_mouse_never_dispatches_or_confirms` and `overview_mouse_never_confirms_a_popup` stay green unchanged).
- Line endings: new files LF. `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are CRLF and must stay CRLF; every other
  touched file is LF. Check `git ls-files --eol <changed files>`; `git diff --stat` must show no whole-file rewrite.
  If you edit with a script, write with `newline=''` (Python) or use an editor that keeps endings.
- Existing tests stay green. A test may be changed only where the task says so; list every modified existing test
  in the commit message with one line of reason.
- Commit message: `feat(runs): task N - <title>` (release: `chore(release): agm 0.9.0`); end with the attribution
  line your session requires.
- Worker tiers: `cheap` = free OpenCode model (small, local, low-risk); `codex` = schema/migration, authorization,
  MCP, workflow engine, TUI state. If a `cheap` task fails its gates twice, hand it to `codex`.

## Review focus

1. Task 1/2: every reader of a stored kind goes through `canonical_kind`; the engine still advances on Vietnamese
   rows written by an old daemon; `agm send --type REPORT` works from the CLI.
2. Task 3: the v9 step is idempotent; FTS `integrity-check` passes after the kind rewrite; only `source = 'message'`
   inbox rows change.
3. Task 5: no `Hc::send` for run parties; inbox only for QUESTION/BLOCKED to `user`; a finished run cannot send.
4. Task 7: any non-empty `AGM_RUN_ID` → allowlist + `Agent`; `authorize` refuses run callers for every target; MCP
   run callers are `worker`; test helpers strip `AGM_RUN_ID`.
5. Task 11: prune is user-only with a typed `y`, keeps open inbox items and messages of running runs / active
   workflow tasks, keeps FTS consistent.
6. Task 12: the script never exports `AGM_RUN_ID` to itself, always finishes a run it started (trap), and reproduces
   the ad hoc runner's gates and test-growth rule.

## Task overview

| # | Title | Tier | Depends on | Files (main) |
|---|---|---|---|---|
| 1 | Kind readers accept English and Vietnamese | codex | — | `src/actions.rs`, `src/workflow/engine.rs`, `src/history.rs`, `tests/actions_test.rs`, `tests/workflow_test.rs`, `tests/history_test.rs` |
| 2 | English kinds are canonical for every writer | codex | 1 | `src/actions.rs`, `src/mcp.rs`, `src/dashboard.rs`, `src/board/state.rs`, `src/board/view.rs`, `src/workflow/{engine,meta}.rs`, `src/policy.rs`, `src/rotation.rs`, `src/main.rs`, `assets/skills/*/SKILL.md`, tests |
| 3 | Schema v9: headless runs, `messages.run_id`, kind migration | codex | 1 | `src/store/mod.rs`, `src/store/runs.rs` (new), `src/store/schema_v9.sql` (new), `tests/runs_store_test.rs` (new) |
| 4 | Run domain logic | codex | 3 | `src/runs.rs` (new), `src/lib.rs`, `tests/runs_test.rs` (new) |
| 5 | Sending from and to runs | codex | 2, 4 | `src/actions.rs`, `src/runs.rs`, `tests/runs_test.rs`, `tests/actions_test.rs` |
| 6 | `agm run` CLI | codex | 5 | `src/main.rs` (CRLF), `src/ops.rs`, `tests/runs_cli_test.rs` (new) |
| 7 | Run callers: allowlist, caller, authorize, MCP | codex | 6 | `src/main.rs`, `src/ops.rs`, `src/actions.rs`, `tests/runs_cli_test.rs`, `tests/cli_test.rs`, `tests/board_runtime_test.rs`, `tests/mcp_test.rs`, `tests/actions_test.rs` |
| 8 | Messages window: config, snapshot, `--plain` | cheap | 2, 3 | `src/config.rs`, `src/dashboard.rs`, `src/board/app.rs`, `src/board/global.rs`, `tests/dashboard_test.rs`, `tests/config_test.rs` |
| 9 | Full-screen hiding: notice, `a`, `msgs` | codex | 8 | `src/board/global_view.rs`, `src/board/global.rs`, `src/board/appcmd.rs`, `src/board/app.rs`, `tests/global_view_test.rs` |
| 10 | Runs in the Workflows section, `run` TUI command | cheap | 4, 9 | `src/dashboard.rs`, `src/tui_cmd.rs`, `tests/dashboard_test.rs` |
| 11 | `agm messages prune` | codex | 3, 7 | `src/store/runs.rs`, `src/history.rs`, `src/main.rs`, `src/ops.rs`, `tests/prune_test.rs` (new), `tests/runs_cli_test.rs` |
| 12 | `scripts/agm-run.sh` | codex | 6, 7 | `scripts/agm-run.sh` (new), `tests/run_script_test.rs` (new) |
| 13 | Docs: English kinds, runs, pruning | cheap | 2, 11, 12 | harness docs, READMEs, `docs/AGM-0.4.0-GUIDE.md`, `tests/docs_kinds_test.rs` (new) |
| 14 | Release 0.9.0 | cheap | all | `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md` (CRLF), `README.md`, `README_vi.md` |

**Order.** Sequential 1 → 14 on one branch (the automated runner runs one task at a time). With separate worktrees
these pairs are file-disjoint and may run in parallel: 3 ∥ 2 (both after 1), 8 ∥ 4–7 (after 2 and 3). Tasks 6, 7
and 11 all edit `src/main.rs`: strictly sequential.

---

### Task 1: Kind readers accept English and Vietnamese

**Tier:** codex. **Files:** modify `src/actions.rs`, `src/workflow/engine.rs`, `src/history.rs`; extend
`tests/actions_test.rs`, `tests/workflow_test.rs`, `tests/history_test.rs`. Writers keep storing Vietnamese in this
task; no existing test changes.

- [ ] **Tests first:**
  - `tests/actions_test.rs::canonical_kind_accepts_both_spellings`: for each pair in `LEGACY_KINDS`,
    `canonical_kind(en) == Some(en)`, `canonical_kind(&en.to_lowercase()) == Some(en)`, `canonical_kind(vi) ==
    Some(en)`, `canonical_kind(&format!("  {vi} ")) == Some(en)`; `canonical_kind("REPORTING")`, `""`, `"BÁO"` are
    `None`. `kind_aliases("FAIL") == ["FAIL", "CHƯA ĐẠT"]`; `kind_to_english("CHƯA ĐẠT") == "FAIL"`,
    `kind_to_english("other") == "other"`.
  - `tests/actions_test.rs::done_kind_filter_matches_either_spelling`: open inbox items with kind `BÁO CÁO` and
    `REPORT`; `dismiss_done` with filter kind from `normalize_done_kind("report")` dismisses both.
  - `tests/workflow_test.rs::worker_report_in_english_moves_to_gate` and
    `reviewer_fail_in_english_requeues_worker`: copies of `report_moves_to_gate_and_pass_spawns_reviewer` and of the
    first `stage_message(&f.store, "t2", "CHƯA ĐẠT", …)` test, sending `REPORT` / `PASS` / `FAIL` instead; same
    assertions.
  - `tests/workflow_test.rs::queued_review_verdict_accepts_english_fail`: as the existing test around line 2717
    (`verdict_id = stage_message(.., "CHƯA ĐẠT", ..)`) with `FAIL`.
  - `tests/history_test.rs::kind_filter_matches_both_spellings`: messages with kinds `BÁO CÁO` and `REPORT`;
    `--kind REPORT`, `--kind report` and `--kind "BÁO CÁO"` each return both.
- [ ] **Implement:**
  - `src/actions.rs`: `pub const LEGACY_KINDS: [(&str, &str); 7]` = `("ASSIGN", "GIAO")`, `("REPORT", "BÁO CÁO")`,
    `("ERROR", "LỖI")`, `("QUESTION", "HỎI")`, `("BLOCKED", "CHẶN")`, `("PASS", "ĐẠT")`, `("FAIL", "CHƯA ĐẠT")`.
    `pub fn canonical_kind(input: &str) -> Option<&'static str>` (trim; English by `eq_ignore_ascii_case`;
    Vietnamese by equality with the input or with `input.to_uppercase()`). `pub fn kind_aliases(canonical: &str) ->
    Vec<&'static str>` (`[en, vi]`, empty for unknown). `kind_to_english(stored)` =
    `canonical_kind(stored).unwrap_or(stored)`. `kind_from_english` and `KINDS_EN` stay for now (Task 2 removes them).
    `done_item_matches_filters` compares `canonical_kind` of both sides.
  - `src/workflow/engine.rs` `advance_stage`: match on `(stage.as_str(), canonical_kind(&message.kind)
    .unwrap_or(""))` with English arms (`"QUESTION" | "BLOCKED"`, `"REPORT" | "PASS" | "ERROR"`, `"PASS"`, `"FAIL"`,
    docs `"REPORT" | "PASS"`). `is_queued_review_verdict`: `kind IN ('FAIL', 'CHƯA ĐẠT')`.
  - `src/history.rs`: the `--kind` filter binds every spelling from `kind_aliases(canonical_kind(k))`
    (`kind IN (?, ?)`); an unknown kind keeps today's single-value bind.
- [ ] **Verify:** `cargo test --offline --test actions_test --test workflow_test --test history_test`, then the gates.
- **Done:** readers tolerate both spellings, writers unchanged, gates green.

### Task 2: English kinds are canonical for every writer

**Tier:** codex. **Files:** `src/actions.rs`, `src/mcp.rs`, `src/dashboard.rs`, `src/board/state.rs`,
`src/board/view.rs`, `src/board/global_view.rs`, `src/board/flows.rs`, `src/project_render.rs`,
`src/workflow/engine.rs`, `src/workflow/meta.rs`, `src/policy.rs`, `src/rotation.rs`, `src/main.rs` (CRLF),
`assets/skills/agm-worker-protocol/SKILL.md`, `assets/skills/agm-reviewer-protocol/SKILL.md`; tests as listed.

- [ ] **Tests first:**
  - `tests/cli_test.rs::cli_send_accepts_english_and_stores_it`: `agm send user --type REPORT hello` (temp
    `AGM_HOME`, `HC_TERMINAL_ID=t5`) succeeds; `agm inbox --json` shows kind `REPORT` and text `[REPORT] hello`;
    `--type "BÁO CÁO"` also stores `REPORT`; `--type NOPE` fails listing the English names.
  - `tests/actions_test.rs::send_stores_canonical_kind`: `actions::send` with `GIAO`, `assign`, `ASSIGN` → stored
    `ASSIGN`; forwarded hc text starts `[ASSIGN]`.
  - `tests/workflow_meta_test.rs::briefs_use_english_kinds`: worker/reviewer/docs briefs contain `--type REPORT`,
    `--type PASS`, `--type FAIL`, `--type QUESTION` and no Vietnamese code.
  - `tests/skills_test.rs::builtin_skills_teach_english_kinds`: the two built-in SKILL.md texts contain `--type
    REPORT` (worker) and `--type PASS` / `--type FAIL` (reviewer) and none of the seven Vietnamese codes.
- [ ] **Implement:**
  - `actions::KINDS` = `["ASSIGN", "REPORT", "ERROR", "QUESTION", "BLOCKED", "PASS", "FAIL"]`; remove `KINDS_EN`
    and `kind_from_english` (callers: `dashboard.rs` help/usage/`split_kind`, `board/state.rs` compose cycle and
    default, `board/view.rs` compose label, `mcp.rs`, `history.rs`). `actions::send` validates with `canonical_kind`
    and stores the canonical name; the error lists the English names. `normalize_done_kind` returns the canonical name.
  - `dashboard::split_kind`: English word first (via `canonical_kind`), then the multi-word Vietnamese codes from
    `LEGACY_KINDS` (longest first); returns the canonical name.
  - Writers: `engine.rs` (`CHƯA ĐẠT` → `FAIL`, `LỖI` → `ERROR`, `ĐẠT` → `PASS`), `meta.rs` briefs
    (`--type REPORT`, `--type PASS`, `--type FAIL`, `--type QUESTION`, no quotes needed), `policy.rs` (`ERROR`),
    `rotation.rs` (`[GIAO]` → `[ASSIGN]` in both prompts), `mcp.rs` (`agm_send` uses `canonical_kind`; description:
    "Kinds: ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL (Vietnamese codes of agm < 0.9 are also accepted)."),
    the two SKILL.md files.
  - `src/main.rs` `Send` doc comment: "Send a structured message: ASSIGN, REPORT, ERROR, QUESTION, BLOCKED, PASS,
    FAIL (the Vietnamese codes of agm < 0.9 are still accepted). Use destination `user` for the inbox"; `--type`
    help "Message kind (see command help)"; `Done --kind` help "Filter by message kind (English or legacy code)".
    Keep CRLF.
  - Update the existing tests that **assert** a stored, forwarded or help-text Vietnamese code (inputs that merely
    feed a Vietnamese code stay: they now cover the legacy-input path). Known: `cli_test.rs`
    `cli_send_help_explains_existing_message_codes` (assert the English list), the inbox text assertion
    `[HỎI] [ID a] …` → `[QUESTION] [ID a] …`; `actions_test.rs` forwarded text `[GIAO] [ID a] từ codex-mgr…` →
    `[ASSIGN] …`, the `[HỎI] [ID a]` inbox text; `mcp_test.rs` `sc["kind"]` `BÁO CÁO` → `REPORT`, `HỎI` →
    `QUESTION`; `workflow_test.rs` `[CHƯA ĐẠT] [ID abc]` → `[FAIL] [ID abc]`, `[ĐẠT] [ID abc]` → `[PASS] [ID abc]`,
    `feedback.kind == "CHƯA ĐẠT"` → `"FAIL"`; `dashboard_test.rs` `KINDS_EN` pairs → `LEGACY_KINDS`, `send(...)`
    expectations → English; `board/state.rs` unit test `KINDS_EN[1].1 == "BÁO CÁO"` → `KINDS[1] == "REPORT"`.
    Run the suite once after the change and fix exactly the failing assertions.
- [ ] **Verify:** `cargo test --offline --test cli_test --test actions_test --test mcp_test --test workflow_test
  --test dashboard_test`, then the gates; `git ls-files --eol src/main.rs` stays `i/crlf`.
- **Done:** every writer stores English, Vietnamese input still works, gates green.

### Task 3: Schema v9: headless runs, `messages.run_id`, kind migration

**Tier:** codex. **Files:** create `src/store/schema_v9.sql`, `src/store/runs.rs`, `tests/runs_store_test.rs`;
modify `src/store/mod.rs` (`mod runs; pub use runs::{HeadlessRun, NewRun, RunFilter, RunFinish};`,
`SCHEMA_VERSION = 9`, the `version < 9` step).

- [ ] **Tests first** (`tests/runs_store_test.rs`):
  - `v8_database_migrates_kinds_and_keeps_fts`: open a `Store` on a temp file; insert through `conn()` messages
    with every Vietnamese code (one with text `needle-abc`), inbox rows `source='message'` kind `HỎI` text
    `[HỎI] [ID a] q?` (one resolved, one open) and a `source='request'` row kind `kill`; drop
    `headless_runs`, set `PRAGMA user_version = 8`; drop the store; reopen. Assert `user_version = 9`, every message
    kind English, the inbox texts `[QUESTION] [ID a] q?`, kinds `QUESTION`, the request row unchanged,
    `messages_fts` `integrity-check` passes (`INSERT INTO messages_fts(messages_fts, rank) VALUES
    ('integrity-check', 1)`), `SELECT rowid FROM messages_fts WHERE messages_fts MATCH '"REPORT"'` finds the
    REPORT row and `MATCH '"needle-abc"'` still finds its row.
  - `v9_step_is_idempotent`: set `user_version = 8` on a fresh v9 database and reopen twice: no error, one
    `run_id` column, row counts unchanged.
  - `insert_and_finish_run`: `insert_run(&NewRun{…}, now)` returns an id; `run(id)` round-trips every field with
    status `running`; `finish_run(id, &RunFinish{status: "done", …}, later)` is `true` once and `false` the second
    time; `runs(&RunFilter{batch: Some(..), ..})` filters; `RunFilter::default()` returns running + finished within
    24h of `now`, newest first.
  - `run_messages_round_trip`: `add_run_message(&MessageRow{…}, id)` then `messages_for_run(id)` returns it, oldest
    first; `messages(10)` still sees it.
- [ ] **Implement:**
  - `schema_v9.sql`: the `headless_runs` table and the three indexes from the design (`idx_headless_runs_status`,
    `idx_headless_runs_batch`, `idx_messages_ts`).
  - `version < 9` step in `Store::initialize`: `execute_batch(schema_v9.sql)`; `add_column_if_missing(&conn,
    "messages", "run_id", "INTEGER")`; `CREATE INDEX IF NOT EXISTS idx_messages_run ON messages(run_id)`;
    `migrate_kinds_to_english(&conn)` (private fn in `store/runs.rs`, statements built from
    `crate::actions::LEGACY_KINDS`, parameters bound, as in the design: messages, then inbox text prefix for
    `source = 'message'`, then inbox kind); `PRAGMA user_version = 9`.
  - `src/store/runs.rs`: `#[derive(Debug, Clone, Default, PartialEq, Serialize)] pub struct HeadlessRun` with one
    field per column (`id: i64`, `tool: String`, `model: Option<String>`, `worktree: String`, `plan`, `task`,
    `title`, `batch: Option<String>`, `parent: String`, `retake_of: Option<i64>`, `prompt: String`,
    `log_path: Option<String>`, `status: String`, `reason: Option<String>`, `exit_code: Option<i64>`,
    `commit_sha: Option<String>`, `tests_before: Option<i64>`, `tests_after: Option<i64>`, `detail: Option<String>`,
    `started_ms: i64`, `finished_ms: Option<i64>`, `updated_ms: i64`); `pub struct NewRun` (the start fields);
    `pub struct RunFinish { status, reason, exit_code, commit_sha, tests_before, tests_after, detail }`;
    `pub struct RunFilter { all: bool, batch: Option<String>, task: Option<String>, limit: usize, now_ms: i64 }`.
    Store methods: `insert_run(&self, r: &NewRun, now: i64) -> Result<i64>`, `run(&self, id: i64) ->
    Result<Option<HeadlessRun>>`, `runs(&self, f: &RunFilter) -> Result<Vec<HeadlessRun>>`, `finish_run(&self, id:
    i64, f: &RunFinish, now: i64) -> Result<bool>` (`UPDATE … WHERE id = ?1 AND status = 'running'`),
    `add_run_message(&self, m: &MessageRow, run_id: i64) -> Result<i64>`, `messages_for_run(&self, run_id: i64) ->
    Result<Vec<MessageRow>>`.
- [ ] **Verify:** `cargo test --offline --test runs_store_test --test store_test --test store_v2_test`, then the
  gates.
- **Done:** schema v9, migration idempotent, store API tested, gates green.

### Task 4: Run domain logic

**Tier:** codex. **Files:** create `src/runs.rs`, `tests/runs_test.rs`; modify `src/lib.rs` (`pub mod runs;`).

- [ ] **Tests first** (`tests/runs_test.rs`, in-memory store):
  - `parse_run_party_and_env`: `parse_run_party("run:12") == Some(12)`; `"run:"`, `"run:x"`, `"RUN:1"`, `"12"`,
    `"run:-1"` → `None`; `parse_run_env("12") == Some(12)`, `parse_run_env(" run:7 ") == Some(7)`,
    `parse_run_env("abc") == None`; `run_party(5) == "run:5"`.
  - `start_records_assign_from_parent`: `start(&store, req, "t1q", now)` → run `running`, parent `t1q`; one message
    `t1q → run:<id>`, kind `ASSIGN`, status `recorded`, `run_id = id`, text contains the title, `codex/gpt-6.2-sol`
    and `agm run show <id>`. Rejected: unknown tool, empty worktree, empty prompt, prompt > 64 KiB.
  - `retake_copies_and_appends_note`: start A; `start` with `retake_of: Some(a), note: Some("use X")` and only the
    tool given → worktree/plan/task/title/model copied, prompt = A's prompt + `"\n\nUser note (retake of run:A):
    use X"`, `retake_of = A`; retake of an unknown id fails.
  - `finish_done_reports_to_parent`: finish `done` with commit `3f2a9c1d` and tests `412:418` → message from
    `agm-run` to `t1q`, kind `REPORT`, text contains `run:<id>`, `committed 3f2a9c1`, `412→418`; no inbox item.
  - `finish_failed_reports_error_with_tail`: detail of 100 lines → ERROR text has the reason and only the last 15
    lines, ≤ 1200 chars; stored `detail` ≤ 4000 chars.
  - `finish_stop_opens_one_blocked_item`: finish `failed` with `stop: true` → one inbox item, source `message`,
    kind `BLOCKED`, terminal `run:<id>`, text starts `[BLOCKED]` and contains `STOP` and
    `scripts/agm-run.sh retake <id>`.
  - `finish_twice_fails` and `finish_rejects_unknown_status_or_reason`.
  - `asked_detects_question_or_blocked`: a message from `run:<id>` with kind `QUESTION` → `asked == true`.
  - `batch_cancel_flag`: `cancel_batch(&store, "b1", now)` then `batch_cancelled(&store, "b1") == true`, `"b2"`
    false.
  - `show_text_contains_prompt_and_hint`: `show_text` contains the full prompt, every message line and
    `scripts/agm-run.sh retake <id>`; `ls_text` marks a run started 3 h ago and still running as `stale?`.
- [ ] **Implement** `src/runs.rs` (`//!` "Headless runs (opencode run / codex exec / copilot -p): records, identity
  and outcomes. No process control."):
  `pub const RUN_ENV: &str = "AGM_RUN_ID"; pub const RUN_ACTOR: &str = "agm-run"; pub const TOOLS: [&str; 4] =
  ["opencode", "codex", "copilot", "other"]; pub const REASONS: [&str; 7] = ["gates", "no_changes", "no_tests",
  "exit", "timeout", "question", "cancelled"]; pub const MAX_PROMPT: usize = 65_536; pub const STALE_AFTER_MS: i64 =
  7_200_000;` `pub fn parse_run_party(s: &str) -> Option<i64>`, `pub fn parse_run_env(s: &str) -> Option<i64>`,
  `pub fn run_party(id: i64) -> String`, `pub struct StartReq { tool, model, worktree, plan, task, title, batch,
  prompt, log_path, retake_of: Option<i64>, note: Option<String> }` (all `Option<String>` except `tool: String`,
  `retake_of`), `pub fn start(store: &Store, req: StartReq, parent: &str, now: i64) -> Result<HeadlessRun>`,
  `pub struct FinishReq { status: String, reason: Option<String>, exit_code: Option<i64>, commit: Option<String>,
  tests: Option<(i64, i64)>, detail: Option<String>, stop: bool }`, `pub fn finish(store: &Store, id: i64, req:
  &FinishReq, now: i64) -> Result<HeadlessRun>`, `pub fn outcome(run: &HeadlessRun, req: &FinishReq) -> (&'static
  str, String)`, `pub fn tail(text: &str, max_lines: usize, max_chars: usize) -> String`, `pub fn asked(store:
  &Store, id: i64) -> Result<bool>`, `pub fn cancel_batch(store: &Store, batch: &str, now: i64) -> Result<()>`,
  `pub fn batch_cancelled(store: &Store, batch: &str) -> Result<bool>` (settings key `run_cancel:<batch>`),
  `pub fn ls_text(runs: &[HeadlessRun], now: i64) -> String`, `pub fn show_text(store: &Store, id: i64, now: i64)
  -> Result<String>`. Recorded messages use `Store::add_run_message` with status `recorded`; the STOP item uses
  `Store::open_inbox(Some("run:<id>"), "message", Some("BLOCKED"), &format_message(..., true), now)`.
- [ ] **Verify:** `cargo test --offline --test runs_test`, then the gates.
- **Done:** run lifecycle and texts tested without any CLI, gates green.

### Task 5: Sending from and to runs

**Tier:** codex. **Files:** modify `src/actions.rs` (`send`, `reply`), `src/runs.rs` (`send_from_run`,
`record_to_run`); extend `tests/runs_test.rs`, `tests/actions_test.rs`.

- [ ] **Tests first** (a recording fake `Hc` that fails the test on any `send`):
  - `runs_test.rs::run_report_to_parent_is_recorded_only`: running run with parent `t1q`; `actions::send(&store,
    &hc, "run:<id>", "parent", "report", None, "done", now)` → row `run:<id> → t1q`, kind `REPORT`, status
    `recorded`, task = the run's task, `messages_for_run` has it; hc got no call; no inbox item.
  - `run_question_to_user_opens_inbox`: kind `QUESTION` to `user` → status `inbox`, one inbox item with terminal
    `run:<id>`; kind `REPORT` to `user` → status `recorded`, no inbox item.
  - `run_send_to_other_terminal_is_not_typed`: `to = "t9"` → recorded, no hc call.
  - `finished_or_unknown_run_cannot_send` and `malformed_run_sender_fails` (`from = "run:x"`).
  - `message_to_run_is_recorded`: `actions::send(.., "t1q", "run:<id>", "ASSIGN", ..)` → recorded with `run_id`,
    no hc call.
  - `actions_test.rs::parent_outside_run_fails`: `to = "parent"` from `t1` → error mentioning `headless run`.
  - `actions_test.rs::reply_to_run_item_is_refused_with_hint`: inbox item terminal `run:3` → `reply` fails with
    text containing `retake 3`; hc got no call; the item stays open.
- [ ] **Implement:** at the top of `actions::send`, after kind normalisation: sender starting with `run:` →
  `runs::send_from_run(store, id, to, kind, task, text, now)` (error if it does not parse); `to == "parent"` →
  error; `to` parsing as a run party → `runs::record_to_run(store, from, id, kind, task, text, now)`. In
  `runs.rs`: `pub const RUN_INBOX_KINDS: [&str; 2] = ["QUESTION", "BLOCKED"]`, `send_from_run` and
  `record_to_run` as in the design (status `recorded`/`inbox`, `run_id` set, body from `actions::format_message`).
  `actions::reply`: terminal starting with `run:` → bail before any hc call with "<term> is a headless run and
  cannot read replies; re-dispatch it with your answer: scripts/agm-run.sh retake <n> --note \"…\"".
- [ ] **Verify:** `cargo test --offline --test runs_test --test actions_test`, then the gates.
- **Done:** run parties never reach hc, inbox policy enforced, gates green.

### Task 6: `agm run` CLI

**Tier:** codex. **Files:** modify `src/main.rs` (CRLF: `Cmd::Run { cmd: RunCmd }`, dispatch), `src/ops.rs`
(`run_start`, `run_finish`, `run_ls`, `run_show`, `run_prompt`, `run_cancel`, `run_check`); create
`tests/runs_cli_test.rs`.

- [ ] **Tests first** (`tests/runs_cli_test.rs`, own `agm_env` helper copied from `cli_test.rs` that also
  `env_remove("AGM_RUN_ID")`):
  - `start_prints_id_and_show_prints_prompt`: `agm run start --tool codex --model gpt-6.2-sol --worktree <tmp>
    --title "Task 3: x" --task 3 --batch b1 --prompt-file p.txt --json` (with `HC_TERMINAL_ID=t1q`) → `{"id": 1,
    "run": "run:1"}`; `agm run show 1` prints the prompt and `t1q`; `--json` has `"asked": false` and a `messages`
    array; `agm run prompt 1 --note hi` prints the prompt then `User note (retake of run:1): hi`.
  - `finish_and_ls`: `agm run finish 1 --status done --commit abc1234 --tests 10:12` succeeds; second finish exits
    non-zero; `agm run ls --json` lists it; `--batch other` lists nothing; `--status bogus` and `--tests 10` fail.
  - `finish_detail_file_and_stop`: `--status failed --reason gates --detail-file gates.log --stop` → `agm inbox
    --json` has one BLOCKED item.
  - `cancel_and_check`: `agm run check --batch b1` prints `active`; after `agm run cancel --batch b1` prints
    `cancelled`.
  - `retake_cli`: `agm run start --retake-of 1 --note "use X" --json` → id 2; `agm run show 2 --json` has
    `retake_of: 1`.
- [ ] **Implement:** `RunCmd::{Start {tool, model, worktree, prompt, prompt_file, task, title, plan, batch, log,
  retake_of, note}, Finish {id, status, reason, exit, commit, tests, detail, detail_file, stop}, Ls {all, batch,
  task, limit}, Show {id}, Prompt {id, note}, Cancel {batch}, Check {batch}}` with English doc comments (the
  `cli_test` help check requires ASCII prose and "Print JSON" for `--json`). `--prompt` and `--prompt-file`
  conflict; one is required unless `--retake-of`. `--tests` parses `B:A`. Parent = `ops::hc_terminal()`, else
  `user` when stdin and stdout are a TTY, else `agent`. `--worktree` is stored as given after
  `std::path::absolute`. Human output uses `runs::ls_text` / `runs::show_text`; JSON uses `HeadlessRun` (+
  `messages`, `asked` for `show`). Keep CRLF in `main.rs`.
- [ ] **Verify:** `cargo test --offline --test runs_cli_test --test cli_test`, then the gates;
  `git ls-files --eol src/main.rs` stays `i/crlf`.
- **Done:** every `agm run` subcommand works end to end, gates green.

### Task 7: Run callers: allowlist, caller, authorize, MCP

**Tier:** codex. **Files:** modify `src/main.rs` (CRLF: `run_caller_allowed`, the check at the top of `run()`, the
`Mcp` arm), `src/ops.rs` (`run_env`, `send`, `caller`), `src/actions.rs` (`authorize`); extend
`tests/runs_cli_test.rs`, `tests/actions_test.rs`, `tests/mcp_test.rs`; modify the `agm_env` helpers in
`tests/cli_test.rs` and `tests/board_runtime_test.rs` (add `.env_remove("AGM_RUN_ID")`, reason: workers that run
the suite are headless runs).

- [ ] **Tests first:**
  - `runs_cli_test.rs::run_caller_send_is_attributed_to_run`: start run 1 (parent `t1q`); `agm send parent --type
    REPORT ok` with `AGM_RUN_ID=run:1` and `HC_TERMINAL_ID=t1q` → `agm run show 1 --json` has a message from
    `run:1` to `t1q`. With `AGM_RUN_ID=1` the same.
  - `run_caller_allowlist`: with `AGM_RUN_ID=run:1`, each of `kill t1`, `interrupt t1`, `spawn x --task y`,
    `run finish 1 --status done`, `run start --tool codex --worktree . --prompt x`, `done 1`, `reply 1 x`,
    `policy off`, `approval add …`, `cleanup --all`, `budget ls`, `workflow cancel x` exits non-zero with
    `headless run run:1 may not use`; `inbox`, `ps`, `run ls`, `run show 1` succeed.
  - `invalid_run_env_is_still_restricted`: `AGM_RUN_ID=garbage` → `kill t1` refused by the allowlist; `send user
    --type REPORT x` fails with `invalid run identity`.
  - `finished_run_cannot_send`: after `run finish 1`, `send parent …` with `AGM_RUN_ID=run:1` fails.
  - `actions_test.rs::authorize_refuses_run_callers_for_opencode_targets`: fake hc reports target app `opencode`;
    `actions::kill(&store, &hc, &Caller::Agent(Some("run:1".into())), "w1", now)` fails, hc `kill` not called,
    an action row with `từ chối` is logged.
  - `mcp_test.rs::run_caller_is_a_restricted_worker`: `McpCtx { caller_terminal: Some("run:1"), role:
    Some("worker"), .. }` (what `main` builds for a run caller) lists only the worker tools; `agm_send {to:
    "parent", kind: "REPORT", text}` records a `run:1 → <parent>` message with `run_id = 1` and no hc call.
- [ ] **Implement:**
  - `ops::run_env() -> Option<String>` (non-empty `AGM_RUN_ID`). `ops::send`: with a run env, sender =
    `run_party(parse_run_env(..)?)` or bail `invalid run identity '<value>'`. `ops::caller`: a run env returns
    `Caller::Agent(Some(<party or "run:?">))` first.
  - `main.rs`: `fn run_caller_allowed(cmd: &Cmd) -> bool` exactly the design's allowlist; at the start of `run()`,
    with `ops::run_env()` set and the command not allowed, bail `headless run <party> may not use '<name>'`.
    `Cmd::Mcp` with a run env: `caller_terminal = Some(<party or "run:?">)`, `role = Some("worker".into())`.
  - `actions::authorize`: `Caller::Agent(Some(name))` with `name.starts_with("run:")` → refusal
    "headless runs may not <verb> any terminal" (logged, inbox request as for other agents), checked before the
    app lookup.
- [ ] **Verify:** `cargo test --offline --test runs_cli_test --test actions_test --test mcp_test --test cli_test`,
  then the gates; `git ls-files --eol src/main.rs` stays `i/crlf`.
- **Done:** a run can only send and read; every refusal tested; gates green.

### Task 8: Messages window: config, snapshot, `--plain`

**Tier:** cheap. **Files:** modify `src/config.rs` (`TuiCfg`, `Config.tui`), `src/dashboard.rs`
(`MessagesWindow`, `messages_window`, `visible_messages`, `messages_notice`, snapshot field, plain section), every
`Snapshot { … }` literal (`grep -rn "Snapshot {" src tests`: `src/board/app.rs`, `src/board/global.rs` tests);
extend `tests/dashboard_test.rs`, `tests/config_test.rs`; `assets/providers.default.toml` gets a commented
`# [tui]` / `# messages_max_age_h = 72` block.

- [ ] **Tests first:**
  - `config_test.rs::tui_messages_max_age_defaults_to_72`: builtin config → 72; `[tui] messages_max_age_h = 0`
    parses; `[tui] bogus = 1` fails (deny_unknown_fields).
  - `dashboard_test.rs::messages_window_counts_older_rows`: messages at now − 1h, now − 5d, now − 6d with max age
    72 → `older == 2`, `newest_ms == now − 1h`, `cutoff_ms == Some(now − 72h)`; max age 0 → `cutoff_ms == None`,
    `older == 0`.
  - `dashboard_test.rs::messages_notice_texts`: all hidden → `no messages in 72h (last 5d ago) · 2 hidden · a: show
    all`; some shown → `2 older than 72h hidden · a: show all`; show-old on → `showing all messages · a: last 72h
    only`; nothing hidden → `None`; ascii → ` - ` separators.
  - `dashboard_test.rs::plain_hides_old_messages`: `render` of a snapshot whose only messages are 5 days old shows
    `(no messages in 72h · last 5d ago · 2 hidden)` and not their text; a fresh message is shown.
- [ ] **Implement:** `#[derive(Deserialize, Debug, Clone, PartialEq)] #[serde(default, deny_unknown_fields)] pub
  struct TuiCfg { pub messages_max_age_h: u64 }` (default 72), `#[serde(default)] pub tui: TuiCfg` in `Config`.
  `pub struct MessagesWindow { pub max_age_h: u64, pub cutoff_ms: Option<i64>, pub older: u64, pub newest_ms:
  Option<i64> }` (derive `Debug, Clone, Default, PartialEq`); `pub fn messages_window(store: &Store, cfg: &Config,
  now_ms: i64) -> Result<MessagesWindow>` (one `SELECT COUNT(*) … WHERE ts_ms < ?`, one `SELECT MAX(ts_ms)`);
  `pub fn visible_messages<'a>(msgs: &'a [MessageRow], w: &MessagesWindow, show_old: bool) -> Vec<&'a MessageRow>`;
  `pub fn messages_notice(w: &MessagesWindow, shown: usize, show_old: bool, ascii: bool, now_ms: i64) ->
  Option<String>` (age text from the existing `format_age_s`). `Snapshot.messages_window`. Plain RECENT MESSAGES
  uses `visible_messages(.., false)` and the notice in parentheses.
- [ ] **Verify:** `cargo test --offline --test dashboard_test --test config_test`, then the gates.
- **Done:** data and `--plain` behaviour in place, full screen unchanged, gates green.

### Task 9: Full-screen hiding: notice, `a`, `msgs`

**Tier:** codex. **Files:** modify `src/board/global_view.rs` (`draw_messages`), `src/board/global.rs`
(`GlobalState.show_old_messages`, key `a`), `src/board/appcmd.rs` (`AppCmd::Msgs`), `src/board/app.rs` (handle
`Msgs`, help line); extend `tests/global_view_test.rs`, the unit tests in `appcmd.rs` and `global.rs`.

- [ ] **Tests first:**
  - `global_view_test.rs::messages_panel_shows_notice_when_all_old` (110×30 TestBackend): snapshot with only
    5-day-old messages → the Messages panel shows `no messages in 72h` and none of their texts; with
    `show_old_messages = true` the texts appear and the title reads `Messages (all)`.
  - `messages_panel_notice_after_recent_rows`: one fresh + two old → the fresh text, then `2 older than 72h hidden`.
  - `messages_hit_rows_skip_the_notice`: the `RowTarget::Message(i)` rows map to the shown messages only.
  - `global.rs` test `a_toggles_old_messages_on_messages_panel`: focus `Panel(Messages)`, key `a` flips the flag;
    with focus on Terminals, `a` starts the command line as before.
  - `appcmd.rs` test `parse_msgs_variants`: `msgs` → `Msgs(None)`, `msgs all` → `Some(true)`, `msgs recent` →
    `Some(false)`, `msgs x` → usage error `usage: msgs [all|recent]`, `msgsx` → `None`.
- [ ] **Implement:** filter with `dashboard::visible_messages`, notice with `messages_notice` (muted style, first
  line when no message is shown, else last line); title `Messages (all)` when the flag is on and something is
  hidden. Key `a` only when `sec == Section::Messages`. `AppCmd::Msgs(Option<bool>)` handled in `board::app` like
  `tab`/`mouse` (app-only, not in `TUI_COMMANDS`), note `messages: all` / `messages: last 72h`. Add `a old msgs` to
  the `?` help (≤ 100 characters per line).
- [ ] **Verify:** `cargo test --offline --test global_view_test --lib board`, then the gates.
- **Done:** old messages hidden by default, toggle by key and command, gates green.

### Task 10: Runs in the Workflows section, `run` TUI command

**Tier:** cheap. **Files:** modify `src/dashboard.rs` (`RunView`, `run_views`, `Snapshot.runs`, Workflows section,
`TUI_COMMANDS`), `src/tui_cmd.rs` (`run` dispatch), the `Snapshot { … }` literals; extend
`tests/dashboard_test.rs`.

- [ ] **Tests first:**
  - `dashboard_test.rs::workflows_section_lists_runs`: one running run (started 3 min ago), one done 25 min ago
    with commit `3f2a9c1d`, one failed `gates`, one finished 2 days ago → `render` (plain, 120 wide) shows a `RUNS`
    line, `run:1`, `running`, `done 3f2a9c1`, `failed gates`, not the 2-day-old run; header count `3 runs`.
  - `workflows_section_without_runs_is_unchanged`: no runs → no `RUNS` line (compare with the existing
    workflows-only output).
  - `tui_command_run_shows_run`: `parse_command("run 2")` → `TuiCmd::Run(Some(2))`; dispatch returns output
    containing the run's prompt; `run` alone returns the `ls_text` table; `run x` → usage error.
- [ ] **Implement:** `pub struct RunView { pub id: i64, pub task: String, pub tool: String, pub model: String, pub
  state: String, pub age_s: i64 }` (`state` = `running`, `running (stale?)`, `done <sha7>`, `failed <reason>`,
  `abandoned`); `fn run_views(store, now_ms)` = running + finished in 24h, newest first, max 10. Rendered under the
  engine rows with the same columns (`run:<id> #<task>`, tool, `-`, state, model, age). `TUI_COMMANDS` gains
  `("run", "", "[id]")`; `TuiCmd::Run(Option<i64>)` → Output text from `runs::ls_text` / `runs::show_text`.
- [ ] **Verify:** `cargo test --offline --test dashboard_test --test tui_app_test`, then the gates.
- **Done:** runs visible in both TUIs, gates green.

### Task 11: `agm messages prune`

**Tier:** codex. **Files:** modify `src/store/runs.rs` (`prune`), `src/history.rs` (`parse_age`), `src/main.rs`
(CRLF: `Cmd::Messages { cmd: MessagesCmd::Prune { older_than, dry_run } }`), `src/ops.rs` (`messages_prune`);
create `tests/prune_test.rs`; extend `tests/runs_cli_test.rs`.

- [ ] **Tests first:**
  - `prune_test.rs::parse_age_units`: `30d` → 30 days ms, `48h` → 48 h, `23h` → error (minimum 24h), `0d`, `x`,
    `-1d` → error.
  - `prune_deletes_old_and_keeps_protected`: old messages (plain, of a running run, of a finished run, with `task`
    of an active workflow run, with `task` of a `ready` workflow run), a fresh message, an old resolved inbox item,
    an old open inbox item, a run finished long ago, a running run → `Store::prune(cutoff, false)` deletes the
    plain, finished-run, ready-workflow messages, the resolved item and the finished run; keeps the rest; the
    report counts match; `dry_run = true` reports the same counts and deletes nothing.
  - `prune_keeps_fts_consistent`: after pruning, FTS `integrity-check` passes and a `MATCH` on a pruned text
    returns nothing.
  - `runs_cli_test.rs::prune_requires_a_human`: spawned binary (no TTY) `messages prune --older-than 30d` fails
    with `only the user`; with `AGM_RUN_ID=run:1` fails with the allowlist error; `--dry-run` without a TTY prints
    the counts and exits 0; `--older-than 1h` fails.
- [ ] **Implement:** `pub struct PruneReport { pub messages: u64, pub inbox: u64, pub runs: u64, pub kept_messages:
  u64, pub open_inbox: u64 }` (Serialize); `Store::prune(&self, cutoff_ms: i64, dry_run: bool) ->
  Result<PruneReport>` in one `BEGIN IMMEDIATE` (rules from the design; active workflow = state not in
  `workflow::FINAL_STATES`), then `INSERT INTO messages_fts(messages_fts) VALUES ('optimize')` when not dry-run.
  `pub fn parse_age(s: &str) -> anyhow::Result<i64>` in `history.rs`. `ops::messages_prune`: dry-run prints counts;
  otherwise `actions::require_human(.., "messages prune: only the user at an interactive terminal may delete
  messages")`, print the counts, ask `Delete these rows? [y/N]` (typed `y`/`yes` only, like `ops::caller`), prune,
  `log_action("user", "messages_prune", "messages", <counts>, true, now)`, print the summary line from the design.
  Keep CRLF in `main.rs`; add `messages prune` to nothing in the run allowlist.
- [ ] **Verify:** `cargo test --offline --test prune_test --test runs_cli_test`, then the gates.
- **Done:** user-only, confirmed pruning with tested keep rules, gates green.

### Task 12: `scripts/agm-run.sh`

**Tier:** codex. **Files:** create `scripts/agm-run.sh` (LF, executable bit: `git update-index --chmod=+x`),
`tests/run_script_test.rs`.

- [ ] **Tests first** (`tests/run_script_test.rs`):
  - `script_has_required_calls` (all platforms, reads the file): contains `agm run start`, `agm run finish`,
    `agm run check`, `--stop`, `trap`, `AGM_RUN_ID=`, `timeout`, `</dev/null`, `cargo fmt --check`,
    `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast`, `retake`; does not contain
    `export AGM_RUN_ID`; every line ends with `\n` only.
  - `script_parses` (`#[cfg(unix)]`, skipped when `bash` is missing): `bash -n scripts/agm-run.sh` exits 0.
  - `tasks_done_path` (`#[cfg(unix)]`): temp git repo with `src/a.rs` and a plan file containing
    `### Task 1: Add a test`; stub tool (`AGM_RUN_TOOL_OVERRIDE`) appends `#[test] fn t() {}` to `src/a.rs` and runs
    `$AGM_BIN send parent --type REPORT "added t"`; run `scripts/agm-run.sh tasks --worktree <repo> --plan plan.md
    --batch b1 --gates true "1:stub/model"` with `AGM_BIN`, `AGM_HOME`, `AGM_HC_BIN` (missing),
    `AGM_RUN_SKIP_HEALTH=1`, no `HC_TERMINAL_ID`/`AGM_RUN_ID` → exit 0; one new commit; `agm run ls --json` has run 1
    `done` with that commit and tests `0→1`; `agm run show 1 --json` has the ASSIGN, the stub's REPORT (from
    `run:1`) and the `agm-run` REPORT.
  - `tasks_stop_path` (`#[cfg(unix)]`): stub makes no change, two models → exit 1; two runs `failed no_changes`;
    `agm inbox --json` has exactly one BLOCKED item containing `STOP`.
  - `tasks_question_path` (`#[cfg(unix)]`): stub sends `QUESTION` to `user` and exits → run `failed question`, the
    second model is not tried, inbox has the QUESTION item.
  - `cancelled_batch_starts_nothing` (`#[cfg(unix)]`): `agm run cancel --batch b1` before the call → exit 1, no run
    started.
- [ ] **Implement** the script per the design ("`scripts/agm-run.sh`"): `set -u`; functions `note` (STATUS.txt),
  `count_tests`, `count_tests_wt`, `wait_health` (skipped with `AGM_RUN_SKIP_HEALTH=1`), `gates` (`--gates` or the
  three cargo gates), `launch` (per tool, `AGM_RUN_ID=run:$rid` prefix, stub override), `start_run` /
  `finish_run`, a trap that finishes the current run as `abandoned --reason cancelled`; subcommands `one`, `tasks`,
  `retake`; usage text with examples for the three tools (Copilot: the `--allow-tool` list must allow the shell for
  `agm send`). Commit message `<prefix>: <title>` + `Worker: <model>` + `Run: run:<id>` + the attribution line from
  `AGM_RUN_TRAILER` when set. Defaults: `--prefix` = `feat(<plan file stem>)`, `--batch` = `<yyyymmdd-HHMMSS>-<plan
  stem>`, log dir `${AGM_RUN_LOG_DIR:-${TMPDIR:-/tmp}/agm-run/<batch>}`.
- [ ] **Verify:** `cargo test --offline --test run_script_test` (on Windows only the static tests run; run the Unix
  ones in WSL per the Linux-verify note), then the gates.
- **Done:** maintained runner with tested done/stop/question/cancel paths, gates green.

### Task 13: Docs: English kinds, runs, pruning

**Tier:** cheap. **Files:** `AGENTS-TUTORIAL.md`, `HERDR-CORE-BOT.md`, `BOT-CEO.md`, `README.md`, `README_vi.md`,
`docs/AGM-0.4.0-GUIDE.md` (all LF; root rule docs stay Vietnamese, `docs/` English); create
`tests/docs_kinds_test.rs`.

- [ ] **Tests first:** `tests/docs_kinds_test.rs::operational_docs_teach_english_kinds`: in the six files, no line
  matches `--type` followed (within 20 characters) by one of the seven Vietnamese codes, and no line lists
  `GIAO|BÁO CÁO|…` as the codes to use; `README.md` mentions `agm run show`, `scripts/agm-run.sh` and
  `agm messages prune`.
- [ ] **Edit:**
  - Every `agm send … --type <Vietnamese>` example → English (`ASSIGN`, `REPORT`, `QUESTION`, `PASS|FAIL`); the
    code lists → `ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL` with one sentence "mã tiếng Việt của agm < 0.9
    vẫn được nhận" (Vietnamese docs) / "the Vietnamese codes of agm < 0.9 are still accepted" (English docs).
    Prose that names a review verdict (`CHƯA ĐẠT` rounds, `ĐẠT` in review files) may stay.
  - `HERDR-CORE-BOT.md` and `AGENTS-TUTORIAL.md`: a short "Headless runs" paragraph: `scripts/agm-run.sh
    one|tasks|retake`, `AGM_RUN_ID`, workers report with `agm send parent --type REPORT` / ask with `agm send user
    --type QUESTION`, the runner's outcome is authoritative, `agm run ls|show|prompt`, `agm run cancel --batch`;
    the inbox holds only QUESTION/BLOCKED/STOP from runs.
  - `README.md` / `README_vi.md`: commands table rows for `agm run …` and `agm messages prune`; the `[tui]
    messages_max_age_h` key in the config block; the TUI paragraph mentions the Messages notice, `a` and `msgs`,
    runs in Workflows and the `run` command.
  - `docs/AGM-0.4.0-GUIDE.md`: the `agm_send` row says English kinds are stored, Vietnamese accepted, `to="parent"`
    inside a run.
  - `HERDR-CORE-BOT.md` tool table: version `agm 0.9.0` and the new commands.
- [ ] **Verify:** `cargo test --offline --test docs_kinds_test`; `python scripts/lint_harness.py` reports no new
  issue; the gates.
- **Done:** docs teach English kinds and the run workflow; lint clean; gates green.

### Task 14: Release 0.9.0

**Tier:** cheap. **Files:** `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md` (CRLF), `README.md`, `README_vi.md`.
No test growth (`NOTEST="14"`).

- [ ] `Cargo.toml` `version = "0.9.0"`; run `cargo build --offline` so `Cargo.lock` updates only the `agmag` entry.
- [ ] `CHANGELOG.md` (keep CRLF): keep `## [Unreleased]` with nothing under it, then insert:
  ```
  ## [0.9.0] - 2026-12-01

  ### Thêm mới

  - Bản ghi lượt chạy headless (`opencode run`, `codex exec`, `copilot -p`): `agm run start|finish|ls|show|prompt|cancel|check`, bảng `headless_runs` (schema CSDL v9) lưu tool, model, worktree, plan, task, terminal cha, toàn bộ prompt, trạng thái, mã thoát, commit và số test trước/sau. `agm run start --retake-of <id> [--note …]` giao lại một yêu cầu (kèm câu trả lời của người dùng); `agm run cancel --batch` dừng loạt chạy trước thợ kế tiếp.
  - Danh tính lượt chạy: khi có `AGM_RUN_ID`, `agm send` (CLI và MCP) ghi người gửi là `run:<id>`; đích `parent` trỏ về terminal điều phối. Tin từ/tới lượt chạy chỉ được ghi lại, không bao giờ gõ vào terminal nào; chỉ `QUESTION`/`BLOCKED` gửi `user` mới vào hộp thư.
  - Kết quả có thẩm quyền do runner ghi: `REPORT` khi commit (sha, số test trước→sau), `ERROR` khi gate fail (đuôi log), `BLOCKED` "STOP" vào hộp thư khi mọi model đều thất bại.
  - Script `scripts/agm-run.sh` (`one`, `tasks`, `retake`) thay runner tạm: chạy từng task của plan qua chuỗi model, gate fmt/clippy/test, yêu cầu số `#[test]` tăng, commit, và báo mọi bước vào agm.
  - `agm tui`: ẩn tin cũ hơn `[tui].messages_max_age_h` (mặc định 72, `0` = không ẩn) với một dòng thông báo; phím `a` trên panel Messages hoặc lệnh `msgs [all|recent]` để xem lại. `--plain` cũng ẩn tin cũ.
  - `agm tui`: phần Workflows liệt kê các lượt chạy headless (đang chạy và kết thúc trong 24 giờ); lệnh `run [<id>]` hiện chi tiết.
  - `agm messages prune --older-than <N>d` (tối thiểu 24h, `--dry-run` để xem trước): chỉ người dùng ở terminal tương tác, luôn hỏi y/N; giữ mục hộp thư còn mở và tin của lượt chạy/workflow đang hoạt động; chỉ mục FTS luôn khớp.

  ### Thay đổi

  - Loại tin lưu trong CSDL chuyển hẳn sang tiếng Anh: `ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL`. Migration v9 đổi tin và mục hộp thư cũ; mã tiếng Việt (`GIAO`, `BÁO CÁO`, …) vẫn được nhận khi nhập và khi đọc. Brief của workflow, kỹ năng built-in và tài liệu harness dùng mã tiếng Anh.
  - Lượt chạy headless (`AGM_RUN_ID`) chỉ được dùng các lệnh đọc và `agm send`; không bao giờ kill/interrupt, spawn, duyệt, dọn dẹp hay xóa tin; MCP của lượt chạy luôn ở vai `worker`.
  - Bản agm cũ hơn 0.9.0 từ chối `providers.toml` có bảng `[tui]`.

  ### Sửa lỗi

  - `agm send --type REPORT` (và các mã tiếng Anh khác) từ CLI không còn bị từ chối; trước đây chỉ MCP và TUI nhận mã tiếng Anh.
  ```
- [ ] `README.md` / `README_vi.md`: version mentions → 0.9.0 where the README names the current version.
- [ ] **Verify:** the three gates; `cargo run --offline -- --version` prints `agm 0.9.0`; `git ls-files --eol
  CHANGELOG.md` stays `i/crlf`; `python scripts/lint_harness.py` reports no new issue.
- [ ] **Manual check (Windows, herdr pane, user or CEO, after installing the release build):** one
  `scripts/agm-run.sh tasks` batch with an OpenCode and a codex model on a scratch plan: Messages shows ASSIGN and
  REPORT rows from `run:<id>` and `agm-run`; Workflows lists the runs; `agm run show <id>` prints the prompt; an
  OpenCode worker's MCP `agm_send` is attributed to `run:<id>` (spec, open risk); `agm run cancel --batch` stops the
  batch after the current worker; `agm messages prune --older-than 30d --dry-run`, then for real with `y`.
- **Done:** version 0.9.0, CHANGELOG/README updated, gates green.
