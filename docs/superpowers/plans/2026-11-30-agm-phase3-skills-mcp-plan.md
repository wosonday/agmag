# agm Phase 3 — Skills over MCP, role-filtered MCP, TUI workflows, provider hard block — implementation plan

> For the implementing agent: work task by task, in order. Each task is one commit. Write the listed failing tests
> first, watch them fail, implement, then run the verification commands. Do not start a task while the previous one
> is red. Steps use checkbox (`- [ ]`) syntax.

**Prerequisite:** Phase 2 is merged (`agm --version` = 0.6.0, `src/workflow/` and `task_runs` exist, MCP lists 10
tools). If not, stop and report.

**Goal:** agm 0.7.0 — `skill://` resources over MCP + `agm skills`, role-filtered MCP (`--role` / DB role),
`workflows` section in `agm tui`, and `agm budget set provider:… --action block`.

**Design (normative):** `docs/superpowers/specs/2026-11-30-agm-phase3-skills-mcp-design.md`. Where this plan and the
design disagree, the design wins; report the conflict in the commit message.

**Tech stack:** Rust 2024, `serde`/`serde_json`, `toml`, `clap` derive, `std::fs`, ratatui `TestBackend` for TUI
tests. No YAML crate — the front matter parser is hand-written.

## Global constraints (apply to every task)

- No new crate; no async. No schema change (stays v6).
- After every task:
  ```
  cargo test --offline
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  ```
- `src/mcp.rs` never builds `Caller::User`, never calls `actions::kill`/`actions::interrupt`/`execute_cleanup_batch`/
  `set_managed_launch`/`reply`/`dismiss`; MCP stdout carries only JSON-RPC lines.
- New config sections are `#[serde(default)]`; a 0.6.0 `providers.toml` loads unchanged.
- Line endings: new files LF; `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` stay CRLF; everything else LF. Check with
  `git ls-files --eol <changed files>` and make sure `git diff --stat` shows no whole-file rewrites.
- Clap help in English (ASCII, except the Vietnamese message codes); tests assert on stable tokens.

## Review focus

1. Path traversal: every rejection must happen before any filesystem access outside the skill dir (Tasks 3–4).
2. `--role` must never widen a DB-restricted terminal (Task 6).
3. A refused MCP call must have zero side effects other than the `mcp_denied` action row (Task 6).
4. `spawn_precheck` signature change — every caller updated, rotation still prechecks before stopping anything
   (Task 8).
5. TUI lines bounded at 60 and 110 columns (Tasks 10–11).

---

### Task 1: `[skills]` and `[templates]` config

**Files:** Modify `src/config.rs`. Test `tests/config_test.rs`.

- [ ] **Tests first:**
  - `skills_and_templates_default_empty`: a `providers.toml` without either section → `cfg.skills.paths.is_empty()`,
    `cfg.templates.is_empty()`; `Config::builtin()` likewise.
  - `skills_and_templates_parse`: `[skills] paths = ["D:/a", "/b"]` and `[templates."worker-mid"] provider = "opencode-go"`
    → values match.
  - `skills_unknown_key_rejected` (`[skills] bogus = 1`) and `template_unknown_key_rejected`
    (`[templates.x] model = "y"`).
  - `blank_values_rejected`: `paths = [" "]` and `provider = "a b"` / `provider = ""` → `Err`.
- [ ] **Implement** `SkillsCfg`, `TemplateCfg`, the two `Config` fields and the validation from the design (error
  context `Invalid [skills] in <path>` / `Invalid [templates] in <path>`).
- [ ] **Verify:** `cargo test --offline --test config_test`, global gates.
- **Done:** 0.6.0 configs load unchanged.

### Task 2: skill front matter + catalog scan

**Files:** Create `src/skills.rs`; modify `src/lib.rs` (`pub mod skills;`). Test: create `tests/skills_test.rs`.

