# agm Phase 2 — workflow engine, deterministic gate, `agm log --grep` — implementation plan

> For the implementing agent: work task by task, in order. Each task is one commit. Write the listed failing tests
> first, watch them fail, implement, then run the verification commands. Do not start a task while the previous one
> is red. Steps use checkbox (`- [ ]`) syntax.

**Goal:** agm 0.6.0 — durable `task_runs` (schema v6), `agm workflow` driven by the daemon (deterministic gate,
tier escalation, restart safety, human pause), two MCP tools, and `agm log --grep/--task/--kind`.

**Design (read it first, it is normative):** `docs/superpowers/specs/2026-11-30-agm-phase2-workflow-design.md`.
Where this plan and the design disagree, the design wins; report the conflict in the commit message.

**Tech stack:** Rust 2024, `rusqlite` (via `Store`), `serde`/`serde_json`, `clap` derive, `std::thread` +
`std::sync::mpsc`. Tests: `tempfile`, `tests/common::FakeHc`, local fakes, `env!("CARGO_BIN_EXE_agm")`.

## Global constraints (apply to every task)

- No new crate in `Cargo.toml`; no `tokio`/async. Background work = `std::thread` + `mpsc` (pattern:
  `src/agy_quota.rs` `AgyQuotaPoller`).
- After every task all of these pass:
  ```
  cargo test --offline
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  ```
- `actions::authorize` protection: the engine stops terminals only via `actions::kill(…, &Caller::Agent(Some(WORKFLOW_ACTOR.into())), …)`
  and only when `TerminalRow.app == Some("opencode")`; never `Hc::kill`/`Hc::interrupt` directly, never
  `actions::interrupt`. No `Caller::User` in `src/workflow/` or `src/mcp.rs`.
- Config backward compatible (`#[serde(default)]`); migration forward-only, inside `Store::initialize`'s transaction.
- Line endings: new files LF. Keep each edited file's committed endings — `src/main.rs`, `src/tui.rs`, `CHANGELOG.md`
  are CRLF in git; all other files touched here are LF. Before each commit run
  `git ls-files --eol <files you changed>` and `git diff --stat`; a whole-file diff means you converted endings —
  undo that. (If you edit with a script, open files with `newline=''`.)
- User-facing error strings may be Vietnamese like the surrounding code; clap help must be English. Tests assert on
  stable ASCII tokens (task ids, state names, `max_workers`, tool names), not on prose.
- Commit message style: `feat(workflow): …`, `test(store): …`, etc., ending with
  `Co-Authored-By: <your attribution line>` if your harness requires one.

## Review focus (where bugs will hide)

1. Double spawn after a crash between the `spawning` CAS and `hc run` (Tasks 8, 11).
2. A gate failure at tier 1 that is sent to a worker which is not live (Task 9).
3. `eslint-disable` must block before any process is started or any reviewer spawned (Task 9).
4. CAS losers must drop their change silently (Tasks 3, 7).
5. `agm log` without a session must not scan logs (Task 15).

---

### Task 1: `[workflow]` config (`WorkflowCfg`)

**Files:** Modify `src/config.rs`. Test `tests/config_test.rs`.

- [ ] **Tests first** (append to `tests/config_test.rs`):
  - `workflow_defaults_when_section_missing`: `Config::load` of a temp `providers.toml` containing only
    `[policy]\nmax_workers = 2\n` → `cfg.workflow == WorkflowCfg::default()`; check `fast_template == "worker-fast"`,
    `mid_template == "worker-mid"`, `strong_template == "worker-strong"`, `reviewer_template == "reviewer"`,
    `docs_template == ""`, `default_gate == ""`, `block_lint_bypass`, `retire_workers`, `max_review_rounds == 3`,
    `stage_timeout_min == 120`, `gate_timeout_min == 30`, `worktree_root == ""`.
  - `workflow_section_parses`: `[workflow]` with every key set to non-default values → fields match.
  - `workflow_unknown_key_rejected`: `[workflow]\nbogus = 1` → `Config::load` is `Err`.
  - `workflow_invalid_values_rejected`: each of `fast_template = ""`, `mid_template = "a b"`,
    `max_review_rounds = 0`, `stage_timeout_min = 0`, `gate_timeout_min = 0`, `worktree_root = "relative/dir"` →
    `Err` whose `{:#}` contains `[workflow]`.
  - `builtin_config_has_default_workflow`: `Config::builtin().workflow == WorkflowCfg::default()`.
- [ ] **Implement:** `WorkflowCfg` exactly as in the design (`#[derive(Deserialize, Debug, Clone, PartialEq)]`,
  `#[serde(default, deny_unknown_fields)]`, manual `impl Default`), `pub fn validate(&self) -> Result<()>`. Add
  `#[serde(default)] pub workflow: WorkflowCfg` to `Config`. In `Config::load` after the policy validation:
  `cfg.workflow.validate().with_context(|| format!("Invalid [workflow] in {}", path.display()))?;`.
  Template-name rule: non-empty (tier templates) and only `[A-Za-z0-9_-]` (same as `hc::load_template`);
  reviewer/docs may be empty.
