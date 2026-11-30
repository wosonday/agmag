# agm Phase 4 — deferred workflow, skills/MCP and process-safety items — implementation plan

> For the implementing agent: work task by task, in order. Each task is one commit on the Phase 4 branch. Write the
> listed failing tests first, run them and watch them fail, implement, then run the verification commands. Do not
> start a task while the previous one is red. Steps use checkbox (`- [ ]`) syntax.

**Prerequisite:** `agm --version` prints `agm 0.7.0`; `src/skills.rs`, `src/proc.rs` and `src/workflow/` exist; the
MCP server lists 10 tools. Branch from `main`. If `chore/ci-techdebt` has been merged, branch after that merge; if not,
expect conflicts in the `queued` arm of `advance` (`src/workflow/engine.rs`) and in `tests/workflow_test.rs` later.

**Goal:** agm 0.8.0 — gate shell choice, review record + `.agents/`-only HEAD rule, gate re-run after the docs stage,
opt-in `BRANCHES.md` auto-ready, opt-in auto-resume, FTS5 trigram `agm log --grep`, percent-decoded `skill://` URIs,
built-in `agm-*` skills, MCP prompts, provider block for managed Claude/Codex successors, Linux pidfd termination.

**Design (normative):** `docs/superpowers/specs/2026-11-30-agm-phase4-design.md`. Where this plan and the design
disagree, the design wins; report the conflict in the commit message. The design lists the open questions and the
chosen defaults — implement the defaults.

**Tech stack:** Rust 2024, `rusqlite` 0.43 (bundled SQLite 3.54.1, FTS5 enabled), `serde`/`serde_json`, `toml`,
`clap` derive, `libc` (unix only), `windows-sys` (windows only). No new crate.

## Global constraints (apply to every task)

- Synchronous crate (no tokio), no new dependency; `Cargo.toml` dependency tables unchanged (only `version` changes,
  in Task 14). Must build with `cargo test --offline`.
- After every task, all three must pass:
  ```
  cargo fmt --check
  cargo clippy --offline --all-targets -- -D warnings
  cargo test --offline
  ```
- `actions::authorize` stays fail-closed; MCP paths run as `Caller::Agent`; `src/mcp.rs` never builds `Caller::User`
  and never calls `actions::kill`/`actions::interrupt`/`execute_cleanup_batch`/`reply`/`dismiss`.
- Never kill or interrupt Claude Code or Codex. Do not add any new call to `Hc::kill`, `Hc::interrupt`,
  `actions::kill` or `actions::interrupt`. The tests `workflow_source_has_no_direct_kill` (workflow) and
  `no_tool_call_ever_kills` (MCP) must keep passing unchanged. **Sole exception (user decision 2026-11-30, Task 13):**
  `codex_quota::fetch_usage` may stop the `codex app-server --stdio` child it spawned in the same call, through its own
  `Child` handle, after an exact identity check. Interactive Codex/Claude sessions stay protected on every path.
- Config backward compatible: new keys live in the existing `#[serde(default)]` structs with `Default` values; a 0.7.0
  `providers.toml` must load unchanged (add a test where the task touches config).
- DB migrations forward-only inside the existing `BEGIN IMMEDIATE` block of `Store::initialize`, each with a test that
  migrates a populated older DB.
- Line endings: new files LF. `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are committed CRLF and must stay CRLF;
  every other touched file is LF. Check `git ls-files --eol <changed files>` and make sure `git diff --stat` shows no
  whole-file rewrites. If you edit with a script, write with `newline=''` (Python) or use an editor that keeps endings.
- Clap help in English and ASCII (except the Vietnamese message codes); tests assert stable tokens.
- New Markdown files (Task 9 assets) must pass `python scripts/lint_harness.py` with no new errors.
- Commit message: `feat(phase4): task N - <title>`; end with the attribution line your session requires.

## Review focus

1. Task 2: an agent caller can never pick the gate shell; `sh`/`bash` on Windows never resolve to the WSL launcher in
   `%SystemRoot%`.
2. Tasks 3–4: a review commit that only touches `.agents/` must not loop the reviewer; a post-docs gate failure must
   not escalate tiers or spawn workers.
3. Task 5: the 0.4.1 `BRANCHES.md` guard is called, never re-implemented or bypassed; a refusal leaves the run `ready`.
4. Task 6: `needs_attention` never auto-resumes; a failed `agm reply` never resumes.
5. Task 8: every decoded segment is re-validated before any filesystem access.
6. Task 11: the rotation never sends the handoff request while the successor's provider is blocked; no kill/interrupt.
7. Task 12: the pidfd is opened **before** the identity check; any `pidfd_open` error other than `ESRCH` means "do
   not signal".

## Task overview

| Task | Title | Suggested worker |
|---|---|---|
| 1 | Schema v7, `TaskRun` columns, `[workflow]` keys, `SubmitReq: Default` | cheap model |
| 2 | Gate shell choice | Codex |
| 3 | Review record and the `.agents/`-only HEAD rule | Codex |
| 4 | Re-run the gate after the docs stage | Codex |
| 5 | `BRANCHES.md` auto-ready on `ready` | Codex |
| 6 | Opt-in auto-resume of paused runs | cheap model |
| 7 | Schema v8: FTS5 trigram search for `agm log --grep` | cheap model |
| 8 | Percent-decoding of `skill://` URIs | cheap model |
| 9 | Built-in `agm-*` skills | cheap model |
| 10 | MCP prompts | cheap model |
| 11 | Provider block for managed Claude/Codex successors | Codex |
| 12 | Linux pidfd-based termination | Codex |
| 13 | Owned `codex app-server` cleanup | Codex |
| 14 | Release 0.8.0 | cheap model |

Tasks 7, 8, 9–10, 11, 12 and 13 only depend on Task 1 (schema numbering) and can be done in any order after it; Tasks 2–6
are sequential.

---

### Task 1: Schema v7, `TaskRun` columns, `[workflow]` keys, `SubmitReq: Default`