- [ ] **Tests first** (build skill trees in `tempfile::tempdir()`; helper `write_skill(root, dir, front_matter, body)`):
  - `front_matter_plain_quoted_and_block_values`: `name: tdd` / `description: "Use when \"x\""`;
    `description: 'it''s'`; `description: >\n  line one\n  line two\nother: x` → `"line one line two"`;
    `description: |-\n  a\n  b` → `"a b"`; CRLF + BOM input gives identical results.
  - `no_front_matter_gives_none` and `unclosed_front_matter_gives_none`.
  - `indented_keys_are_ignored`: `  name: x` inside a block is not the name.
  - `valid_skill_name_rules`: `tdd`, `Test-Driven.dev_2`, 64 chars ok; ``, `-x`, `.x`, `a/b`, `a b`, 65 chars rejected.
  - `scan_reads_one_level_sorted`: root with `b-skill/SKILL.md`, `a-skill/SKILL.md`, `nested/deeper/SKILL.md`,
    `no-skill/README.md` → names `[a-skill, b-skill]` (nested not found, no-skill ignored).
  - `scan_name_falls_back_to_dir_and_skips_invalid`: front matter without `name` → dir name; invalid front-matter
    name with a valid dir name → dir name; both invalid (`dir "bad name"`) → skipped with a warning.
  - `scan_first_path_wins_and_reports_shadowed`: same name in two roots → `skills` has the first root's dir,
    `shadowed` has the second, a warning mentions `shadowed`.
  - `scan_warns_on_relative_and_missing_paths`.
  - `scan_skips_oversized_skill_md`: a 1 MiB + 1 byte `SKILL.md` → skipped with a warning.
  - `short_description_collapses_and_truncates`: 400-char description → ≤ 161 chars ending in `…`.
- [ ] **Implement** per design §"Skills" (front matter, scan, `short_description`).
- [ ] **Verify:** `cargo test --offline --test skills_test`, global gates.
- **Done:** scanning reads only `SKILL.md` files one level deep.

### Task 3: `skill://` URI parsing and safe reads

**Files:** Modify `src/skills.rs`. Test `tests/skills_test.rs`.

- [ ] **Tests first:**
  - `parse_uri_accepts_valid_forms`: `skill://index.json` → `Index`; `skill://tdd/SKILL.md` →
    `File{name:"tdd", rel:["SKILL.md"]}`; `skill://tdd/references/a/b.md` → `rel:["references","a","b.md"]`.
  - `parse_uri_rejects_traversal_and_odd_chars` — each is `ResourceError::Invalid`:
    `file:///etc/passwd`, `skill://`, `skill://tdd`, `skill://tdd/`, `skill://tdd/notes.md`,
    `skill://tdd/references`, `skill://tdd/references/`, `skill://../SKILL.md`, `skill://tdd/../x/SKILL.md`,
    `skill://tdd/references/../../secret.txt`, `skill://tdd/references/./a.md`,
    `skill://tdd/references/..%2F..%2Fsecret`, `skill://tdd/references/a\\..\\..\\secret`,
    `skill://tdd/references/C:/Windows/win.ini`, `skill://tdd/references//a.md`, `skill://tdd/SKILL.md?x=1`,
    `skill://tdd/SKILL.md#frag`, `skill://tdd/references/a\u{0}b`.
  - `read_skill_md_and_reference`: returns the exact file text; mime `text/markdown` for `.md`, `text/plain` for
    `.txt`, `application/json` for `.json`; `uri` echoes the request.
  - `read_unknown_skill_or_missing_file_is_not_found`.
  - `read_index_json_lists_all_skills` (parse the text as JSON; `skills[*].uri` = `skill://<name>/SKILL.md`).
  - `read_rejects_large_and_binary_files`: 1 MiB + 1 reference → `Invalid`; a reference containing `\xff\xfe` →
    `Invalid`.
  - `#[cfg(unix)] read_rejects_symlink_escape`: `references/link.md` → symlink to a file outside the skill dir →
    `Invalid` (message contains `escapes`).
  - `read_reference_dir_is_invalid`: `skill://tdd/references/sub` where `sub` is a directory → `Invalid`.
  - `resolve_csv`: `" b-skill, a-skill,,b-skill "` → `[b-skill, a-skill]` absolute `SKILL.md` paths;
    `"a-skill, nope, nada"` → `Err` whose message lists `nope` and `nada`.
- [ ] **Implement** `parse_uri`, `read_resource`, `list_resources`, `index_json`, `resolve` per design.
  `parse_uri` must reject before any filesystem call; `read_resource` canonicalizes and checks `starts_with`.
- [ ] **Verify:** `cargo test --offline --test skills_test`, global gates.
- **Done:** no code path joins a user-supplied name into a path (names are only catalog keys).

### Task 4: MCP `resources` capability, `resources/list`, `resources/templates/list`, `resources/read`