- [ ] **Verify:** `cargo test --offline --test config_test` then the global gates.
- **Done:** old configs load unchanged; the five tests pass.

### Task 2: schema v6 + migration

**Files:** Create `src/store/schema_v6.sql`. Modify `src/store/mod.rs`. Tests `tests/store_v2_test.rs`,
`tests/store_test.rs`.

- [ ] **Tests first:**
  - New `migrates_v5_to_v6_and_keeps_v5_data` in `tests/store_v2_test.rs`: build a v5 file DB by hand
    (`schema.sql`, `schema_v2.sql`, `schema_v3.sql`, `ALTER TABLE sessions ADD COLUMN effort TEXT;`,
    `schema_v5.sql`, `PRAGMA user_version = 5;`), insert one `sessions` row, one `actions` row, one `approval_grants`
    row; assert `task_runs` does not exist. `Store::open` → `user_version == 6`; `task_runs` table and indexes
    `idx_task_runs_state`, `idx_actions_ts`, `idx_messages_task` exist; the three old rows are still there.
  - New `v6_open_is_idempotent`: open the same file twice; second open does not error and version stays 6.
  - Update existing assertions from 5 to 6: `tests/store_test.rs` `open_creates_file` and
    `concurrent_open_on_fresh_db_all_succeed`; `tests/store_v2_test.rs`
    `opening_migrated_db_does_not_wait_for_write_lock` and `migrates_v4_to_v5_and_keeps_v4_data` (rename the latter
    to `migrates_v4_to_latest_and_keeps_v4_data`); add `"task_runs"` to the sorted table list in
    `dedupe_is_scoped_to_session_and_no_future_tables_exist` (between `"settings"` and `"terminals"`).
- [ ] **Implement:** `schema_v6.sql` verbatim from the design; `SCHEMA_VERSION = 6`; the `if version < 6` block after
  `version < 5`.
- [ ] **Verify:** `cargo test --offline --test store_v2_test --test store_test`, then global gates.
- **Done:** fresh and migrated DBs are v6; no other test changed meaning.

### Task 3: `TaskRun` store API

**Files:** Create `src/store/workflow.rs`. Modify `src/store/mod.rs` (`mod workflow; pub use workflow::TaskRun;`).
Test: create `tests/workflow_store_test.rs`.

- [ ] **Tests first:**
  - `insert_get_roundtrip`: insert a fully populated `TaskRun` (every Option `Some`) → `task_run(id)` equals it.
  - `duplicate_insert_fails`.
  - `task_runs_active_only_filters_final_states`: runs in `queued`, `paused`, `ready`, `cancelled` →
    `task_runs(true)` returns the first two ordered by `created_ms`; `task_runs(false)` returns four.
  - `cas_updates_only_when_state_matches`: `cas_task_run(&changed, "queued")` → `true` and stored; a second CAS with
    expected `"queued"` after the state became `"spawning"` → `false` and the row is unchanged.
  - `cas_never_changes_created_ms_or_task_id`.
  - `max_message_id_and_messages_from_since`: empty DB → 0; add 4 messages (from `t1`, `w-a`, `t1`, `t2`) →
    `messages_from_since(&["t1".into(), "w-a".into()], 1)` returns ids 2 and 3 in ascending order.
  - `delete_task_run_reports_found`.
- [ ] **Implement:** column list constant + row mapper like `TERM_COLS`/`term_from` in `src/store/v2.rs`;
  `MessageRow` mapping as in `Store::messages`. `messages_from_since` with numbered placeholders (reuse the pattern of
  `numbered_placeholders` in `src/store/project.rs`; copy it or make it `pub(super)`), empty `from` → empty Vec.
- [ ] **Verify:** `cargo test --offline --test workflow_store_test`, global gates.
- **Done:** API matches the design signatures.

### Task 4: pure workflow helpers (`meta`) and lint-bypass scanner

**Files:** Create `src/workflow/mod.rs`, `src/workflow/meta.rs`, `src/workflow/gate.rs` (only
`lint_bypass_violations` in this task). Modify `src/lib.rs` (`pub mod workflow;`). Test: create
`tests/workflow_meta_test.rs`.

