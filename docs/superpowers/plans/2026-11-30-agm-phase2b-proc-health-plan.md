# agm Phase 2b — process-tree kill via `sysinfo` + machine health guard (target 0.6.1)

**Base:** branch `feat/phase2b-proc-health`, created from the finished `feat/phase2-workflow` (agm 0.6.0).
**Why:** (1) three call sites shell out to `taskkill /T /F` and ignore its result; (2) `src/workflow/gate.rs` (`ShellGate`) runs `cmd /C <gate>` and on timeout calls only `child.kill()`, so `cargo`/`rustc` grandchildren keep running and hold `target/` locks; (3) agents are spawned without looking at RAM/CPU pressure, although `src/sysmon.rs` already samples both with `sysinfo`.

## Global constraints (every task)

- Synchronous crate: no tokio, no new dependencies. Use the existing `sysinfo` (0.40.4, features `system`, `disk`) and `windows-sys`. Must build with `cargo test --offline`.
- Gates after every task: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`.
- TDD: write the listed failing tests first.
- Keep each file's existing line endings (`git ls-files --eol`; `src/main.rs`, `src/tui.rs`, `CHANGELOG.md` are CRLF, most others LF). No whole-file rewrites.
- Safety invariant (hard): nothing may ever kill or interrupt a Claude Code or Codex process. `actions::authorize` and `Caller::Agent` behaviour are unchanged.
- Tests that spawn real processes must only kill processes they started themselves, and must clean up even on failure.

## Task 1: `src/proc.rs` — safe process-tree kill

**Goal:** one shared, checked tree-kill used everywhere instead of `taskkill`.

- Pure core (unit-testable, no OS calls):
  - `pub struct ProcNode { pub pid: u32, pub parent: Option<u32>, pub name: String, pub exe: Option<String>, pub cmd: String, pub start_time: u64 }`
  - `pub fn plan_kill(nodes: &[ProcNode], root: u32, root_start: Option<u64>) -> Result<Vec<u32>>`: collect `root` plus all descendants (follow `parent`, guard against cycles), return them leaves-first (children before parents). Error if `root` is missing, if `root_start` is given and differs from the node's `start_time` (PID reuse), or if **any** node in the tree is classified as Claude Code or Codex by `crate::sysmon::agent_of(name, exe, cmd)` (refuse the whole kill, error names the pid and agent).
- OS layer: `pub fn snapshot() -> Vec<ProcNode>` using `sysinfo::System` refreshed with a minimal `ProcessRefreshKind` (pid, parent, name, exe, cmd); `pub fn kill_tree(pid: u32, start_time: Option<u64>) -> Result<KillReport>` = snapshot → `plan_kill` → kill each pid with `sysinfo::Process::kill()` → re-snapshot and report pids still alive (`KillReport { killed: Vec<u32>, survivors: Vec<u32> }`).
- `pub fn kill_child_tree(child: &mut std::process::Child)`: `kill_tree(child.id(), None)`, then `child.kill()` + `child.wait()` as fallback; never panics.
- Replace the `taskkill` blocks in `src/codex_quota.rs` (`kill_tree`), `src/opencode_quota.rs`, `src/opencode_models.rs` with `proc::kill_child_tree`.
- Tests first:
  - `plan_kill` ordering (leaves first) on a synthetic 3-level tree; cycle safety; missing root; start-time mismatch rejected.
  - Guard: a tree containing a node whose name/cmd `agent_of` maps to `claude-code` or `codex` is refused and nothing is returned.
  - Integration (real OS): spawn a shell that starts a long-sleeping grandchild (Windows: `cmd /C "ping -n 60 127.0.0.1 >NUL"` launched from another `cmd /C`; Unix: `sh -c "sleep 60 & sleep 60"`), call `kill_child_tree`, assert no survivors within 5 s.
- Done: no `taskkill` string left in `src/`; tests green.

## Task 2: `ShellGate` kills the whole gate tree on timeout

- In `src/workflow/gate.rs`, on timeout replace `child.kill()` with `crate::proc::kill_child_tree(&mut child)`; record survivors (if any) in the gate failure text.
- Test first: a gate command that starts a grandchild which would write a marker file after 3 s; gate timeout 1 s; assert the gate reports timeout AND the marker file never appears after waiting 5 s.

## Task 3: machine health check (`sysmon` verdict + `agm sys --check`)

- Config (`src/config.rs`, `Policy`, `#[serde(default)]`, backward compatible):
  - `spawn_max_ram_pct: Option<f64>` default `Some(95.0)`
  - `spawn_warn_cpu_pct: Option<f64>` default `Some(95.0)` — **advisory only, never blocks** (user decision 2026-11-30: CPU pressure only slows things down; RAM exhaustion is what breaks the machine)
  - `spawn_cpu_samples: u32` default `5`, `spawn_cpu_interval_ms: u64` default `1000` — CPU is the **average** of N samples taken this far apart, so short spikes are ignored (clamp samples 1..=30, interval >= `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`)
  - `spawn_min_free_disk_gb: Option<f64>` default `None` (blocking when set)
  - `None` disables that check. Validate percentages 1.0..=100.0 (disk >= 0).