**Files:** Modify `src/mcp.rs`. Test `tests/mcp_test.rs`.

- [ ] **Tests first** (helper `ctx_with_skills(f)`: tempdir with a skills root holding `tdd/SKILL.md` +
  `tdd/references/guide.md`, and a `providers.toml` containing `[skills] paths = ["<root>"]` (escape backslashes —
  use `root.display().to_string().replace('\\', "/")`); `cfg_path` points to it):
  - `initialize_advertises_resources`: `capabilities.resources == {"subscribe": false, "listChanged": false}` and
    `capabilities.tools.listChanged == false` (extend `initialize_echoes_supported_version_else_latest` or add a test).
  - `resources_list_is_lightweight`: first entry `skill://index.json`; then `skill://tdd/SKILL.md` with `name`,
    `description`, `mimeType`; no entry carries file content (`text` absent).
  - `resources_templates_list_has_two_templates`.
  - `resources_read_returns_file_text`: `skill://tdd/references/guide.md` → `result.contents[0].text` equals the file.
  - `resources_read_traversal_is_invalid_params`: `skill://tdd/references/../../providers.toml` → `error.code == -32602`.
  - `resources_read_unknown_is_32002` and `resources_read_missing_uri_is_32602`.
  - `resources_with_broken_config_is_internal_error`: `cfg_path` to an unparsable TOML → `-32603`.
  - `resources_with_no_skills_config_lists_only_index`: default `providers.toml` path that does not exist →
    `resources` has exactly the index entry.
- [ ] **Implement** the three `handle_message` arms and the capability per design §"MCP changes".
- [ ] **Verify:** `cargo test --offline --test mcp_test`, global gates.
- **Done:** a client can discover and read skills with no tool calls.

### Task 5: `agm skills ls | resolve`

**Files:** Modify `src/main.rs` (**CRLF**), `src/ops.rs`. Test `tests/cli_test.rs`.

- [ ] **Tests first** (sandbox `home/providers.toml` with `[skills] paths = [...]` pointing at a temp skills root):
  - `cli_skills_ls_json`: `skills ls --json` → `skills[0].name`, `skill_md` absolute and existing; `shadowed` and
    `warnings` arrays present.
  - `cli_skills_ls_human`: non-JSON output contains the skill name.
  - `cli_skills_resolve_prints_paths_in_order`: `skills resolve "b,a"` → two lines, `b` first, each an existing file.
  - `cli_skills_resolve_unknown_fails`: exit code 1, stdout empty, stderr contains the unknown name.
  - Extend `cli_help_is_english_for_every_command` with `["skills"]`, `["skills","ls"]`, `["skills","resolve"]`.
- [ ] **Implement:** `Cmd::Skills { #[command(subcommand)] cmd: SkillsCmd }` with `Ls` and `Resolve { csv: String }`;
  `ops::skills_ls(cfg, json)` / `ops::skills_resolve(cfg, csv, json)`; warnings go to stderr with prefix
  `agm: skills: `.
- [ ] **Verify:** `cargo test --offline --test cli_test`, global gates; `git ls-files --eol src/main.rs` → `i/crlf`.
- **Done:** headless sessions can fill `skill_refs:` from `agm skills resolve`.

### Task 6: role-filtered MCP (`--role` + DB role, most restrictive wins)

**Files:** Modify `src/mcp.rs`, `src/main.rs` (**CRLF**). Tests `tests/mcp_test.rs`, `tests/cli_test.rs`.

- [ ] **Tests first:**
  - Update every `McpCtx { … }` literal in `tests/mcp_test.rs` with `role: None` (compile fix, no behaviour change).
  - `worker_flag_lists_only_allowlisted_tools`: `role: Some("worker".into())` → `tools/list` names ==
    `["agm_send", "agm_quota", "agm_branch_get"]` (definition order filtered).
  - `worker_flag_blocks_spawn_and_branch_update_and_workflow_submit`: each call → `error.code == -32602`, message
    contains `not available for role worker`; `FakeHc.calls` is empty; the BRANCHES.md file is untouched; no
    `task_runs` row; one `mcp_denied` row in `actions` per call.
  - `db_role_restricts_without_flag`: store terminal `t9` with `role = Some("worker")`, `caller_terminal =
    Some("t9")`, `role: None` → restricted. Same via `labels["agm.role"] = "explore"` with `role = None`.
  - `flag_cannot_widen_db_role`: DB role `auditor`, flag `manager` → restricted.
  - `flag_role_is_normalized`: `" Worker "` → restricted; `"manager"` with no DB row → full 10 tools.
  - `audit_and_explore_are_restricted`.
  - `restricted_role_still_reads_resources`: worker flag + skills config → `resources/list` and `resources/read` work.
  - `restricted_send_and_quota_still_work`: worker `agm_send` to `user` succeeds; `agm_quota` succeeds.
  - `unknown_tool_message_unchanged_for_workers`: worker calling `agm_kill` → `"unknown tool: agm_kill"`.
  - `no_tool_call_ever_kills` passes unchanged; add a variant with `role: Some("worker")`.
  - CLI: `cli_mcp_help_mentions_role`: `agm mcp --help` contains `--role`.