- [ ] **Tests first:**
  - `tier_parse_aliases_and_next`: `fast|nhanh|low|FAST ` → Fast; `mid|vừa|vua|medium` → Mid;
    `strong|mạnh|manh|high` → Strong; `bogus` → None; `Fast.next()==Some(Mid)`, `Strong.next()==None`;
    `as_str` gives `fast|mid|strong`.
  - `parse_task_file_reads_front_matter_and_body_lines`: front matter `tier: mid` + body `verify: cargo test --offline; cargo clippy`
    → tier `mid`, verify as written, gate None; CRLF and a UTF-8 BOM give the same result; first occurrence wins;
    `verify:` with empty value → None; indented `  tier: x` is ignored.
  - `valid_task_id_rules`: `a`, `fix-1_x`, 24 chars ok; empty, 25 chars, `Upper`, `a/b`, `a b` rejected.
  - `split_gate_trims_and_drops_empty`: `" a ; ;b && c "` → `["a", "b && c"]`.
  - `gate_preflight_checks_path`: `"git --version; echo ok"` ok (git is required by the test suite anyway);
    `"Run the project's checks"` → Err containing `Run`; `"definitely-not-a-program-xyz --x"` → Err.
  - `tail_chars_is_char_safe`: `tail_chars("ạbc", 2) == "bc"`, shorter input unchanged.
  - `stage_name_format_and_length`: `stage_name(&"x".repeat(24), 'w', 99).len() <= 32` and
    `stage_name("a", 'r', 3) == "wf-a-r3"`.
  - `briefs_contain_contract`: `worker_brief` contains the task id, worktree, branch, gate command,
    `--type "BÁO CÁO" --task <id>`, `eslint-disable`, and `Previous attempt failed:` only when `brief_extra` is set;
    `reviewer_brief` contains `ĐẠT` and `"CHƯA ĐẠT"`, `base_sha`, `head_sha`.
  - `lint_bypass_flags_added_js_ts_lines_only`: a diff adding `// eslint-disable-next-line` in `src/a.ts`,
    `@ts-ignore` in `b.tsx`, `@ts-nocheck` in `c.mjs`, and the same words in `README.md` and in a removed (`-`) line
    → exactly three violations, each starting with the file path.
  - `lint_bypass_flags_eslint_config_changes`: headers for `eslint.config.mjs`, `web/.eslintrc.json` (also as a
    deletion with `+++ /dev/null`) → violations `... ESLint config changed`.
  - `lint_bypass_empty_diff_is_clean`.
- [ ] **Implement** per design §"Submit and task metadata" and §"Gate". `src/workflow/mod.rs`:
  `pub mod meta; pub mod gate; pub use meta::*;` and
  `pub const WORKFLOW_ACTOR: &str = "agm-workflow";`,
  `pub const ACTIVE_STATES: [&str; 6] = ["queued","spawning","working","gate_checking","reviewing","docs_updating"];`,
  `pub const FINAL_STATES: [&str; 2] = ["ready","cancelled"];`. `gate_preflight` PATH lookup: split
  `std::env::var_os("PATH")` with `std::env::split_paths`; on Windows also try each `PATHEXT` extension
  (default `.COM;.EXE;.BAT;.CMD`) when the token has no extension. Builtins allowlist:
  `echo exit cd set true false test [`.
- [ ] **Verify:** `cargo test --offline --test workflow_meta_test`, global gates.
- **Done:** all helpers are pure (no DB, no processes) except `gate_preflight` reading `PATH`.

### Task 5: `Git` trait additions

**Files:** Modify `src/git.rs`. Test `tests/git_test.rs`.

- [ ] **Tests first** (real git in a tempdir, helper `git()` already exists in that file):
  - `rev_parse_and_current_branch`: init repo + one commit → `rev_parse(cwd, "HEAD") == head(cwd)`;
    `current_branch(cwd)` equals `git rev-parse --abbrev-ref HEAD` output; `rev_parse(cwd, "nope")` is `Err`.
  - `worktree_add_creates_branch_then_reuses_existing_branch`: `worktree_add(repo, <tmp>/wt1, "feat/x", <sha>)` →
    `current_branch(wt1) == "feat/x"`; after `git worktree remove wt1`, `worktree_add(repo, <tmp>/wt2, "feat/x", <sha>)`
    succeeds (branch exists path).
  - `diff_since_shows_added_lines`: commit `a.ts` with `// eslint-disable-line` on top of base →
    `diff_since(cwd, base)` contains `+++ b/a.ts` and `+// eslint-disable-line`.
  - `current_branch_of_missing_dir_errs`.
- [ ] **Implement** (each new trait method gets a default body that `bail!`s, like `file_at_head`, so existing fakes
  compile unchanged):
  - `fn rev_parse(&self, cwd: &str, rev: &str) -> Result<String>` → `git rev-parse --verify <rev>^{commit}`.
  - `fn current_branch(&self, cwd: &str) -> Result<String>` → `git rev-parse --abbrev-ref HEAD`.
  - `fn worktree_add(&self, repo: &str, path: &str, branch: &str, base: &str) -> Result<()>` → if
    `git -C repo rev-parse --verify --quiet refs/heads/<branch>` succeeds: `git -C repo worktree add <path> <branch>`,
    else `git -C repo worktree add -b <branch> <path> <base>`.
  - `fn diff_since(&self, cwd: &str, base: &str) -> Result<String>` →
    `git diff --no-ext-diff --no-color --unified=0 <base> HEAD`.
- [ ] **Verify:** `cargo test --offline --test git_test`, global gates.
- **Done:** `GitCli` implements all four; no existing `Git` impl in tests needed edits.

### Task 6: `ShellGate` gate executor

**Files:** Modify `src/workflow/gate.rs`. Test: create `tests/workflow_gate_test.rs`.

