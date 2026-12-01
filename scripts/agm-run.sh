#!/usr/bin/env bash
# scripts/agm-run.sh — maintained headless runner (agm 0.9.0): one / tasks / retake.
# agm records runs; this script launches workers and posts outcomes. The worker gets
# AGM_RUN_ID as a per-command prefix; the script itself never exports it.
set -u

AGM_BIN="${AGM_BIN:-agm}"
AGM_RUN_TIMEOUT="${AGM_RUN_TIMEOUT:-3000}"
STUB="${AGM_RUN_TOOL_OVERRIDE:-}"
SKIP_HEALTH="${AGM_RUN_SKIP_HEALTH:-0}"
GATE_CMD="${GATE_CMD:-}"
AGM_RUN_TRAILER="${AGM_RUN_TRAILER:-}"
LOG_DIR="${AGM_RUN_LOG_DIR:-${TMPDIR:-/tmp}/agm-run}"
WT=""
PLAN=""
BATCH=""
PREFIX=""
NOTEST=""
CURRENT_RUN=""
LAST_RID=""
LAST_REASON=""
DONE_OK=0
STOP_REASON=""
RETAKE_OF=""
RETAKE_NOTE=""

mkdir -p "${LOG_DIR}"
STATUS_FILE="${LOG_DIR}/STATUS.txt"
note() { echo "$(date +%H:%M:%S) $*" | tee -a "$STATUS_FILE"; }

agm() { command "${AGM_BIN:-agm}" "$@"; }

count_tests() { git -C "$WT" grep -h '#\[test\]' "$1" -- src tests 2>/dev/null | wc -l; }
count_tests_wt() { grep -rh '#\[test\]' "$WT/src" "$WT/tests" 2>/dev/null | wc -l; }

wait_health() {
  if [ "${SKIP_HEALTH}" = "1" ]; then return 0; fi
  for i in $(seq 1 30); do
    out=$("$AGM_BIN" sys --check --samples 3 2>&1); rc=$?
    if [ $rc -eq 0 ]; then
      case "$out" in *warn*) note "health: $out";; esac
      return 0
    fi
    note "health busy ($out), waiting 30s"; sleep 30
  done
  note "health still busy after 15 min, continuing"
}

gates() { # $1 = log file
  if [ -n "$GATE_CMD" ]; then bash -c "$GATE_CMD" >"$1" 2>&1; return; fi
  ( cd "$WT" && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --offline --no-fail-fast ) >"$1" 2>&1
}

run_worker() { # $1 = model, $2 = prompt, $3 = logfile, $4 = run id
  local m="$1" p="$2" lf="$3" rid="$4"
  if [ -n "$STUB" ]; then
    ( cd "$WT" && AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" "$STUB" "$p" </dev/null >"$lf" 2>&1 )
    return $?
  fi
  if [ "$m" = "codex" ]; then
    AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" codex exec --dangerously-bypass-approvals-and-sandbox -m gpt-6.2-sol -C "$WT" "$p" </dev/null >"$lf" 2>&1
  elif [ "$m" = "copilot" ]; then
    AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" copilot -p "$p" --model "$m" --allow-tool shell </dev/null >"$lf" 2>&1
  else
    local extra=""
    case "$m" in openai/*) extra="--standalone";; esac
    ( cd "$WT" && AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" opencode run $extra --model "$m" "$p" </dev/null >"$lf" 2>&1 )
  fi
}

tool_of() {
  case "$1" in
    codex | copilot) echo "$1" ;;
    */*) echo "${1%%/*}" ;;
    *) echo "other" ;;
  esac
}

task_prompt() { # $1 = task number, $2 = title
  cat <<EOF
You are implementing ONE task of the plan $PLAN in the Rust repo at $WT (current directory). Read the spec it references and the '$2' section of the plan, then the code it names. Implement only that task, TDD: write the failing tests first, then the code. Run the gates yourself before finishing: cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test --offline --no-fail-fast. Keep each file's existing line endings. Do NOT commit, push, create branches or touch other tasks. Finish by printing a short DONE summary (files changed, tests added).
EOF
}

commit_message() { # $1 = title, $2 = model, $3 = run id
  local msg="${PREFIX}: ${1}"
  msg="${msg}

Worker: ${2}
Run: run:${3}"
  if [ -n "${AGM_RUN_TRAILER}" ]; then
    msg="${msg}

${AGM_RUN_TRAILER}"
  fi
  printf '%s\n' "$msg"
}