**Files:** Modify `src/store/mod.rs`, `src/store/workflow.rs`, `src/config.rs`, `src/workflow/engine.rs`
(`SubmitReq` derive only). Tests: `tests/store_v2_test.rs`, `tests/store_test.rs`, `tests/workflow_store_test.rs`,
`tests/config_test.rs`.

**Symbols:** `pub const SCHEMA_VERSION: i64 = 7` (was private `6`); `TaskRun.gate_shell: Option<String>`,
`TaskRun.docs_done: bool`, `TaskRun.review_ref: Option<String>`, `TaskRun.branch_entry: Option<String>`;
`WorkflowCfg.gate_shell: String`, `.regate_after_docs: bool`, `.update_branches: bool`, `.auto_resume: String`;
`#[derive(Debug, Clone, Default)] pub struct SubmitReq`.

- [ ] **Tests first:**
  - `tests/store_v2_test.rs::migrates_v6_to_v7_and_keeps_task_runs`: open a temp file DB with `Store::open`, insert a
    `TaskRun` (`..Default::default()` plus required strings), then on the raw connection
    `ALTER TABLE task_runs DROP COLUMN gate_shell` (same for `docs_done`, `review_ref`, `branch_entry`) and
    `PRAGMA user_version = 6`; drop the store, reopen → `user_version == agmag::store::SCHEMA_VERSION`, the four
    columns exist (`pragma_table_info`), the row is intact, `docs_done` reads `false`, the others `None`.
  - Replace every literal `6` asserted as the schema version in `tests/store_test.rs` and `tests/store_v2_test.rs`
    with `agmag::store::SCHEMA_VERSION` (re-export it: `pub use` from `src/store/mod.rs` if it is not reachable).
  - `tests/workflow_store_test.rs::new_columns_round_trip_and_cas`: insert a run with `gate_shell = Some("pwsh")`,
    `docs_done = true`, `review_ref = Some(".agents/reviews/abc-1.md@0123456789ab")`,
    `branch_entry = Some("repo/abc")` → `task_run` returns them; `cas_task_run` changes all four and they persist.
  - `tests/config_test.rs::workflow_phase4_defaults`: builtin config and a file without the keys →
    `gate_shell == ""`, `regate_after_docs`, `!update_branches`, `auto_resume == "off"`.
  - `tests/config_test.rs::workflow_phase4_values_validate`: `gate_shell = "PWSH"` and `auto_resume = "answered"` load;
    `gate_shell = "fish"` → `Err` containing `gate_shell`; `auto_resume = "maybe"` → `Err` containing `auto_resume`.
- [ ] **Implement:**
  - `Store::initialize`: the `if version < 7` block from the design (uses `Self::add_column_if_missing`).
  - `src/store/workflow.rs`: append the four columns after `updated_ms` in `TASK_RUN_COLS`, `task_run_from` (indices
    28–31), `insert_task_run` (32 placeholders) and `cas_task_run` (all mutable columns).
  - `WorkflowCfg`: four fields + `Default` values (`""`, `true`, `false`, `"off"`); `validate()` checks `gate_shell`
    against `cmd, pwsh, powershell, sh, bash` or empty and `auto_resume` against `off, answered` (trimmed, ASCII
    case-insensitive), messages as in the design. Task 2 replaces the literal list with `GateShell::parse`.
  - `SubmitReq`: add `#[derive(Debug, Clone, Default)]` (no new fields yet).
- [ ] **Verify:** `cargo test --offline --test store_v2_test --test store_test --test workflow_store_test --test config_test`,
  then the three global gates.
- **Done:** a 0.7.0 DB migrates to v7 without data loss; a 0.7.0 `providers.toml` loads; no behaviour change yet.

### Task 2: Gate shell choice

**Files:** Modify `src/workflow/meta.rs`, `src/workflow/gate.rs`, `src/workflow/engine.rs`, `src/workflow/mod.rs`
(re-exports), `src/config.rs` (use `GateShell::parse`), `src/main.rs` (CRLF), `src/ops.rs` (`SubmitReq` literal),
`src/mcp.rs` (`SubmitReq` literal gets `..Default::default()`). Tests: `tests/workflow_meta_test.rs`,
`tests/workflow_gate_test.rs`, `tests/workflow_test.rs`, `tests/cli_test.rs`.

**Symbols:** `GateShell`, `GateShell::{parse, as_str, resolve}`, `ShellInvocation`, `resolve_shell_program`,
`shell_invocation`, `gate_preflight_for`, `find_on_path` (refactor of `on_path`), `GateJob.shell`,
`SubmitReq.gate_shell`, CLI `--gate-shell`.