- [ ] **Tests first** (use `recv_timeout(Duration::from_secs(30))` on the receiver):
  - `passing_segments_ok`: cmd `echo one; echo two` in a tempdir → `ok`, output contains `two`.
  - `stops_at_first_failure`: `echo a; exit 3; echo never` → `!ok`, output contains `$ exit 3` and `exit 3`
    (the segment line and the exit-code line), and does not contain `never`.
  - `runs_in_cwd`: Unix `pwd`, Windows `cd` → output contains the tempdir's final path component.
  - `timeout_kills_gate_process`: Windows `ping -n 30 127.0.0.1`, Unix `sleep 30`, `timeout = 1 s` →
    `!ok`, output contains `timed out`, and the receiver answers within 15 s.
  - `output_is_bounded`: a command printing > 200 KiB (Windows `for /L %i in (1,1,30000) do @echo xxxxxxxxxx`,
    Unix `yes xxxxxxxxxx | head -n 30000`) → `output.len() <= 2 * 64 * 1024 + 512`.
  Use `#[cfg(windows)]` / `#[cfg(unix)]` pairs where the command differs.
- [ ] **Implement** `GateJob`, `GateOutcome`, `GateExec`, `ShellGate` exactly as the design says (Windows
  `cmd /D /S /C` + `raw_arg` behind `#[cfg(windows)]`, two reader threads keeping the last 64 KiB each, 200 ms
  `try_wait` polling, `child.kill()` on timeout).
- [ ] **Verify:** `cargo test --offline --test workflow_gate_test`, global gates.
- **Done:** gate runs never block the caller thread (`start` returns immediately).

### Task 7: `submit`, `resume`, `cancel`

**Files:** Create `src/workflow/engine.rs` (this task: `SubmitReq`, `submit`, `resume`, `cancel`, `list`).
Modify `src/workflow/mod.rs` (`pub mod engine; pub use engine::*;`). Test: create `tests/workflow_test.rs` (start
it with the fakes `WfHc`, `WfGit`, `FakeGate` described in the design §Testing; `WfGit` must implement
`rev_parse`, `current_branch`, `worktree_add`, `diff_since`, `head`, `is_clean`, `touched_since`).

- [ ] **Tests first:**
  - `submit_reads_task_file_and_defaults`: tempdir repo with `.agents/tasks/abc.md` (`tier: vừa`,
    `verify: git --version`) → row `state == "queued"`, `tier == "mid"`, `gate_cmd == "git --version"`,
    `branch == "feat/abc"`, `worktree_path == <parent>/<repo dir>.wt/abc`, `base_sha == WfGit head`,
    `review_tpl == Some("reviewer")`, `docs_tpl == None`, `task_file == Some(<abs path>)`; an `actions` row
    `workflow_submit` with target `abc`.
  - `submit_gate_precedence`: explicit `gate` beats `gate:` beats `verify:` beats `default_gate`.
  - `submit_rejects_bad_input`: invalid id, relative repo, missing explicit task file, unknown tier, no gate at all,
    prose gate (`Run the checks`) → each `Err`, no row inserted.
  - `submit_refuses_active_duplicate_but_replaces_final`: second submit while `queued` → Err containing `queued`;
    after `cancel` → submit succeeds and logs `workflow_resubmit`.
  - `resume_and_cancel_rules`: `resume` on `queued` → Err; set row to `paused` with `paused_from = Some("working")`
    → `resume` → `working`, `paused_from == None`; `needs_attention` with `paused_from = Some("queued")` and
    `tier_failures = 2` → `resume` → `queued`, `tier_failures == 0`; `cancel` on `ready` → Err; `cancel` on `working`
    → `cancelled`; `WfHc` recorded no `kill`/`interrupt`.
- [ ] **Implement** per design §"Submit and task metadata". `list(store, active_only)` = `store.task_runs`.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** submissions are validated before any row is written.

### Task 8: engine part A — `queued` → `spawning` → `working`, fan-out, policy off, crash recovery

**Files:** Modify `src/workflow/engine.rs` (`Engine`, `tick`, `advance`, `begin_spawn`, `attempt_spawn`, `adopt`,
`retire`, `needs_attention`). Test `tests/workflow_test.rs`.