task_loop() { # $1 = task number, $2 = models comma list
  local N="$1" MODELS="$2"
  local base title
  base=$(count_tests HEAD)
  title=$(grep -m1 -E "^#+ +Task ${N}\b" "$WT/$PLAN" | sed -E 's/^#+ +//')
  [ -z "$title" ] && title="Task ${N}"
  note "== ${title} (base tests ${base}) models=${MODELS}"
  local fail_tail=""
  DONE_OK=0
  STOP_REASON=""
  LAST_RID=""
  LAST_REASON=""
  local ML
  IFS=, read -ra ML <<<"$MODELS"
  local m rid safe prompt rc now check_out idx
  local stop_args
  idx=0
  for m in "${ML[@]}"; do
    idx=$((idx + 1))
    wait_health
    check_out=$(agm run check --batch "${BATCH:-}")
    case "$check_out" in
      *cancelled*) note "batch ${BATCH:-} cancelled"; return 1 ;;
    esac
    safe=$(echo "$m" | tr '/' '_')
    prompt="$(task_prompt "$N" "$title")"
    note "worker ${m} start"
    rid=$(agm run start --tool "$(tool_of "$m")" --model "$m" --worktree "$WT" --task "$N" --title "$title" --plan "$PLAN" --batch "${BATCH:-}" --prompt "$prompt" --json | sed -n 's/.*"id": *\([0-9]*\).*/\1/p')
    CURRENT_RUN="$rid"
    note "run ${rid} started (worker ${m})"
    run_worker "$m" "$prompt" "$LOG_DIR/task${N}-${safe}.log" "$rid"
    rc=$?
    note "worker ${m} exit $rc"
    stop_args=()
    if [ "$rc" -ne 0 ]; then
      local reason="exit"
      [ "$rc" -eq 124 ] && reason="timeout"
      if [ "$idx" -eq "${#ML[@]}" ]; then stop_args+=(--stop); fi
      agm run finish "$rid" --status failed --reason "$reason" --exit "$rc" ${stop_args[@]+"${stop_args[@]}"}
      LAST_RID="$rid"
      LAST_REASON="$reason"
      continue
    fi
    if agm run show "$rid" --json | grep -qE '"asked"[[:space:]]*:[[:space:]]*true'; then
      agm run finish "$rid" --status failed --reason question
      CURRENT_RUN=""
      note "task ${N} stopped: run ${rid} asked the user"
      STOP_REASON="question"
      return 0
    fi
    if [ -z "$(git -C "$WT" status --porcelain)" ]; then
      note "worker ${m}: no changes"
      fail_tail="(no changes were made)"
      if [ "$idx" -eq "${#ML[@]}" ]; then stop_args+=(--stop); fi
      agm run finish "$rid" --status failed --reason no_changes ${stop_args[@]+"${stop_args[@]}"}
      LAST_RID="$rid"
      LAST_REASON="no_changes"
      continue
    fi
    note "gates..."
    if gates "$LOG_DIR/task${N}-${safe}-gates.log"; then
      now=$(count_tests_wt)
      if ! [[ " ${NOTEST:-} " == *" $N "* ]] && [ "$now" -le "$base" ]; then
        note "gates green but #[test] $base -> $now (no new tests)"
        fail_tail="Gates pass but no new #[test] was added; the task requires tests."
        continue
      fi
      git -C "$WT" add -A && git -C "$WT" commit -q -m "$(commit_message "$title" "$m" "$rid")"
      note "COMMIT $(git -C "$WT" rev-parse --short HEAD) tests $base -> $now"
      agm run finish "$rid" --status done --commit "$(git -C "$WT" rev-parse --short HEAD)" --tests "${base}:${now}"
      DONE_OK=1
      return 0
    fi
    fail_tail=$(tail -60 "$LOG_DIR/task${N}-${safe}-gates.log")
    note "gates FAIL (${m})"
    if [ "$idx" -eq "${#ML[@]}" ]; then stop_args+=(--stop); fi
    agm run finish "$rid" --status failed --reason gates --detail "$fail_tail" ${stop_args[@]+"${stop_args[@]}"}
    LAST_RID="$rid"
    LAST_REASON="gates"
  done
  if [ "$DONE_OK" -eq 1 ]; then
    note "ALL DONE"
    return 0
  fi
  if [ "${STOP_REASON}" = "question" ]; then
    return 0
  fi
  note "STOP: all models failed on ${title}"
  return 1
}

finish_abandoned_now() {
  if [ -n "${CURRENT_RUN:-}" ]; then
    note "run ${CURRENT_RUN} abandoned"
    agm run finish "${CURRENT_RUN}" --status abandoned --reason cancelled >/dev/null 2>&1 || true
    CURRENT_RUN=""
  fi
}
trap finish_abandoned_now EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<'EOF'
Usage: scripts/agm-run.sh one   --tool opencode|codex|copilot --model M --worktree DIR --title TEXT [--task ID] [--plan PATH] [--batch B] (--prompt TEXT | --prompt-file F) [-- TOOL-ARGS...]
       scripts/agm-run.sh tasks --worktree DIR --plan PATH [--batch B] [--prefix "feat(x)"] [--no-test-growth "0 14"] [--gates "CMD"] "N:MODEL[,MODEL…]" …
       scripts/agm-run.sh retake RUN_ID [--models "MODEL[,MODEL…]"] [--note TEXT]