- [ ] **Tests first:**
  - `workflow_meta_test::gate_shell_parse_and_resolve`: `""` → `Platform`; `"cmd"`, `" PWSH "`, `"powershell"`,
    `"sh"`, `"Bash"` parse; `"fish"` → `None`; `Platform.resolve()` is `Cmd` under `#[cfg(windows)]` and `Sh` under
    `#[cfg(unix)]`; `as_str` round-trips.
  - `workflow_meta_test::shell_invocation_argv`: `Cmd` → args `["/D","/S","/C"]`, `raw_arg == Some("\"cargo test\"")`;
    `Pwsh` → args `["-NoLogo","-NoProfile","-NonInteractive","-Command", script]` where `script` starts with
    `$ErrorActionPreference = 'Stop'; cargo test;` and ends with `if ($LASTEXITCODE) { exit $LASTEXITCODE }`;
    `Bash` → `["-c","cargo test"]`, `raw_arg == None`.
  - `workflow_meta_test::preflight_accepts_cmdlets_only_for_powershell`: `gate_preflight_for("Get-ChildItem", Pwsh)`
    is `Ok`; `gate_preflight_for("Get-ChildItem", Sh)` is `Err`; `gate_preflight("git --version")` still `Ok`.
  - `#[cfg(windows)] workflow_meta_test::bash_never_resolves_to_system32`: if `resolve_shell_program(Bash)` is
    `Some(p)`, `p` does not start (case-insensitively) with `%SystemRoot%`.
  - `workflow_gate_test::pwsh_gate_exit_codes` (skip with `eprintln!("skip: pwsh not on PATH")` when
    `resolve_shell_program(Pwsh)` is `None`): `Write-Output hi` → ok, output contains `hi`; `exit 3` → not ok, output
    contains `exit 3`; `Get-Item does-not-exist-xyz` → not ok.
  - `workflow_gate_test::bash_gate_runs` (skip when `Bash` is unavailable): `echo $((1+2))` → ok, output contains `3`.
  - `workflow_gate_test::missing_shell_fails_gate`: a `GateJob` whose shell cannot be resolved (use `Pwsh` on a
    machine without it, or temporarily set `PATH` to an empty temp dir inside a child process test — prefer the skip
    pattern if neither is reliable) → `ok == false`, output contains `not found on PATH`.
  - Update every `GateJob { … }` literal in `tests/workflow_gate_test.rs` with `shell: GateShell::Platform`.
  - `workflow_test::submit_gate_shell_rules`: user caller with `gate_shell: Some("fish")` → `Err` containing
    `unknown gate shell`; `Caller::Agent(None)` with `gate_shell: Some("cmd")` (and an allow-listed gate) → `Err`
    containing `chosen by the user`, no `task_runs` row; config `gate_shell = "cmd"` (Windows) / `"sh"` (Unix) with
    no request value → stored `gate_shell == Some(<that>)`; default config → stored `None`.
  - `workflow_test::engine_passes_gate_shell_to_job`: make `FakeGate` record the `GateJob.shell` of every `start`;
    a run with `gate_shell = Some("pwsh")` → the recorded shell is `GateShell::Pwsh`.
  - `cli_test`: `agm workflow submit --help` mentions `--gate-shell`; help stays ASCII.
- [ ] **Implement** per design §"Gate shell":
  - `meta.rs`: the enum and helpers; refactor `on_path` into `find_on_path(token) -> Option<PathBuf>` (keep
    `PATHEXT` handling); `resolve_shell_program` skips `%SystemRoot%` candidates for `Sh`/`Bash` on Windows;
    `gate_preflight(cmd)` delegates to `gate_preflight_for(cmd, GateShell::Platform)`.
  - `gate.rs`: `GateJob.shell`; in `run_gate` resolve the program once (fail outcome if `None`), build each segment's
    `Command` from `shell_invocation`; keep `.process_group(0)` on Unix and every timeout/kill/reader line unchanged.
  - `engine.rs`: `check_gate` passes the parsed `run.gate_shell`; `submit_with_hc` applies the five submit steps from
    the design (agent refusal first, then parse, availability, `gate_preflight_for`, stored value).
  - `config.rs`: `WorkflowCfg::validate` uses `GateShell::parse(&self.gate_shell).is_some()`.
  - `main.rs` (CRLF): `WorkflowCmd::Submit` gains `#[arg(long)] gate_shell: Option<String>` with the design's help
    text, passed into `SubmitReq`. `mcp.rs` and `ops.rs` literals: add `..Default::default()`.
- [ ] **Verify:** `cargo test --offline --test workflow_meta_test --test workflow_gate_test --test workflow_test --test cli_test`,
  then the global gates. Run `git ls-files --eol src/main.rs` (must stay `i/crlf`).
- **Done:** default behaviour identical to 0.7.0 (`cmd /D /S /C` on Windows, `sh -c` on Unix); `pwsh`/`bash` work when
  installed; agents cannot choose a shell.

### Task 3: Review record and the `.agents/`-only HEAD rule

**Files:** Modify `src/workflow/meta.rs` (`reviewer_brief`), `src/workflow/engine.rs` (`head_moved`, `review_pass`,
`finalize_ready`). Tests: `tests/workflow_meta_test.rs`, `tests/workflow_test.rs`.

**Symbols:** `fn head_moved(git: &dyn Git, run: &TaskRun) -> Result<bool>` (private), `TaskRun.review_ref`.

- [ ] **Tests first:**
  - Extend `WfGit` in `tests/workflow_test.rs`: field `outside: RefCell<Result<Vec<String>, String>>` defaulting to
    `Ok(vec!["src/lib.rs".into()])`, and `fn changed_outside_agents(&self, _, _) -> Result<Vec<String>>` returning it
    (`Err(s)` → `bail!(s)`); field `files_at_head: RefCell<HashMap<String, String>>` and `fn file_at_head` returning
    `Ok(files_at_head.get(path).cloned())`. Existing tests must still pass unchanged.
  - `workflow_meta_test::reviewer_brief_names_review_record`: run with `task_id = "abc"`, `review_rounds = 1`,
    `head_sha = Some("0123456789abcdef…")` → brief contains `.agents/reviews/abc-2.md` and `0123456789ab`.
  - `workflow_test::review_commit_inside_agents_does_not_regate`: `GateFixture`; pass the gate; set `git.head` to a new
    SHA and `git.outside` to `Ok(vec![])`; `ĐẠT` from the reviewer → state `ready`; `review_ref ==
    Some(".agents/reviews/abc-1.md@<gated sha>")`; `FakeGate` started only once; `head_sha` is the new HEAD.
  - `workflow_test::review_head_check_error_regates`: same but `outside = Err("boom")` → `gate_checking`.
  - `workflow_test::second_round_review_record_number`: one `CHƯA ĐẠT`, worker reports, gate passes again, `ĐẠT` →
    `review_ref` starts with `.agents/reviews/abc-2.md@`.
  - Existing `review_pass_with_moved_head_regates` must stay green (default `outside` is non-empty).
- [ ] **Implement:** append the review-record line to `reviewer_brief` (exact text in the design); add `head_moved`;
  in `review_pass` set `review_ref` first, then use `head_moved` instead of the SHA comparison; in `finalize_ready`
  use `head_moved` for `stage == "reviewing"`.
- [ ] **Verify:** `cargo test --offline --test workflow_test --test workflow_meta_test`, then the global gates.
- **Done:** reviewers can commit their record under `.agents/` without triggering a new gate/review cycle.