- [ ] **Tests first** (config: `Config::builtin()` with `policy.max_workers` set per test; templates listed by
  `WfHc::templates()`):
  - `queued_creates_worktree_and_spawns_worker`: one submitted run → `tick` → `WfGit` recorded
    `worktree_add(repo, wt, "feat/abc", base)`; `WfHc` recorded one `run` whose name is `wf-abc-w1`, cwd is the
    worktree, labels `agm.task=abc`, `agm.role=worker`, argv starts with `worker-mid` (tier mid); row `working`,
    `terminal == Some("t1")`, `spawn_name == None`; the task file was copied into `<wt>/.agents/tasks/abc.md`.
  - `existing_worktree_on_same_branch_is_reused`: `WfGit.current_branch` returns `feat/abc` → no `worktree_add`.
  - `worktree_on_other_branch_needs_attention`.
  - `fan_out_respects_max_workers`: `max_workers = 2`, three runs → one tick → exactly two `run` calls, third run
    stays `spawning`; mark one worker terminal finished in the store → next tick spawns the third.
  - `reviewer_spawn_ignores_worker_slots`: `max_workers = 1`, one live `role=worker` terminal, and a run in
    `spawning` with `spawn_role = "reviewer"`, `spawn_name = "wf-abc-r2"` → tick → one `run` named `wf-abc-r2` with
    label `agm.role=reviewer`, row `reviewing`.
  - `policy_off_does_nothing`: `store.set_setting("policy", "off")` → tick → no `run`, row still `queued`.
  - `crash_after_spawn_adopts_from_store`: put a row in `spawning` with `spawn_name = "wf-abc-w1"`, `spawn_role =
    "worker"` and a live store terminal named `wf-abc-w1` (address `t7`) → tick → no `run`, row `working`,
    `terminal == Some("t7")`.
  - `crash_after_spawn_adopts_from_hc_ls`: same but the terminal exists only in `WfHc.ls` → no `run`, terminal row
    upserted with task `abc`, role `worker`, row `working`.
  - `hc_ls_error_waits`: `WfHc.fail_ls = true` → tick → no `run`, still `spawning`.
  - `new_engine_never_respawns`: tick with engine A until `working`; drop A; build engine B; tick B three times →
    `run` count still 1.
  - `classify_spawn_error_detects_brief_undelivered`: `engine::classify_spawn_error(&anyhow::Error::from(
    actions::BriefUndelivered { address: "t5".into(), detail: "x".into() }).context("wrapped"))` →
    `SpawnError::Undelivered { address: "t5", .. }`; any other error → `SpawnError::Other(msg)`. The engine must
    route every `actions::spawn` error through this function (`pub enum SpawnError`, `pub fn classify_spawn_error`).
  - `brief_undelivered_is_recorded_not_respawned` (`#[cfg(windows)]`, in a separate file
    `tests/workflow_spawn_fallback_test.rs` that copies the child-process pattern of `tests/spawn_fallback_test.rs`:
    the parent writes `worker-fast.md` with `command: opencode --model test` into a tempdir and re-runs the test
    binary with `AGM_HC_TEMPLATES` set; the child's fake `run` fails with `cannot start "sh"` for argv[0]
    `worker-fast`, and its `get` returns `{"state":"finished"}` so `send_spawn_brief` gives up at once). Assert in the
    child: row `needs_attention`, `terminal` recorded, `paused_from == Some("working")`; a second tick makes no
    further `run`.
  - `spawn_error_needs_attention_with_spawning_resume`: `WfHc.fail_run = true` → `needs_attention`,
    `paused_from == Some("spawning")`, inbox item source `workflow`; after `resume` + successful run → adopted.
- [ ] **Implement** per design §"Engine::tick" (queued/spawning parts) and §"Restart safety". `Engine::new(exec:
  Box<dyn GateExec>) -> Engine`; `pending: HashMap<String, Receiver<GateOutcome>>`. Per-run errors are logged and do
  not stop other runs.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** no code path calls `actions::spawn` without a prior durable `spawning` CAS.

### Task 9: engine part B — `working` → gate → escalation, lint bypass, retire

**Files:** Modify `src/workflow/engine.rs`. Test `tests/workflow_test.rs`.

- [ ] **Tests first** (helper `report(store, from, kind)` inserts a `MessageRow` with `from = from`, `to = "user"`):
  - `report_moves_to_gate_and_pass_spawns_reviewer`: working run, `report("t1", "BÁO CÁO")`, `FakeGate` queued
    `ok` → tick → `attempt == 1`, `head_sha == WfGit head`, a `run` named `wf-abc-r2` with role `reviewer`, row
    `reviewing`, `stage_terminal` set.
  - `finished_worker_goes_to_gate`: worker terminal `state = "finished"` without a message → `gate_checking` →
    outcome applied.
  - `dirty_worktree_fails_gate_without_running_it`: `WfGit.clean = false` → `FakeGate.starts == 0`,
    `last_error` contains `uncommitted`, `tier_failures == 1`.
  - `eslint_disable_blocked_with_zero_llm_tokens`: `WfGit.diff` adds `+// eslint-disable-next-line` to `src/a.ts`
    → `FakeGate.starts == 0`, no `run` with role `reviewer`, `last_error` contains `eslint-disable`,
    an `actions` row `workflow_gate` with `ok = 0`.
  - `block_lint_bypass_false_skips_scan`.
  - `first_failure_sends_error_to_live_worker`: gate fail once → `WfHc` recorded `send t1 … [CHƯA ĐẠT] [ID abc]` with
    the error text; row `working`, `msg_seen_id` ≥ the id of that message; no new `run`.
  - `first_failure_with_dead_worker_respawns_same_tier`: worker finished → gate fail → next tick: `run` named
    `wf-abc-w2`, template `worker-mid`, brief contains `Previous attempt failed:` and the error text.
  - `two_failures_escalate_tier`: tier `fast`, two consecutive failing gates (worker reports twice) → `tier == "mid"`,
    `tier_failures == 0`, new `run` uses `worker-mid`; `actions` has `workflow_escalate` with detail `fast → mid`.
  - `strong_exhausted_needs_attention`: tier `strong`, two failures → `needs_attention`, `paused_from ==
    Some("queued")`, inbox item text contains `abc` and `resume`, no further `run` on later ticks.
  - `retire_kills_only_opencode`: escalation where the old worker app is `opencode` → `WfHc` recorded `kill t1` and
    the store row is finished; repeat with app `claude-code` and with app `codex` → no `kill`/`interrupt` call at
    all, no `request` inbox item from `authorize`.
  - `retire_disabled_never_kills`: `cfg.workflow.retire_workers = false` → no `kill`.
  - `pending_gate_waits`: a `FakeGate` that returns a receiver without sending → state stays `gate_checking`, a
    second tick does not start a second job (`starts == 1`).
  - `gate_restarted_after_engine_restart`: same as above, drop the engine, new engine → `starts` becomes 2 and
    `attempt` is only incremented once the outcome arrives.