- Pure fn in `src/sysmon.rs`: `pub fn health_verdict(ram_pct: Option<f64>, cpu_avg_pct: Option<f64>, disks: &[DiskStats], p: &Policy) -> Health` with `pub struct Health { pub busy: Vec<String>, pub warnings: Vec<String> }` and `fn is_busy(&self) -> bool { !self.busy.is_empty() }`. RAM over threshold and disk under minimum go to `busy`; CPU average over `spawn_warn_cpu_pct` goes to `warnings` only. Reasons are short English strings like `ram 96.1% > 95%`, `cpu avg 97.4% > 95% (5 samples)`, `disk C: 3.2 GB free < 5 GB`. Missing data never makes it busy.
- Pure helper `pub fn average(samples: &[f64]) -> Option<f64>` (None for empty).
- `pub fn sample_health(p: &Policy) -> Health`: read RAM/disk once; for CPU take `spawn_cpu_samples` readings `spawn_cpu_interval_ms` apart with `SysSampler` (first reading primes the counter and is discarded) and average them (default about 5 s).
- CLI: `agm sys --check` prints `ok`, `ok (warn: <warnings>)` or `busy: <reasons>`; exits `0` when not busy (warnings included) or `7` when busy; `--json` prints `{"status":"ok|busy","busy":[...],"warnings":[...],"ram_pct":..,"cpu_avg_pct":..,"cpu_samples":N}`. `--samples N` overrides `spawn_cpu_samples` for one call (e.g. `--samples 1` for a quick check). Add exit code 7 to the CLI docs.
- Tests first: `average` tests; verdict table tests (ok; ram over → busy; cpu avg over → warning only, not busy; spike vs sustained sample sets via `average`; disk under → busy; None-disabled; missing data); config default/round-trip/old-file test; CLI test for `--check --json --samples 1` shape (do not assert ok/busy, the machine varies).

## Task 4: spawn and workflow respect the health verdict

- `actions::spawn` path: before spawning a worker, call an injectable probe (trait `HealthProbe { fn check(&self, p: &Policy) -> Health }`, real impl = `sysmon::sample_health`, tests use a fake). Warnings (CPU) never block: they are appended to the spawn result/log line and recorded once as action `spawn_cpu_warn`. If busy (RAM/disk):
  - `Caller::Agent` (MCP, workflow, rotation): refuse with error `machine busy: <reasons>` and record an action row `spawn_busy` (no side effects).
  - `Caller::User`: refuse unless the new flag `agm spawn --ignore-health` is given (user-only; agents can never bypass).
- Workflow engine: a run in `queued`/`spawning` that hits Busy stays where it is, records one `resource_wait` action per run per episode (not every tick), and retries on later ticks; it never fails or escalates tier because of Busy.
- Rotation successor spawns are subject to the same check (they are agent-caller spawns).
- The check never kills anything and never touches Claude Code/Codex sessions.
- Tests first: fake probe Busy → MCP `agm_spawn` refused with no terminal created; user spawn refused without flag, allowed with flag; workflow run waits then proceeds when the fake flips to Ok, and `resource_wait` is recorded once.

## Task 5: release 0.6.1

- Bump `Cargo.toml` version to 0.6.1 (+ `Cargo.lock`), CHANGELOG entry in Vietnamese (keep CRLF), document `[policy].spawn_max_ram_pct/spawn_warn_cpu_pct/spawn_cpu_samples/spawn_cpu_interval_ms/spawn_min_free_disk_gb`, `agm sys --check [--samples N]` (exit 7 = busy; CPU is advisory), `agm spawn --ignore-health` in README.md and README_vi.md and `docs/AGM-0.4.0-GUIDE.md` where config/CLI are listed.
- Gates green; no new tests required for this task.

## Task 6: gate output collection respects the deadline (review finding B3)

Source: Phase 2 review B (`docs/reviews/2026-11-30-phase2-B.hungerg-free.md`, finding 3), still open after the Phase 2 merge.

- In `src/workflow/gate.rs` `ShellGate::run`: after the shell exits (or after the timeout tree-kill), joining the stdout/stderr reader threads must not block past the gate deadline. Use channels / `recv_timeout` (or join with a bounded wait) for the readers; if a descendant still holds the pipes open when the deadline passes, kill the gate tree with `crate::proc::kill_child_tree`-style cleanup (by the recorded pid/start time), report `gate output still held open after exit` in the failure text, and return without waiting further. Readers that finish late must not panic or write after return.
- Do not change the tree-kill semantics from Task 2 or the safety guard (never kill Claude Code/Codex).
- Tests first: a gate command whose shell exits 0 immediately while a background descendant keeps stdout open for 30 s (Windows: `cmd /C "start /B ping -n 30 127.0.0.1 & exit 0"` style; Unix: `sh -c "sleep 30 & exit 0"`) with a 2 s gate timeout → `run` returns within 5 s with a failure that mentions the held output, and the descendant is gone afterwards.

## Task 7: agent kill/interrupt requires a fresh OpenCode classification

Source: Copilot review of Phase 2b (`docs/reviews/2026-11-30-phase2b-copilot.md`), valid pre-existing finding.

- `src/actions.rs`: for `Caller::Agent` calling `kill` or `interrupt`, authorization must use only a **fresh, successful** `hc.get(terminal)` whose parsed app is `opencode`. If `hc.get` fails, returns no app, or returns any other app (`claude-code`, `codex`, unknown), refuse (fail closed) with a clear error; never fall back to the stored app for this decision. `Caller::User` behaviour is unchanged (it may keep using the stored app as a hint, but still never kills Claude Code/Codex without the existing confirmation rules).
- Keep `current_app` for display/other callers if used elsewhere; introduce a separate `fresh_app` (or a flag) for the agent kill/interrupt path. The workflow `retire` path (already requiring a fresh `hc.get`) must keep working.
- Tests first (fake `Hc`): agent kill when `hc.get` errors and the store says `opencode` → refused, no `hc.kill` call; agent kill when fresh app is `codex` while store says `opencode` → refused; fresh `opencode` → allowed; same three cases for interrupt; existing user-path tests unchanged.