### Task 4: Re-run the gate after the docs stage

**Files:** Modify `src/workflow/engine.rs` (`finish_docs`, `advance_stage`, `apply_gate_outcome`). Tests:
`tests/workflow_test.rs`.

**Symbols:** `fn finish_docs(...)` (private), `TaskRun.docs_done`, `WorkflowCfg.regate_after_docs`, action
`workflow_docs`.

- [ ] **Tests first** (helper: a `GateFixture` with `docs_tpl = Some("docs")`, gate passed, reviewer `ĐẠT`, state
  `docs_updating`, as in `review_pass_with_docs_spawns_docs_then_ready`):
  - Change `review_pass_with_docs_spawns_docs_then_ready` to set `f.cfg.workflow.regate_after_docs = false` first
    (it now documents the opt-out path) — its assertions stay the same.
  - `docs_commit_regates_then_ready`: docs moves `git.head` (default `outside` non-empty), reports `BÁO CÁO` → state
    `gate_checking`, `docs_done == true`, action `workflow_docs` logged; queue a passing gate → `ready`; no new
    `hc.run` after the docs spawn (count `f.hc.runs`); `FakeGate` started twice in total.
  - `docs_regate_failure_needs_attention_without_escalation`: as above but the gate fails → `needs_attention`,
    `paused_from == Some("gate_checking")`, `tier` and `tier_failures` unchanged, no `send` call to the worker
    terminal containing `Gate attempt`; `resume` → `gate_checking`; passing gate → `ready`.
  - `docs_without_code_change_goes_ready`: docs moves HEAD but `outside = Ok(vec![])` → `ready` directly, gate not
    restarted.
  - `docs_terminal_exit_also_regates`: docs terminal finishes (`store.finish_terminal`) without a message after moving
    HEAD → `gate_checking`.
- [ ] **Implement** `finish_docs` and the `docs_done` branches of `apply_gate_outcome` exactly as in the design.
  Replace both `finalize_ready` calls for the docs stage in `advance_stage` (message `BÁO CÁO`/`ĐẠT` and terminal not
  live) with `finish_docs`.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, then the global gates.
- **Done:** a docs commit that changes code is gated before `ready`; failures need a human, never a new worker.

### Task 5: `BRANCHES.md` auto-ready on `ready`

**Files:** Modify `src/workflow/engine.rs` (`SubmitReq.branch_entry`, `default_branch_entry`, `publish_ready`,
`branch_ready`), `src/workflow/mod.rs` (re-export `default_branch_entry`), `src/main.rs` (CRLF, `--branch-entry`),
`src/mcp.rs` (`branch_entry` property). Tests: `tests/workflow_test.rs`, `tests/mcp_test.rs`, `tests/cli_test.rs`.

**Symbols:** `pub fn default_branch_entry(repo_cwd: &str, task_id: &str) -> String`, `fn branch_ready(...)`,
`publish_ready(store, cfg, hc, git, run, now)` (adds `git`), actions `workflow_branch`, inbox `(workflow, branch)`.

- [ ] **Tests first:**
  - `workflow_test::default_branch_entry_sanitizes`: `("/x/My Repo", "abc")` → `"my-repo/abc"`; `("/x/agmag", "t1")` →
    `"agmag/t1"` (use OS-appropriate absolute paths built with `Path::join`).
  - `workflow_test::submit_validates_branch_entry`: `branch_entry: Some("Bad Entry")` → `Err`; `Some("repo/abc")` →
    stored.
  - `workflow_test::ready_updates_branches_when_enabled`: `GateFixture`, `cfg.workflow.update_branches = true`; create
    `<repo_cwd>/BRANCHES.md` with `# BRANCHES\n`; set `git.outside = Ok(vec![])` and
    `git.files_at_head[".agents/reviews/abc-1.md"] = "review of <first 12 chars of head>"`; pass gate, reviewer `ĐẠT`
    → state `ready`; `branches::get(file, &default_branch_entry(...))` has `status = ready`, `head = <head_sha>`,
    `review = .agents/reviews/abc-1.md@<gated sha>`; actions contain `workflow_branch` with `ok = 1` and a `branch`
    action whose actor is `agm-workflow`.
  - `workflow_test::branches_refusal_leaves_run_ready_and_opens_inbox`: same but `files_at_head` empty (guard refuses)
    → state `ready`; an open inbox item with source `workflow` whose text contains `BRANCHES.md was not updated` and
    `agm branch set`; `BRANCHES.md` unchanged.
  - `workflow_test::branches_missing_file_or_no_review_stage`: no `BRANCHES.md` → inbox text contains `not found`;
    `review_tpl = None` → inbox text contains `no review record`.
  - `workflow_test::branches_untouched_when_disabled`: default config → file unchanged, no `workflow_branch` action.
  - `mcp_test`: `agm_workflow_submit` schema lists `branch_entry`; an invalid `branch_entry` → `isError: true`.
  - `cli_test`: `agm workflow submit --help` mentions `--branch-entry`.
- [ ] **Implement** per design §"`BRANCHES.md` auto-ready". Call `crate::branches::update` with
  `Duration::from_secs(5)` and `Some(WORKFLOW_ACTOR)`; never call `check_ready` or edit the file yourself.
- [ ] **Verify:** `cargo test --offline --test workflow_test --test mcp_test --test cli_test --test branches_test`, then
  the global gates; `git ls-files --eol src/main.rs` stays CRLF.
- **Done:** with `update_branches = true` a reviewed run marks its entry `ready` through the unchanged guard; any
  refusal is visible in the inbox with the manual command.

### Task 6: Opt-in auto-resume of paused runs

**Files:** Modify `src/store/workflow.rs` (`answered_since`), `src/workflow/engine.rs` (`maybe_auto_resume`, `advance`
arm). Tests: `tests/workflow_store_test.rs`, `tests/workflow_test.rs`.

**Symbols:** `Store::answered_since(&self, terminals: &[String], after_id: i64, since_ms: i64) -> Result<bool>`,
`fn maybe_auto_resume(...)`, `WorkflowCfg.auto_resume`.