- [ ] **Implement** per design §"working", §"gate_checking", `retire`.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** `src/workflow/` contains no `hc.kill(`, `hc.interrupt(`, `actions::interrupt` or `Caller::User`
  (add a test `workflow_source_has_no_direct_kill`: `include_str!` each file under `src/workflow/` and assert
  these substrings are absent).

### Task 10: engine part C — review, docs, ready, pause, timeouts

**Files:** Modify `src/workflow/engine.rs`. Test `tests/workflow_test.rs`.

- [ ] **Tests first:**
  - `review_pass_without_docs_goes_ready`: reviewer `t2` sends `ĐẠT`, `WfGit.head` unchanged → row `ready`,
    `head_sha` set; inbox item source `workflow` kind `ready` with `abc` and the 12-char head; `actions`
    `workflow_ready`; manager `ceo` (if set on the run) receives `ĐẠT` via `send`.
  - `review_pass_with_moved_head_regates`: `WfGit.head` changed after gate → `gate_checking`.
  - `review_pass_with_docs_spawns_docs_then_ready`: `docs_tpl = Some("docs")` → `run` named `wf-abc-d3` role `docs`;
    docs terminal reports `BÁO CÁO` → `ready`.
  - `review_fail_feeds_back_and_caps_rounds`: `max_review_rounds = 2`; `CHƯA ĐẠT` #1 → `working` and the worker got
    the verdict text; `CHƯA ĐẠT` #2 → `needs_attention`, `paused_from == Some("queued")`.
  - `reviewer_exit_without_verdict_needs_attention`: reviewer finished → `needs_attention`, `paused_from ==
    Some("spawning")`, `spawn_role == Some("reviewer")`; `resume` + tick → a new reviewer `run`.
  - `question_pauses_and_resume_continues`: worker sends `HỎI` → `paused`, `paused_from == Some("working")`, ticks do
    nothing; worker then sends `BÁO CÁO`; `resume` → tick → `gate_checking` (the report sent while paused is seen).
  - `blocked_status_pauses`: worker terminal `status = "blocked"` → `paused`.
  - `stage_timeout_needs_attention`: `stage_timeout_min = 1`, tick at `stage_ms + 61_000` → `needs_attention`,
    `paused_from == Some("working")`; no `kill`.
  - `ready_requires_clean_worktree`.
  - `cancel_during_gate_drops_pending_job`.
- [ ] **Implement** per design §"reviewing", §"docs_updating", `finalize_ready`, `pause`, `needs_attention`, timeouts.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** every transition in the design's diagram has at least one test.

### Task 11: full-pipeline and restart regression tests

**Files:** Test `tests/workflow_test.rs` only (fix the engine if a test exposes a bug).

- [ ] **Tests:**
  - `happy_path_end_to_end`: submit → tick (worker) → report → tick (gate pass, reviewer) → `ĐẠT` → tick → `ready`.
    Total `run` calls = 2; exactly one inbox item `ready`.
  - `restart_at_every_step_never_double_spawns`: run the happy path, but after **every** tick drop the engine and
    create a new one (same store, same `WfHc`) → total `run` calls still 2, final state `ready`.
  - `crash_between_cas_and_run`: simulate by setting the row to `spawning` with `spawn_name = wf-abc-w1` but no
    terminal anywhere and `WfHc.ls` empty → tick → exactly one `run` named `wf-abc-w1`.
  - `two_runs_in_parallel_progress_independently`.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** the "daemon restart never double-spawns" acceptance criterion is covered by name.

### Task 12: daemon integration + `agm done --source workflow`

**Files:** Modify `src/ops.rs` (`daemon_loop`), `src/actions.rs` (`normalize_done_source`). Tests:
`tests/workflow_test.rs`, `tests/actions_test.rs`.

- [ ] **Tests first:**
  - `daemon_loop_ticks_workflow_after_rotation` (source test, like `mcp_source_never_builds_user_caller`):
    `let src = include_str!("../src/ops.rs");` find the index of `rotation::tick(` and of `workflow.tick(`; assert
    both exist and rotation comes first; assert `ShellGate` appears in `src`.
  - `done_source_accepts_workflow`: `normalize_done_source("Workflow") == Some("workflow".into())`.