- [ ] **Implement** per design §"Role filter": `RESTRICTED_ROLES`, `RESTRICTED_TOOLS`, `restricted_role`, filtering
  in `tools/list`, the check at the top of `tools_call` (before `call_tool`), logging `mcp_denied`.
  `Cmd::Mcp { role: Option<String> }` and `role` passed into `McpCtx` in `main.rs`.
- [ ] **Verify:** `cargo test --offline --test mcp_test --test cli_test`, global gates.
- **Done:** a worker mounting `agm mcp` can never spawn, write BRANCHES.md or submit a workflow.

### Task 7: `budget set … --action block` validation

**Files:** Modify `src/policy.rs` (`validate_budget`), `src/ops.rs` (`budget_set` calls it), `src/main.rs`
(**CRLF**, `--action` help). Tests `tests/policy_test.rs`, `tests/cli_test.rs`.

- [ ] **Tests first:**
  - `validate_budget_units_and_actions`: `task:a` → `"tokens"`; `provider:codex:10080` → `"percent"`;
    `provider:codex:10080` + `block` ok; `task:a` + `block` → Err mentioning `block`; `bogus` scope, NaN, negative,
    `soft > hard`, action `explode` → Err (same rules as today's `ops::budget_set`).
  - CLI `cli_budget_block_provider_only`: `budget set provider:codex:10080 --soft 80 --hard 95 --action block` → exit 0
    and `budget ls --json` shows `action == "block"`; `budget set task:a --soft 1 --hard 2 --action block` → exit 1.
  - Existing `cli_budget_set_ls_rm` and `cli_rotate_refuses_unknown_app_and_budget_rejects_nan` stay green.
- [ ] **Implement:** move the checks into `policy::validate_budget`, keep the human success line in `ops::budget_set`.
  Update the clap doc comment of `BudgetCmd::Set::action` to the design's text.
- [ ] **Verify:** `cargo test --offline --test policy_test --test cli_test`, global gates.
- **Done:** `block` is stored only for provider scopes.

### Task 8: provider hard block at spawn

**Files:** Modify `src/policy.rs` (`spawn_blocked_by_provider`, `budgets_tick` text), `src/actions.rs`
(`spawn_precheck` + `spawn`), `src/rotation.rs`. Tests `tests/policy_test.rs`, `tests/actions_test.rs`,
`tests/mcp_test.rs`, `tests/rotation_test.rs`.

- [ ] **Tests first** (seed quota rows with `store.insert_quota(&QuotaSnapshot { provider: "opencode-go", ts_ms: now,
  windows: vec![…window_minutes: 300, used_percent: 97.0, resets_at_s: far future…] })`; config with
  `templates."worker-mid".provider = "opencode-go"`; budget `provider:opencode-go:300` soft 80 hard 95 action `block`):
  - `provider_block_reports_reason`: `spawn_blocked_by_provider(&store, &cfg, "worker-mid", now)` → `Some(reason)`
    containing `provider:opencode-go:300` and `worker-mid`.
  - `provider_block_ignores_unmapped_template_notify_action_and_stale_data`: template without mapping → None; same
    budget with action `notify` → None; quota older than `quota_stale_min` → None; used 50% → None.
  - `spawn_precheck_refuses_blocked_template` (actions_test): `actions::spawn` with template `worker-mid` → Err with
    the reason; `FakeHc.calls` has no `run`; with template `worker-fast` (unmapped) → ok.
  - `mcp_spawn_refused_by_provider_block` (mcp_test): `agm_spawn` → `isError` with `provider:opencode-go:300`.
  - `rotation_blocked_provider_fails_before_kill` (rotation_test): an OpenCode worker rotation whose template maps
    to the blocked provider → rotation `failed`, `FakeHc.calls` has no `kill`.
  - `budgets_tick_block_text_mentions_blocked_spawns` (policy_test): `policy::tick` → inbox text contains
    `blocked`.
- [ ] **Implement** per design §"Provider hard block". `spawn_precheck(store, cfg, req, replacing, now)`; update
  `actions::spawn` and `src/rotation.rs` callers (`grep -rn "spawn_precheck(" src tests` must show no stale call).
- [ ] **Verify:** `cargo test --offline --test policy_test --test actions_test --test mcp_test --test rotation_test`,
  global gates.
- **Done:** CLI, MCP, rotation and workflow spawns all pass through the same block.

### Task 9: workflow engine waits while the provider is blocked

**Files:** Modify `src/workflow/engine.rs`. Test `tests/workflow_test.rs`.

- [ ] **Tests first:**
  - `queued_run_waits_while_provider_blocked`: run at tier `mid` (template `worker-mid` mapped and blocked) → tick →
    state `spawning`, no `run`, `last_error` contains `provider:opencode-go:300`, one `workflow_wait` action; a
    second tick adds no second `workflow_wait`.
  - `run_spawns_after_block_lifts`: insert a fresh quota row with `used_percent: 10.0` → tick → one `run`, state
    `working`, `last_error == None` after adoption.
  - `reviewer_spawn_also_waits` (reviewer template mapped to a blocked provider).
- [ ] **Implement** the design's "step 2½" in `attempt_spawn`; `adopt` clears `last_error` when it holds a wait
  reason.
- [ ] **Verify:** `cargo test --offline --test workflow_test`, global gates.
- **Done:** a blocked provider never puts a run into `needs_attention`.

### Task 10: `workflows` dashboard section (text renderer)

**Files:** Modify `src/dashboard.rs`, `src/board/app.rs`, `src/board/global.rs`, `src/board/ansi.rs` (test list),
any other file with a `Snapshot { … }` literal or an exhaustive `match` on `Section` the compiler reports. Tests
`tests/dashboard_test.rs`, `src/dashboard.rs` unit tests.

- [ ] **Tests first:**
  - `snapshot_collects_workflows`: three runs (`working`, `needs_attention` with `last_error = "gate failed\nmore"`,
    `ready` updated 2 days ago) → `snap.workflows` has 2 rows, `needs_attention` first, its `last_error ==
    Some("gate failed")`, `terminal` shows the terminal **name** when the store knows it.
  - `workflows_section_renders_rows_at_110`: `render_view(&snap, 110, &[Section::Workflows], None)` stripped of ANSI
    contains `WORKFLOWS`, the task id, `mid`, the state, the terminal name and `└ gate failed`; every line's display
    width ≤ 109 (use the file's `strip_ansi` + `unicode_width`).
  - `workflows_section_bounded_at_60`: same data at 60 → every line ≤ 59 cells.
  - `workflows_section_empty_hint`: no runs → contains `agm workflow submit`.
  - `workflows_section_caps_rows`: 25 runs → 20 rows + `… 5 more`.
  - `view_accepts_workflows`: `parse_view("workflows quota")` → `[Quota, Workflows]` (display order);
    `Section::from_name("WORKFLOWS") == Some(Section::Workflows)`.
  - Existing `section_body_drops_header` (iterates `Section::ALL`) must pass with the new section.
- [ ] **Implement** `WorkflowView`, `Snapshot.workflows`, the `snapshot()` query, `Section::Workflows` (name
  `workflows`, in `ALL` before `Messages`, in `SELECTABLE`), the `render_section` arm per design §"TUI workflows view".
  Add `workflows: Vec::new()` to every `Snapshot` literal.
- [ ] **Verify:** `cargo test --offline --test dashboard_test` and `cargo test --offline --lib`, global gates.
- **Done:** `agm tui --plain` → `view workflows` shows runs.

### Task 11: `workflows` panel in the ratatui overview

**Files:** Modify `src/board/global_view.rs` (+ `src/board/global.rs` only if a match needs it). Test
`tests/global_view_test.rs`.

- [ ] **Tests first** (reuse `empty_snap`, `data`, `render`, `has`, `panel_rect` helpers of that file):
  - `workflows_panel_renders_at_110`: `data(&[Section::Workflows])` with one `WorkflowView` (`task_id "abc"`,
    `state "gate_checking"`) → `render((110, 30), …)` has a panel titled `Workflows` containing `abc` and
    `gate_checking`.
  - `workflows_panel_ascii_mode_has_no_box_drawing` (pattern of `ascii_mode_no_box_drawing`).
  - `workflows_with_terminals_and_inbox_fit_110x40`: view `[Terminals, Inbox, Workflows]` → all three titles
    visible, no panic at `(110, 40)` and at `(60, 20)`.
  - Extend `bridged_sections_render_titles_and_body` (or add a sibling) to include `Section::Workflows`.
- [ ] **Implement:** add `Section::Workflows` to the bridged arms of `section_desired_rows` and `draw_section`, and
  `section_title` → `"Workflows"`.
- [ ] **Verify:** `cargo test --offline --test global_view_test`, global gates. Manual: `agm tui`, type
  `view terminals inbox workflows` in a 110-column pane — renders without wrapping artefacts.
- **Done:** the acceptance criterion "`agm tui` renders cleanly at 110 columns" is covered by tests.

### Task 12: release 0.7.0 — version, CHANGELOG, docs

**Files:** `Cargo.toml` (`version = "0.7.0"`), `Cargo.lock` (via `cargo build --offline`), `CHANGELOG.md`
(**CRLF**, Vietnamese entries), `README.md`, `README_vi.md`, `AGM-UPGRADE-SPEC.md` (status line only).

- [ ] **CHANGELOG** `## [0.7.0] - <today>` (keep an empty `## [Unreleased]` above it), "Thêm mới": Skills over MCP
  (`resources` capability, `resources/list` catalog, `resources/read` for `skill://<name>/SKILL.md` and
  `skill://<name>/references/<file>`, `skill://index.json`, traversal rejected), `[skills].paths`, `agm skills ls|resolve`;
  role-filtered MCP (`agm mcp --role`, DB role, most restrictive wins, workers only get `agm_send`/`agm_quota`/
  `agm_branch_get` + resources, refusals logged as `mcp_denied`); `view workflows` in `agm tui`;
  `agm budget set provider:… --action block` + `[templates."<name>"].provider`. "Thay đổi": `actions::spawn_precheck`
  now also refuses templates of a blocked provider (CLI/MCP/rotation/workflow).
- [ ] **README.md / README_vi.md:** §6 MCP section — resources, the role filter, and updated registration advice
  (workers may now mount `agm mcp --role worker`; replace the "enable only in manager/review profiles" sentence);
  §7 command table — `agm skills …`, `agm mcp [--role R]`, `budget set … --action block`; §4 dashboard — the
  `workflows` view; §9 budgets — the block action; §10 configuration — `[skills]` and `[templates]` blocks.
- [ ] **AGM-UPGRADE-SPEC.md:** status line notes Phase 3 shipped as `agm 0.7.0` (link to the design doc) and that
  Phase 3b items are listed there.
- [ ] **Verify:**
  ```
  cargo build --offline
  cargo test --offline
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  git ls-files --eol CHANGELOG.md README.md README_vi.md Cargo.toml src/main.rs
  ```
  `target/debug/agm --version` → `agm 0.7.0`. Manual smoke: register `agm mcp --role worker` in a test OpenCode
  profile (or pipe JSON-RPC lines into `agm mcp --role worker`): `tools/list` shows 3 tools, `resources/list` shows
  the configured skills.
- **Done:** version 0.7.0, all gates green, docs updated.

## Acceptance checklist (from AGM-UPGRADE-SPEC.md §4, Phase 3 row)

- [ ] `resources/list` & `resources/read` (`skill://<name>/SKILL.md`, `..` traversal blocked) — Tasks 3–4.
- [ ] `role=worker` hides and blocks `agm_spawn` & `agm_branch_update` — Task 6.
- [ ] `agm tui` renders cleanly at 110 columns — Tasks 10–11.
- [ ] `agm budget set provider:... --action block` — Tasks 7–9.

## Phase 3b (explicitly deferred — do not implement here)

Built-in operational skills (`agm-branch-ready-protocol` embedded with `include_str!`, served first in the catalog),
percent-decoding of `skill://` URIs, `resources/subscribe` + `notifications/resources/list_changed`, template →
provider inference from `command:`, the MCP `prompts` capability, a provider block for managed Claude/Codex
successor sessions. Each needs its own short design first.