- [ ] **Tests first:**
  - `workflow_store_test::answered_since_rules`: message to `t1` from `ceo` with id > watermark → true; message to `t1`
    from `t1` → false; message with id <= watermark → false; action `reply` target `t1` ok=1 at `ts >= since` → true;
    same with ok=0 → false; reply before `since` → false; name and address both accepted in `terminals`.
  - `workflow_test::auto_resume_off_keeps_paused`: `question_pauses…` setup; `actions::send` from `ceo` to `t1` → after
    a tick still `paused`.
  - `workflow_test::auto_resume_answered_by_message`: `cfg.workflow.auto_resume = "answered"`; pause by `HỎI`; send an
    answer from `ceo` to `t1` → next tick `working`, `paused_from == None`, an action `workflow_resume` by
    `agm-workflow` with detail containing `auto`.
  - `workflow_test::auto_resume_answered_by_reply`: pause via blocked status, then set status back to `idle` and log
    `store.log_action("user", "reply", "t1", "yes", true, now)` → resumes; with `ok = false` → stays paused.
  - `workflow_test::auto_resume_requires_live_unblocked_terminal`: answer exists but the terminal is finished, or its
    status is still `blocked` → stays paused.
  - `workflow_test::needs_attention_never_auto_resumes`: a stage timeout (`needs_attention`) followed by an answer →
    unchanged.
- [ ] **Implement** per design §"Auto-resume". Use `cas_task_run(run, "paused")`; log only when the CAS wins. No
  `hc` call of any kind in this path.
- [ ] **Verify:** `cargo test --offline --test workflow_store_test --test workflow_test`, then the global gates.
- **Done:** with `auto_resume = "answered"` answered questions continue automatically; the default is unchanged.

### Task 7: Schema v8 — FTS5 trigram search for `agm log --grep`

**Files:** Create `src/store/schema_v8.sql`; modify `src/store/mod.rs` (`SCHEMA_VERSION = 8`, `if version < 8`),
`src/history.rs`. Tests: `tests/history_test.rs`, `tests/store_test.rs`, `tests/store_v2_test.rs`.

**Symbols:** `pub fn fts_phrase(s: &str) -> String` in `src/history.rs`; tables `actions_fts`, `messages_fts`;
triggers `actions_fts_ai/_ad/_au`, `messages_fts_ai/_ad/_au`.

- [ ] **Tests first:**
  - `history_test::fts_phrase_quotes`: `abc` → `"abc"`; `say "hi"` → `"say ""hi"""`.
  - `history_test::grep_three_chars_is_unicode_case_insensitive`: seed a message with kind `CHƯA ĐẠT` and text
    `Gate FAILED`; `grep = "đạt"` finds it; `grep = "failed"` finds it.
  - `history_test::grep_matches_literal_wildcards_and_quotes`: detail `50%_done "quoted"`; `grep = "%_d"` and
    `grep = "\"quoted\""` find it; `grep = "x%y"` finds nothing.
  - `history_test::short_grep_uses_like`: `grep = "ab"` still finds a detail containing `AB` (ASCII LIKE path).
  - `history_test::fts_matches_like_for_ascii`: seed 200 actions/messages with pseudo-random ASCII words (fixed seed,
    no new crate — a small LCG in the test); for 20 random 3–6 char substrings, the hit set of `search` equals the set
    computed in Rust with `to_ascii_lowercase().contains(..)` over `kind`/`target`/`detail` (`to_t`/`text` for
    messages).
  - Existing `grep_matches_actions_messages_and_last_error`, `search_is_fast_enough` (< 200 ms) and the rest stay
    green.
  - `store_v2_test::migrates_v7_to_v8_indexes_existing_rows`: build a v7 DB (open, insert actions and messages, drop
    the FTS tables and triggers with `DROP TABLE`/`DROP TRIGGER`, `PRAGMA user_version = 7`), reopen → version 8 and a
    3-char `grep` finds the old rows.
  - `store_test`: update the exact table list in `dedupe_is_scoped_to_session_and_no_future_tables_exist` (and any
    other exact list) with the tables SQLite actually creates — expected `actions_fts`, `actions_fts_config`,
    `actions_fts_data`, `actions_fts_docsize`, `actions_fts_idx` and the same five for `messages_fts`. Do not filter
    them out.
- [ ] **Implement:** `schema_v8.sql` exactly as in the design (write the three `messages_fts` triggers in full);
  `Store::initialize` `if version < 8 { execute_batch(include_str!("schema_v8.sql")); PRAGMA user_version = 8 }`;
  `history::search`: when `grep` has 3+ chars, bind `fts_phrase(g)` and use the `id IN (SELECT rowid FROM …_fts WHERE
  …_fts MATCH ?n)` filters for actions and messages, and bind `like_pattern(g)` separately for `task_runs`.
- [ ] **Verify:** `cargo test --offline --test history_test --test store_test --test store_v2_test`, then the global
  gates. Manually (release build, optional): `agm log --grep gate --limit 5`.
- **Done:** `agm log --grep` uses the trigram index for 3+ characters; older DBs are indexed on first open.

### Task 8: Percent-decoding of `skill://` URIs

**Files:** Modify `src/skills.rs` (`parse_uri`). Tests: `tests/skills_test.rs`, `tests/mcp_test.rs`.

**Symbols:** private `fn decode_segment(raw: &str) -> Option<String>`.

- [ ] **Tests first:**
  - `skills_test::parse_uri_decodes_percent_escapes`: `skill://tdd/references/my%20notes.md` →
    `rel == ["references", "my notes.md"]`; `skill://%74dd/SKILL.md` → name `tdd`; `skill://tdd/references/50%25.md`
    → `50%.md`; lowercase and uppercase hex both work.
  - `skills_test::parse_uri_rejects_bad_escapes`: each is `Invalid`: `%`, `%4`, `%zz`, `%2e%2e` as a segment,
    `%2E`, `%2F` inside a segment, `%5C`, `%3A`, `%00`, `%0A`, `%FF` (invalid UTF-8), `%3F`, `%23`.
  - `skills_test::read_decoded_reference`: a reference file `references/my notes.md` is read through the encoded URI;
    the returned `uri` equals the encoded request.
  - The whole Phase 3 test `parse_uri_rejects_traversal_and_odd_chars` must still pass unchanged.
  - `mcp_test`: `resources/read` with `skill://tdd/references/my%20notes.md` returns the file.