Examples:
  scripts/agm-run.sh one --tool codex --model gpt-6.2-sol --worktree . --title "Task 1: x" --task 1 --batch b1 --prompt-file p.txt
  scripts/agm-run.sh tasks --worktree . --plan docs/plans/2026-12-01-agm-runs-messages.md --batch 20261201-1015-agm-runs-messages "1:codex/gpt-6.2-sol,2:opencode/deepseek-v4-pro"
  scripts/agm-run.sh retake 41 --models "codex/gpt-6.2-sol,opencode/deepseek-v4-pro" --note "remove it"

Copilot reviews: the --allow-tool list must allow the shell so the worker can run `agm send`.
EOF
}

cmd_one() {
  local tool="" model="" wt="" title="" task="" plan="" batch="" prompt="" prompt_file=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --tool) tool="$2"; shift 2 ;;
      --model) model="$2"; shift 2 ;;
      --worktree) wt="$2"; shift 2 ;;
      --title) title="$2"; shift 2 ;;
      --task) task="$2"; shift 2 ;;
      --plan) plan="$2"; shift 2 ;;
      --batch) batch="$2"; shift 2 ;;
      --prompt) prompt="$2"; shift 2 ;;
      --prompt-file) prompt_file="$2"; shift 2 ;;
      --) shift; break ;;
      *) break ;;
    esac
  done
  if [ -n "$prompt_file" ]; then prompt="$(cat "$prompt_file")"; fi
  if [ -z "$prompt" ]; then
    echo "scripts/agm-run.sh one: one of --prompt or --prompt-file is required" >&2
    exit 2
  fi
  local rid
  rid=$(agm run start --tool "$tool" --model "$model" --worktree "$wt" --task "$task" --title "$title" --plan "$plan" --batch "${batch:-}" --prompt "$prompt" --json | sed -n 's/.*"id": *\([0-9]*\).*/\1/p')
  CURRENT_RUN="$rid"
  note "run ${rid} started (one: ${title:-task ${task}})"
  local rc=0
  run_worker "$model" "$prompt" "$LOG_DIR/one-${rid}.log" "$rid"
  rc=$?
  if [ "$rc" -eq 0 ]; then
    agm run finish "$rid" --status done --commit "$(git -C "$WT" rev-parse --short HEAD)"
    CURRENT_RUN=""
    note "run ${rid} done"
  else
    local reason="exit"
    [ "$rc" -eq 124 ] && reason="timeout"
    agm run finish "$rid" --status failed --reason "$reason" --exit "$rc"
    CURRENT_RUN=""
    note "run ${rid} failed (${reason})"
    exit 1
  fi
}

cmd_tasks() {
  local wt="" plan="" batch="" prefix="" notest="" gates_log=""
  local specs=()
  while [ $# -gt 0 ]; do
    case "$1" in
      --worktree) wt="$2"; shift 2 ;;
      --plan) plan="$2"; shift 2 ;;
      --batch) batch="$2"; shift 2 ;;
      --prefix) prefix="$2"; shift 2 ;;
      --no-test-growth) notest="$2"; shift 2 ;;
      --gates) GATE_CMD="$2"; shift 2 ;;
      *) specs+=("$1"); shift ;;
    esac
  done
  WT="$wt"
  PLAN="$plan"
  BATCH="${batch:-$(date +%Y%m%d-%H%M%S)-$(basename "$PLAN" .md)}"
  PREFIX="${prefix:-feat($(basename "$PLAN" .md))}"
  NOTEST="${notest:-}"
  local spec rc
  for spec in "${specs[@]}"; do
    task_loop "${spec%%:*}" "${spec#*:}"
    rc=$?
    if [ "$rc" -ne 0 ]; then exit "$rc"; fi
  done
}

cmd_retake() {
  local rid="$1"
  shift
  local models="" note_text=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --models) models="$2"; shift 2 ;;
      --note) note_text="$2"; shift 2 ;;
      *) break ;;
    esac
  done
  local old_json tool model task title
  old_json=$(agm run show "$rid" --json)
  tool=$(printf '%s' "$old_json" | sed -n 's/.*"tool": *"\([^"]*\)".*/\1/p')
  model=$(printf '%s' "$old_json" | sed -n 's/.*"model": *"\([^"]*\)".*/\1/p')
  task=$(printf '%s' "$old_json" | sed -n 's/.*"task": *"\([^"]*\)".*/\1/p')
  title=$(printf '%s' "$old_json" | sed -n 's/.*"title": *"\([^"]*\)".*/\1/p')
  if [ -z "$models" ]; then
    if [ -n "$tool" ] && [ -n "$model" ]; then models="${tool}/${model}"; fi
  fi
  if [ -z "$models" ]; then models="codex/gpt-6.2-sol"; fi
  RETAKE_OF="$rid"
  RETAKE_NOTE="$note_text"
  task_loop "$task" "$models"
}

cmd="${1:-}"
case "$cmd" in
  one) shift; cmd_one "$@" ;;
  tasks) shift; cmd_tasks "$@" ;;
  retake) shift; cmd_retake "$@" ;;
  -h | --help | help) usage ;;
  *) usage; exit 2 ;;
esac
