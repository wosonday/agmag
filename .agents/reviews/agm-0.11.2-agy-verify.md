# verify-0.11.2 Verdict

Overall: **FAIL** (1 blocker in Focus 3; Focus 1, Focus 2, and Focus 4 formatting/lint checks pass, with the runner-restore docs claim depending on the Focus 3 fix).

Audit scope: read-only review of `D:/Project/agmag/.agents/handoff/verify-0.11.2/` (`2026-12-09-agm-0.11.2-plan.md`, `lane-a.diff`, `lane-b.diff`, `lane-c.diff`, `release.diff`, `fix-b68c323.diff`, `agm-0.11.2-{a-1,b-2,c-2,r-1}.md`), `D:/Project/agmag` (`e07dd5c` + `b68c323`), and release worktree `D:/Project/agmag.wt/agm-0.11.2-release` (`7db4436`).

---

## Focus 1: Daemon Stop Safety — PASS

1. **Recorded-daemon identity check before kill:**
   - `src/daemon_ctl.rs:301-355`: verifies `lock_is_held` and unchanged `paths.pid` record, enforces `record.start_time != 0 && p.start_time() == record.start_time`, checks `is_agm_exe` (`agm` / `agm.exe`, case-insensitive on Windows and exact on Unix), and invokes `kill(record.pid, record.start_time)`.
   - `src/proc.rs`: `kill_tree` / `plan_kill` enforces `protected_agent` (Claude/Codex refusal) and start-time identity checks via Linux `PidFd` and Windows `OpenProcess` + `windows_process_start` handle-based verification before `TerminateProcess`.
2. **Post-kill lock poll and stale cleanup:**
   - `src/daemon_ctl.rs:357-367`: after `kill(...)`, polls `!lock_is_held` up to `FORCED_LOCK_TIMEOUT` (5s) and removes `pid` / `stop` only when `read_pid(&paths.pid)? == Some(&record)`.
   - `fix-b68c323.diff`: adds retry loop (up to 2s) in `acquire_after_guard_drop_succeeds` for WSL drvfs lock timing.
3. **`hc events` child reaping:**
   - `src/ops.rs` (`lane-b.diff:733-781, 866-870`): `daemon_loop` tracks the spawned `hc events` child behind `AtomicBool` + `Mutex<Option<Child>>` and kills + `wait()`s it on exit without respawning.
4. **Worker, headless run, and MCP boundaries:**
   - `src/main.rs:916-919`: `run_caller_allowed` permits only `DaemonCmd::Status` when `AGM_RUN_ID` is set.
   - `src/main.rs:1810-1840, 1885-1896`: `require_daemon_operator` refuses `role == "worker"` for `stop` and `--bg`; kill path calls `agmag::proc::kill_tree(pid, Some(start_time))`.
   - `src/mcp.rs:65-157`: `tool_definitions` exposes 10 tools and zero daemon control tools.

---

## Focus 2: `agm mcp --skills` & Protocol Hygiene — PASS

1. **Fail-closed filtering across all 5 skill MCP endpoints (`src/mcp.rs` & `src/skills.rs`):**
   - `src/mcp.rs:490-506` (`allowed_skills`), `508-523` (`with_skill_catalog`), `525-544` (`prompts_list`), `546-600` (`prompts_get`), `602-627` (`resources_read`), and `672-690` (`handle_message`): enforce `restricted_role` + `UnknownSkill` when `--skills` is configured so `resources/list`, `prompts/list`, `skill://index.json`, `resources/read`, and `prompts/get` fail closed outside the allowed skill set + role protocol skill.
   - `src/skills.rs:395-450`: `read_resource` serves `skill://index.json` and `skill://<name>/...` returning `ResourceError::NotFound("unknown skill: {name}")` for unknown/disallowed skills.
2. **Related Wave 3c items in `lane-a.diff`:**
   - Task 2 (`[workflow].max_brief_skills`, default 3) and Task 3 (`BYPASS_RULES` in `agm-{worker,reviewer}-protocol/SKILL.md` + `ratchet_counts_every_review_class`) match the plan.

---

## Focus 3: Runner Restore Safety — FAIL

### Blocker 3.1: `check_restore_paths` omits `--exclude-standard`, breaking restore on any real repository with `.gitignore` entries

- **Location:** `scripts/agm-run.sh:278-291` (`check_restore_paths`) and `scripts/agm-run.sh:293-306` (`restore_worker_diff`), called from `task_loop` (`scripts/agm-run.sh:377-380` in `D:/Project/agmag.wt/agm-0.11.2-release`, `lane-c.diff:177-181`).
- **Code at `scripts/agm-run.sh:286-290`:**
  ```bash
  paths=$(git -C "$WT" ls-files --others --directory --no-empty-directory) || return 1
  if [ -n "$paths" ]; then
    printf 'untracked path blocks restore: %s\n' "${paths%%$'\n'*}" >&2
    return 1
  fi
  ```