- [ ] **Implement** per design §"URI percent-decoding": decode after splitting on `/`, validate decoded values before
  building `SkillUri::File`. No filesystem call inside `parse_uri`.
- [ ] **Verify:** `cargo test --offline --test skills_test --test mcp_test`, then the global gates.
- **Done:** encoded names work; every traversal form is still rejected before touching the disk.

### Task 9: Built-in `agm-*` skills

**Files:** Create `assets/skills/agm-worker-protocol/SKILL.md`, `assets/skills/agm-reviewer-protocol/SKILL.md`,
`assets/skills/agm-branch-ready-protocol/SKILL.md`; modify `src/skills.rs`, `src/config.rs` (`SkillsCfg.builtin`,
manual `Default`), `src/mcp.rs` (`with_skill_catalog` uses `catalog`), `src/ops.rs` (`skills_ls`, `skills_resolve`),
`src/main.rs` (CRLF; pass `&agm_home()` to `skills_resolve`). Tests: `tests/skills_test.rs`, `tests/mcp_test.rs`,
`tests/cli_test.rs`, `tests/config_test.rs`.

**Symbols:** `Skill.builtin: Option<&'static str>`, `BUILTIN_SKILLS`, `builtin_skills()`, `catalog(&SkillsCfg)`,
`materialize_builtins(&mut Catalog, &Path)`, `SkillsCfg.builtin`.

- [ ] **Write the three skill files first** (LF, English, 25–60 lines each). Each starts with front matter
  (`---`, `name: <dir name>`, `description: <one sentence starting "Use when">`, `---`), then exactly one `# ` title and
  `## ` sections, no trailing whitespace, final newline. Content per the design table. Use only commands and flags
  that exist (`agm send <to> --type <KIND> --task <ID> "<text>"`, `agm branch set <ENTRY> key=value … --worktree <WT>
  --file <FILE>`, MCP `agm_send`, `agm_branch_update`); check them in `src/main.rs` and `src/mcp.rs`. Run
  `python scripts/lint_harness.py` — no new errors.
- [ ] **Tests first:**
  - `skills_test::builtins_parse_and_are_named_after_their_dir`: for each `BUILTIN_SKILLS` entry,
    `parse_front_matter(text).name == Some(name)`, description non-empty, `valid_skill_name(name)`.
  - `skills_test::catalog_merges_builtins`: `SkillsCfg { paths: [root], builtin: true }` with a disk skill
    `agm-worker-protocol` and `tdd` → `skills` names sorted, the `agm-worker-protocol` entry has `builtin.is_some()`,
    the disk one is in `shadowed`, a warning contains `shadowed by built-in`; `builtin: false` → no built-ins.
  - `skills_test::read_builtin_resource`: `read_resource(&cat, "skill://agm-worker-protocol/SKILL.md")` returns the
    embedded text, mime `text/markdown`; `skill://agm-worker-protocol/references/x.md` → `NotFound`.
  - `skills_test::materialize_writes_once`: `materialize_builtins` into a temp root creates
    `<root>/agm-worker-protocol/SKILL.md` with the embedded text and points `skill_md` at it; a second call does not
    rewrite an identical file (compare `modified()` or write a sentinel and check it is replaced only when different).
  - `config_test::skills_builtin_defaults_true`: no `[skills]` → `builtin == true`; `builtin = false` parses.
  - `mcp_test`: `resources/list` contains `skill://agm-branch-ready-protocol/SKILL.md`; a restricted `--role worker`
    session can `resources/read` it.
  - `cli_test`: `agm skills resolve agm-worker-protocol` with `AGM_HOME=<tmp>` prints a path under
    `<tmp>/skills/builtin-` that exists; `agm skills ls --json` has `"builtin": true` for it.
- [ ] **Implement** per design §"Built-in operational skills". `BUILTIN_SKILLS` uses
  `include_str!("../assets/skills/<name>/SKILL.md")`.
- [ ] **Verify:** `cargo test --offline --test skills_test --test mcp_test --test cli_test --test config_test`,
  `python scripts/lint_harness.py`, then the global gates.
- **Done:** the three protocol skills are available over MCP and `agm skills` with no configuration.

### Task 10: MCP prompts

**Files:** Modify `src/mcp.rs`. Tests: `tests/mcp_test.rs`.

**Symbols:** new `handle_message` arms `prompts/list`, `prompts/get`; private `fn prompts_get(ctx, id, params) -> Value`.

- [ ] **Tests first:**
  - `initialize_advertises_prompts`: `capabilities.prompts.listChanged == false`; `tools`/`resources` unchanged.
  - `prompts_list_has_catalog_skills`: temp `providers.toml` with one disk skill `tdd` → names include `tdd` and the
    three built-ins, sorted; each has the optional `request` argument.
  - `prompts_get_returns_skill_text`: `name = "tdd"`, `arguments = {"request": "parser"}` → one user message whose
    text starts with `Apply the skill "tdd" to: parser.` and contains the `SKILL.md` body.
  - `prompts_get_errors`: missing name, unknown name, `name = "../x"`, argument `{"foo": "x"}`, argument
    `{"request": 1}` → each a JSON-RPC error `-32602`; no file outside the skill roots is read (use a name that
    exists only as a directory outside the roots).
  - `prompts_open_to_restricted_roles`: `role: Some("worker")` → `prompts/list` and `prompts/get` work.
- [ ] **Implement** per design §"MCP prompts" (catalog from `skills::catalog(&cfg.skills)`; text through
  `skills::read_resource`).
- [ ] **Verify:** `cargo test --offline --test mcp_test`, then the global gates.
- **Done:** MCP clients list and fetch skills as prompts; no tool behaviour changed (tool list still 10).