- [ ] **Implement:** in `daemon_loop` after `let git = GitCli;`:
  `let mut workflow = agmag::workflow::Engine::new(Box::new(agmag::workflow::gate::ShellGate));` and after the
  rotation line: `report("workflow", workflow.tick(store, cfg, &hc, &git, now));`. Add `"workflow"` to the match in
  `normalize_done_source`.
- [ ] **Verify:** global gates. Manual smoke (optional): `agm daemon` starts and prints no workflow error with an
  empty `task_runs`.
- **Done:** the daemon advances runs every `--interval`.

### Task 13: CLI `agm workflow`

**Files:** Modify `src/main.rs` (**CRLF file**), `src/ops.rs`. Test `tests/cli_test.rs`.

- [ ] **Tests first** (use the existing `sandbox` + `agm_env` helpers; create a real git repo in the tempdir with one
  commit; gate `git --version`):
  - `cli_workflow_submit_ls_show_cancel`: `workflow submit abc --repo <repo> --gate "git --version" --json` → JSON
    with `task_id == "abc"`, `state == "queued"`; `workflow ls --json` → array of 1; `workflow show abc --json` has
    `gate_cmd`; `workflow cancel abc` exits 0; `workflow ls --json` → `[]`; `workflow ls --all --json` → 1 row
    `cancelled`.
  - `cli_workflow_resume_rejects_queued`: exit code 1, stderr mentions `abc`.
  - `cli_workflow_submit_rejects_prose_gate`: `--gate "Run the checks"` → exit 1, `workflow ls --all --json` → `[]`.
  - Extend `cli_help_is_english_for_every_command` with `["workflow"]`, `["workflow","submit"]`,
    `["workflow","ls"]`, `["workflow","show"]`, `["workflow","resume"]`, `["workflow","cancel"]`.
- [ ] **Implement:** `Cmd::Workflow { #[command(subcommand)] cmd: WorkflowCmd }` with the flags of the design's CLI
  section (English doc comments). `ops::workflow_submit/ls/show/resume/cancel` print a `comfy_table` (reuse `table()`
  in `main.rs` or `ops::print_json`) or JSON via `emit`. Actor = `ops::hc_terminal().unwrap_or("user")`. `submit`
  uses `agmag::git::GitCli`.
- [ ] **Verify:** `cargo test --offline --test cli_test`, global gates; `git ls-files --eol src/main.rs` still
  `i/crlf`.
- **Done:** all five subcommands work with and without `--json`.

### Task 14: MCP `agm_workflow_submit` and `agm_workflow_status`

**Files:** Modify `src/mcp.rs`. Test `tests/mcp_test.rs`.

- [ ] **Tests first:**
  - Rename `tool_list_is_exactly_the_phase1_set` → `tool_list_is_exactly_the_current_set` and append
    `"agm_workflow_submit", "agm_workflow_status"` (10 names, this order).
  - `workflow_submit_tool_inserts_queued_run`: tempdir repo (real git, one commit) and `McpCtx.git` = `GitCli`
    (build a ctx with `git: &agmag::git::GitCli`), args `{task_id, repo_cwd, gate_cmd: "git --version"}`,
    `caller_terminal = Some("ceo-1")` → result `state == "queued"`, `manager == "ceo-1"`.
  - `workflow_submit_refuses_worker_caller`: store terminal `t9` with `role = "worker"`, caller `t9` → `isError`,
    text contains `worker`; no row.
  - `workflow_submit_requires_absolute_repo`.
  - `workflow_status_lists_runs_and_rejects_unknown_id`.
  - `no_tool_call_ever_kills`: add both tools to its `calls` array.
  - `unknown_argument_keys_are_rejected` still passes for the new tools (add one case).
- [ ] **Implement:** two `tool(...)` entries in `tool_definitions()` (descriptions in English; `repo_cwd`
  description "absolute path to the main checkout"), two match arms in `call_tool`. Worker check: copy the logic of
  `branches::ensure_writer` (`store.terminal(caller)` with `role == Some("worker")`, trimmed lowercase) into a small
  `fn refuse_worker(ctx, what) -> Result<(), ToolError>`. Config via `crate::config::Config::load(&ctx.cfg_path)`.
- [ ] **Verify:** `cargo test --offline --test mcp_test`, global gates.
- **Done:** 10 tools; still no kill/interrupt/cleanup tool; `mcp_source_never_builds_user_caller` passes.

### Task 15: `agm log --grep/--task/--kind`

**Files:** Create `src/history.rs`. Modify `src/lib.rs` (`pub mod history;`), `src/main.rs` (**CRLF**). Tests:
create `tests/history_test.rs`; `tests/cli_test.rs`.