- **Why it fails:** `git ls-files --others` without `--exclude-standard` reports gitignored directories/files (`target/`, `node_modules/`, `.pytest_cache/`, `__pycache__/`, `.agents/.runtime/`). When a gate fails after dirtying the worktree or advancing `HEAD`, `restore_worker_diff` calls `check_restore_paths "$1"`:
  1. `check_restore_paths` returns `1` with `untracked path blocks restore: <ignored-dir>`.
  2. `restore_worker_diff` runs `git -C "$WT" reset -q --mixed "$1" && git -C "$WT" reset -q --soft "$2"` and returns `1`, skipping `git reset --hard "$1"`, leaving gate modifications unstaged in the working tree.
  3. `task_loop` aborts the task (`return 1`), skipping fallback models.
- **Concrete failing input (live verification on `D:/Project/agmag`):**
  - Command: `git -C D:/Project/agmag ls-files --others --directory --no-empty-directory`
  - Observed output: exited `0` and printed 25 ignored paths including `.agents/.runtime/`, `.pytest_cache/`, `scripts/__pycache__/`, and `target/`.
  - Why `tests/run_script_test.rs` passed: the `new_repo` test fixtures contain no `.gitignore` or ignored build/cache directories.
- **Required fix:**
  1. Add `--exclude-standard` to `git -C "$WT" ls-files --others --exclude-standard --directory --no-empty-directory` at `scripts/agm-run.sh:286`.
  2. Separately check `git -C "$WT" diff --name-only --no-renames --diff-filter=DT --ignore-submodules=none "$1" --` for on-disk collisions (`[ -e "$WT/$p" ]` or non-directory parent prefix on disk) before running `git reset --hard "$1"`, so gitignored files cannot be silently overwritten by deleted/typechanged tracked paths.
  3. Add paired tests in `tests/run_script_test.rs`:
     - Positive: `.gitignore` with `target/` and an existing `target/keep.txt` -> failed gate restores cleanly and preserves `target/keep.txt`.
     - Negative: ignored `src/a.rs/ignored.log` colliding with a `D`/`T` tracked `src/a.rs` -> restore refuses cleanly and preserves the ignored file.

---

## Focus 4: Docs Claims vs Code — PASS (pending Blocker 3.1 fix)

1. **Updated files (`release.diff`):** `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`, `README.md`, `README_vi.md`, `docs/AGM-0.4.0-GUIDE.md` §12.8, `tests/cli_test.rs` (`release_docs_cover_daemon_bg_and_stop`), `tests/mcp_test.rs`.
2. **Release lint & encoding checks on `D:/Project/agmag.wt/agm-0.11.2-release`:**
   - `python -B D:/Project/agmag.wt/agm-0.11.2-release/scripts/lint_harness.py --root D:/Project/agmag.wt/agm-0.11.2-release` -> `Harness lint: 80 documents, 0 errors.`
   - `CHANGELOG.md` line endings -> `357` CRLF lines, `0` LF-only lines.
3. **Dependency on Focus 3:** The runner-restore safety claim in the release docs requires fixing Blocker 3.1 (`scripts/agm-run.sh:286`) before merging `0.11.2`.


---

## Round 2 (fix commit f4f192e) — PASS

Overall: **PASS** (Blocker 3.1 fixed in `f4f192e` on `D:/Project/agmag.wt/agm-0.11.2-release`; `7db4436..f4f192e`, 5 files, `+97/-6`, matching `fix-f4f192e.diff`).

1. **Untracked vs gitignored filter (`scripts/agm-run.sh:288`):**
   - `check_restore_paths` now runs `git -C "$WT" ls-files --others --exclude-standard --directory --no-empty-directory`.
   - Live check on `D:/Project/agmag`: returned only genuinely untracked `.agents/reviews/agm-0.11.2-r-1.md` and excluded all 25 gitignored directories (`target/`, `.pytest_cache/`, `scripts/__pycache__/`, `.agents/.runtime/`).
2. **`D`/`T` on-disk collision guard (`scripts/agm-run.sh:296-312`):**
   - Checks `git -C "$WT" diff --name-only --no-renames --diff-filter=DT --ignore-submodules=none "$1" --`, refusing restore when `[ -e "$WT/$path" ] || [ -L "$WT/$path" ]` or any parent prefix satisfies `[ -e "$WT/$parent" ] && [ ! -d "$WT/$parent" ]`. Empty output passes cleanly so normal deleted tracked files still restore.
3. **Paired tests (`tests/run_script_test.rs:1434-1500`):**
   - Added `gitignored_build_dir_does_not_block_restore` (positive) and `ignored_file_colliding_with_deleted_tracked_path_blocks_restore` (negative).
4. **Docs, harness lint, and CRLF (`CHANGELOG.md:16`, `README.md:560`, `README_vi.md:551`):**
   - Updated docs to clarify that gitignored files neither block restore nor get deleted.
   - Re-checked at `f4f192e` in `D:/Project/agmag.wt/agm-0.11.2-release`: `lint_harness.py` -> `Harness lint: 80 documents, 0 errors.`; `CHANGELOG.md` -> `CRLF 357`, `LF_only 0`.
5. **Non-blocking notes (future hardening, not blocking `0.11.2`):**
   - `scripts/agm-run.sh:307`: `[ -e "$WT/$parent" ] && [ ! -d "$WT/$parent" ]` does not catch a dangling symlink or symlink-to-directory at a gitignored parent path (`[ -L "$WT/$parent" ]` would cover both).
   - `scripts/agm-run.sh:296`: `git diff --name-only` without `-c core.quotePath=false` (or `-z`) could quote non-ASCII/special-character paths.