### Task 11: Provider block for managed Claude/Codex successors

**Files:** Modify `src/policy.rs`, `src/actions.rs` (`spawn_successor_precheck`), `src/rotation.rs`
(`advance_interactive`, `rotation_wait`). Tests: `tests/policy_test.rs`, `tests/actions_test.rs`,
`tests/rotation_test.rs`.

**Symbols:** `policy::provider_budget_exceeded`, `policy::successor_blocked`,
`actions::spawn_successor_precheck(store, cfg, task, old_name, old_addr, rot_id, spec, now)`,
`rotation::rotation_wait` (private), action `rotation_wait`.

- [ ] **Tests first:**
  - `policy_test::successor_blocked_maps_apps`: a `block` budget `provider:claude:300` (hard 95) and a fresh quota row
    for provider `claude` at 97% → `successor_blocked(.., "claude-code", now)` is `Some` and contains
    `successor session for claude-code`; `"codex"` with no codex budget → `None`; `"opencode"` → `None`; stale quota
    (older than `quota_stale_min`) → `None`.
  - `policy_test`: existing `spawn_blocked_by_provider` tests keep their exact messages.
  - `actions_test::spawn_successor_precheck_allows_no_task_and_checks_budget`: update to the new signature; add: a
    codex `block` budget over the hard limit → `Err` whose text contains `exceeded the hard limit`.
  - `rotation_test::managed_rotation_waits_while_successor_provider_blocked`: managed Claude terminal at rotation
    threshold, idle (reuse the setup of `claude_managed_rotation_done_status_handoff_no_kill_and_inherits_launch`);
    seed a `provider:claude:300` block over the limit → two `rotation::tick`s: state stays `pending`, no `send` and no
    `run` call on the fake `hc`, exactly one `rotation_wait` action; delete the budget (or insert a quota row below
    the limit) → next tick sends the handoff request (`requested`).
  - `rotation_test::handoff_ready_waits_while_blocked`: drive to `handoff_ready` (handoff file written), then seed the
    block → state stays `handoff_ready`, no `run` call, one `rotation_wait`; lift the block → successor spawned.
  - In both rotation tests assert that no fake `hc` call starts with `kill ` or `interrupt `.
- [ ] **Implement** per design §"Provider block for managed successor sessions". Re-implement
  `spawn_blocked_by_provider` on top of `provider_budget_exceeded` without changing its output.
- [ ] **Verify:** `cargo test --offline --test policy_test --test actions_test --test rotation_test`, then the global
  gates.
- **Done:** a blocked Claude/Codex provider pauses managed rotations before the handoff and resumes when the block
  lifts; nothing is ever killed or interrupted.

### Task 12: Linux pidfd-based termination

**Files:** Modify `src/proc.rs` only. Tests: inline `#[cfg(all(test, target_os = "linux"))] mod pidfd_tests` in
`src/proc.rs`; `tests/proc_test.rs` unchanged except optional Linux-only additions.

**Symbols:** `#[cfg(target_os = "linux")] struct PidFd(std::os::fd::OwnedFd)`, `PidFd::open(pid: u32)`,
`PidFd::kill(&self)`; `terminate_plan` restructured.

- [ ] **Tests first** (Linux only; they compile to nothing on Windows):
  - `pidfd_open_own_process`: `PidFd::open(std::process::id())` is `Ok`.
  - `pidfd_open_reaped_child_is_esrch`: spawn `true`, `wait()` it, `PidFd::open(pid)` → `Err` with
    `raw_os_error() == Some(libc::ESRCH)`.
  - `kill_tree_uses_pidfd_for_own_child`: spawn `sleep 30`, `kill_tree(child.id(), None)` → `report.killed` contains the
    pid, `report.survivors` empty, `child.wait()` reports signal 9 (`std::os::unix::process::ExitStatusExt::signal`).
  - `pidfd_kill_after_exit_is_esrch`: spawn `true`, keep it unreaped, open a pidfd, `wait()` the child, then
    `PidFd::kill()` → `Err` with `ESRCH`.
- [ ] **Implement** per design §"Linux pidfd termination":
  - `PidFd::open`: `unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) }`; negative →
    `io::Error::last_os_error()`; else `OwnedFd::from_raw_fd(fd as RawFd)` with a `// SAFETY:` comment.
  - `PidFd::kill`: `libc::syscall(libc::SYS_pidfd_send_signal, fd, libc::SIGKILL, std::ptr::null::<libc::siginfo_t>(), 0)`.
  - `terminate_plan`, Linux branch: open the pidfd **before** `confirmed.refresh_processes_specifics(...)`;
    `ESRCH` → `continue` (gone); other errors → push to `attempted`, `continue` (fail closed); after the unchanged
    identity comparison call `pidfd.kill()` instead of `terminate(current)`; `Ok` → `killed`. Windows and non-Linux
    Unix keep `terminate`.
  - Keep every `// SAFETY:` comment style used in the file; no `unwrap` on syscalls.
- [ ] **Verify:** `cargo test --offline --test proc_test --test workflow_gate_test`, then the global gates. The Linux
  tests cannot run on the Windows machine: state in the commit message that they were not executed locally and must
  be checked in CI (`.github/workflows/ci.yml`). If a Linux toolchain/target is available, also run
  `cargo clippy --offline --all-targets --target x86_64-unknown-linux-gnu -- -D warnings`.
- **Done:** on Linux every per-PID termination signals through a pidfd opened before the identity check; the accepted
  residual risk in `docs/reviews/2026-11-30-phase2b-copilot.md` is closed for Linux.

### Task 13: Owned `codex app-server` cleanup (user decision 2026-11-30)

Why: `src/codex_quota.rs` `fetch_usage` spawns `codex app-server --stdio` and calls `proc::kill_child_tree`, which
refuses every Codex process, so a hung app-server is only "reaped" by a detached thread and may live on. The user
allowed agm to kill **its own** app-server child, with exact identity only. Interactive Codex sessions (TUI, `codex
exec`, the Codex desktop app, anything agm did not spawn in this call) must never be killed or interrupted.