- [ ] **Tests first:**
  - `like_pattern_escapes_wildcards`: `like_pattern("50%_a\\b") == "%50\\%\\_a\\\\b%"`.
  - `grep_matches_actions_messages_and_last_error`: seed one action (detail `boom here`), one message (text
    `Boom`), one task_run with `last_error = "BOOM in gate"`, one unrelated row of each → `search(grep "boom")`
    returns 3 hits, newest first, sources `action`, `message`, `workflow`.
  - `task_filter`: action `spawn` with detail `worker-mid task=abc role=worker`, action with target `abc`, action with
    detail `task=abcd role=x`, message with `task = Some("abc")`, run `abc` with last_error → `--task abc` returns
    4 hits (not the `abcd` one).
  - `kind_filter_maps_english_message_kinds`: message kind `BÁO CÁO` matches `kind = "REPORT"` and
    `kind = "BÁO CÁO"`; action kind `workflow_gate` matches `kind = "WORKFLOW_GATE"`.
  - `filters_combine_with_and` and `limit_is_respected`.
  - `search_is_fast_enough`: seed 5,000 actions and 5,000 messages in one transaction, then time
    `search(grep "needle")` → `< 200 ms` (debug build bound; the 2 ms target is for release, see design).
  - CLI `cli_log_grep_json`: in the sandbox, `agm send user --type "BÁO CÁO" --task abc hello world` (sends to inbox,
    no hc needed), then `agm log --grep hello --json` → array with one `message` hit.
  - CLI `cli_log_rejects_session_with_filters_and_requires_one`: `log s-1 --grep x` → exit 1; `log` alone → exit 1
    (stderr contains `usage`); `log s-1 --json` still works (existing test `cli_log` style).
  - CLI `cli_log_search_does_not_scan`: in a sandbox whose codex/claude dirs hold logs, `agm log --grep x --json`
    then `agm ls --json --days 36500`… simpler: after `agm log --grep x`, open `home/agm.db` with rusqlite and
    assert `SELECT COUNT(*) FROM sessions` is 0.
- [ ] **Implement** per design §"agm log search". In `main.rs`: `session: Option<String>` (positional, optional),
  `#[arg(long)] grep`, `#[arg(long)] task`, `#[arg(long)] kind`; change the scan match arm to
  `Cmd::Quota { .. } | Cmd::Log { session: Some(_), .. } => Some(now - SCAN_DAYS * DAY_MS)`. Human table via
  `table(&["time (UTC)", "source", "kind", "actor → target", "text"])`, `hhmm(ts_ms)`.
- [ ] **Verify:** `cargo test --offline --test history_test --test cli_test`, global gates; `git ls-files --eol src/main.rs`.
- **Done:** `agm log <session>` behaves exactly as in 0.5.0.

### Task 16: release 0.6.0 — version, CHANGELOG, docs

**Files:** `Cargo.toml` (`version = "0.6.0"`), `Cargo.lock` (updated by `cargo build --offline`), `CHANGELOG.md`
(**CRLF**, Vietnamese like the existing entries), `README.md`, `README_vi.md`, `AGM-UPGRADE-SPEC.md` (status line
only).

- [ ] **CHANGELOG:** move the current `[Unreleased]` items under a new `## [0.6.0] - <today>` heading together with
  new "Thêm mới" bullets: `agm workflow submit|ls|show|resume|cancel` + daemon engine (states, gate 0 token, lint
  bypass block, tier escalation after 2 gate failures, restart-safe spawns, pause/resume, `[workflow]` config);
  MCP `agm_workflow_submit`/`agm_workflow_status` (10 tools; workers refused for submit); `agm log --grep/--task/--kind`;
  schema v6 (`task_runs`). Leave an empty `## [Unreleased]` on top.
- [ ] **README.md / README_vi.md:** §7 command table rows for `agm workflow …` and the new `agm log` form; §6 MCP
  tool table rows for the two tools and "10 tools"; §10 configuration: the `[workflow]` block from the design;
  §11 safety: add git worktrees created by `agm workflow` (and the copied `.agents/tasks/<id>.md`) to the list of
  places agm writes outside `~/.agmag/` (it is "five places" today — update the count), and state that the engine
  stops only OpenCode workers via the same authorization as `agm kill`.
- [ ] **AGM-UPGRADE-SPEC.md:** in the `**Trạng thái:**` line add that Phase 2 shipped as `agm 0.6.0` with a link to
  the design doc. Do not rewrite the rest.
- [ ] **Verify:**
  ```
  cargo build --offline
  cargo test --offline
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  git ls-files --eol CHANGELOG.md README.md README_vi.md Cargo.toml
  ```
  and `target/debug/agm --version` prints `agm 0.6.0`; MCP `initialize` reports `serverInfo.version == "0.6.0"`.
- **Done:** version 0.6.0, docs describe every new command/flag/config key, all gates green.

## Acceptance checklist (from AGM-UPGRADE-SPEC.md §4, Phase 2 row)

- [ ] Full state transitions with mock `Hc` and mock git/command — Tasks 8–11.
- [ ] Gate fails twice → tier escalates — Task 9 `two_failures_escalate_tier`.
- [ ] `eslint-disable` in diff blocked with 0 LLM tokens — Task 9 `eslint_disable_blocked_with_zero_llm_tokens`.
- [ ] `agm log --grep` fast — Task 15 `search_is_fast_enough` (+ manual release timing).
- [ ] Simulated reboot never double-spawns — Task 11 `restart_at_every_step_never_double_spawns`,
  Task 8 crash-recovery tests.