**Files:** `src/proc.rs`, `src/codex_quota.rs`, `tests/proc_test.rs` (or unit tests in `src/proc.rs`).

- [ ] **Tests first (pure planning, no real Codex):** a new `plan_kill_owned_app_server(nodes, root, root_start,
  owner_pid)` (or an extra parameter to the internal planner) — (a) root named `codex`/`codex.exe` whose cmd args are
  exactly `app-server --stdio`, parent == `owner_pid`, start time matches → plan contains root and its non-protected
  descendants; (b) same root but parent != `owner_pid` → refused; (c) root cmd `codex` (no `app-server`) or `codex exec
  …` → refused; (d) start time differs → refused; (e) a descendant that is itself a protected agent (e.g. a `codex` TUI
  or `claude` under the root) → whole plan refused; (f) `plan_kill` (the general planner) still refuses the exact same
  app-server root — the exemption exists only in the owned path.
- [ ] **Implement:** `pub(crate) fn kill_owned_codex_app_server(child: &mut Child) -> Option<KillReport>`: only when
  `child.try_wait()` is `Ok(None)`; snapshot; identity = `child.id()`, parent == `std::process::id()`, start time read
  from the live process, exact cmd match as above; descendants planned and killed child-before-parent through the
  existing checked path; the root itself is stopped with `child.kill()` (handle-based on Windows, so no PID reuse) and
  reaped with `child.wait()`. Any identity mismatch → return `None`, kill nothing (fail closed, keep the old reaper
  thread). Never used from MCP tools or for any process agm did not spawn in the same call.
- [ ] **Wire:** `fetch_usage` uses `kill_owned_codex_app_server` instead of `kill_child_tree`; keep the Unix reaper
  thread only as the fallback when it returns `None`. Existing fake-bin tests (`AGM_CODEX_BIN`, hang test with
  `FETCH_TIMEOUT`) stay green; add one test where the fake app-server ignores stdin EOF and check it is gone after
  `fetch_usage` returns (skip with a note if the fake bin cannot be named `codex` on this platform — then cover the
  identity rules by the pure tests only).
- **Done:** a hung owned app-server is terminated within the fetch deadline; every other Codex/Claude process is still
  refused by every kill path.

### Task 14: Release 0.8.0

**Files:** `Cargo.toml` (`version = "0.8.0"`), `Cargo.lock` (the `agmag` package entry), `tests/cli_test.rs`
(`agm 0.8.0`), `tests/mcp_test.rs` (`serverInfo.version` `0.8.0`), `CHANGELOG.md` (CRLF), `README.md`, `README_vi.md`,
`docs/AGM-0.4.0-GUIDE.md`, `AGM-UPGRADE-SPEC.md` (status line).

- [ ] **Version:** bump `Cargo.toml`; run `cargo build --offline` so `Cargo.lock` updates (only the `agmag` entry may
  change); update the two version assertions.
- [ ] **CHANGELOG.md** (keep CRLF; Vietnamese, same style as `[0.7.0]`): new `## [0.8.0] - <date>` under
  `## [Unreleased]` with `### Thêm mới`, `### Thay đổi`, `### Sửa lỗi` as needed, covering: `[workflow].gate_shell` +
  `agm workflow submit --gate-shell` (agents cannot choose; WSL `bash` launcher refused); review record
  `.agents/reviews/<id>-<n>.md` and commits that only touch `.agents/` no longer trigger a new gate; gate re-run after
  the docs stage (`regate_after_docs`, default on; failure → `needs_attention`, no escalation); `update_branches`
  (default off) + `--branch-entry` / MCP `branch_entry`, guarded by the 0.4.1 review check, refusal → inbox with the
  manual command; `auto_resume = "answered"` (default off); schema v7/v8, FTS5 trigram `agm log --grep` (3+ chars,
  Unicode case-insensitive; shorter patterns as before); `skill://` percent-decoding; built-in skills
  `agm-worker-protocol`, `agm-reviewer-protocol`, `agm-branch-ready-protocol` (`[skills].builtin`, default on;
  `agm skills resolve` writes them under `AGM_HOME/skills/builtin-0.8.0`); MCP prompts; managed Claude/Codex rotation
  waits while the provider `block` budget is exceeded (never kills or interrupts); Linux pidfd termination; quota
  fetch terminates its own hung `codex app-server` child (exact identity only).
- [ ] **README.md / README_vi.md:** in the configuration section add the four `[workflow]` keys and `[skills] builtin`
  with one-line comments (same style as the existing block); in the commands section add `--gate-shell` and
  `--branch-entry`; in the MCP section mention prompts and the built-in skills; add the FTS note to `agm log`. Keep each
  file's language and line endings (both LF).
- [ ] **docs/AGM-0.4.0-GUIDE.md** (Vietnamese, LF): add a section `## 10. agm 0.8.0 (Phase 4)` (or the next free
  number; if the "Từ 0.5.0 đến 0.7.0" section from `docs/agm-0.7.0` exists, put it after that) with sub-sections
  `### 10.1.` … for: gate shell; review record and HEAD rule; docs re-gate; `BRANCHES.md` auto-ready (with the guard
  interplay: a docs stage editing files outside `.agents/` makes the guard refuse); auto-resume; `agm log --grep`;
  built-in skills and MCP prompts; successor provider block; pidfd. Add the section to the "Mục lục" list with a
  working anchor.
- [ ] **AGM-UPGRADE-SPEC.md:** status line mentions Phase 4 shipped as `agm 0.8.0` with a link to the Phase 4 design;
  keep the rest.
- [ ] **Verify:** the three global gates; `python scripts/lint_harness.py` (no new errors in touched files);
  `git ls-files --eol CHANGELOG.md src/main.rs` still `i/crlf`; `cargo run --offline -- --version` prints `agm 0.8.0`.
- **Done:** version 0.8.0 everywhere; every new key, flag and capability is documented in both READMEs, the guide and
  the changelog.
