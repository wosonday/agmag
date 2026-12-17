#!/usr/bin/env bash
# scripts/agm-run.sh — maintained headless runner (agm 0.11.1): one / tasks / retake.
# agm records runs; this script launches workers and posts outcomes. The worker gets
# AGM_RUN_ID as a per-command prefix; the script itself never exports it.
set -u

AGM_BIN="${AGM_BIN:-agm}"
AGM_RUN_TIMEOUT="${AGM_RUN_TIMEOUT:-3000}"
CODEX_MODEL="${AGM_RUN_CODEX_MODEL:-gpt-6.3-astra}"
STUB="${AGM_RUN_TOOL_OVERRIDE:-}"
SKIP_HEALTH="${AGM_RUN_SKIP_HEALTH:-0}"
GATE_CMD="${GATE_CMD:-}"
ENTRY="${AGM_RUN_ENTRY:-}"
AGM_RUN_TRAILER="${AGM_RUN_TRAILER:-}"
LOG_DIR="${AGM_RUN_LOG_DIR:-${TMPDIR:-/tmp}/agm-run}"
WT=""
PLAN=""
BATCH=""
PREFIX=""
NOTEST=""
CURRENT_RUN=""
DONE_OK=0
RETAKE_OF=""
RETAKE_NOTE=""
TOOL_ARGS=()
# Set by split_model.
M_TOOL=""
M_MODEL=""

mkdir -p "${LOG_DIR}"
STATUS_FILE="${LOG_DIR}/STATUS.txt"
note() { echo "$(date +%H:%M:%S) $*" | tee -a "$STATUS_FILE"; }

agm() { command "${AGM_BIN:-agm}" "$@"; }

detect_langs() {
  local langs=()
  [ -f "$WT/Cargo.toml" ] && langs+=(rust)
  if [ -f "$WT/pyproject.toml" ] || [ -f "$WT/setup.py" ] || [ -f "$WT/setup.cfg" ]; then langs+=(python); fi
  [ -f "$WT/package.json" ] && langs+=(node)
  [ -f "$WT/go.mod" ] && langs+=(go)
  printf '%s\n' "${langs[*]}"
}

count_lang_tests() { # $1 = language, remaining args = git grep revision or working-tree flags
  local lang="$1" pattern
  shift
  local paths=()
  case "$lang" in
    rust) pattern='#\[test\]'; paths=(src tests) ;;
    python) pattern='^[[:space:]]*(async[[:space:]]+)?def test_'; paths=('*.py') ;;
    node) pattern='^[[:space:]]*(it|test)\('; paths=('*.test.*' '*.spec.*') ;;
    go) pattern='^func Test'; paths=('*_test.go') ;;
  esac
  git -C "$WT" grep -h -E -e "$pattern" "$@" -- "${paths[@]}" 2>/dev/null | wc -l
}

count_tests() {
  local lang count total=0
  for lang in $(detect_langs); do
    count=$(count_lang_tests "$lang" "$1")
    total=$((total + count))
  done
  echo "$total"
}

count_tests_wt() {
  local lang count total=0
  for lang in $(detect_langs); do
    count=$(count_lang_tests "$lang" --untracked)
    total=$((total + count))
  done
  echo "$total"
}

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

node_pm() { # package manager from the lockfile
  if [ -f "$WT/pnpm-lock.yaml" ]; then printf '%s\n' pnpm
  elif [ -f "$WT/yarn.lock" ]; then printf '%s\n' yarn
  else printf '%s\n' npm
  fi
}

node_script_present() { # $1 = scripts.<name>
  ( cd "$WT" && node -e 'process.exit(require("./package.json").scripts?.[process.argv[1]] ? 0 : 1)' "$1" ) >/dev/null 2>&1
}

# One Node gate command per line. A missing required script is reported on stderr.
node_gate_cmds() {
  local pm script
  pm=$(node_pm)
  if node_script_present verify; then
    printf '%s\n' "$pm run verify"
    return 0
  fi
  for script in lint test; do
    if ! node_script_present "$script"; then
      printf 'package.json has no "%s" script; add it or pass --gates "CMD"\n' "$script" >&2
      return 1
    fi
  done
  printf '%s\n' "$pm run lint"
  node_script_present typecheck && printf '%s\n' "$pm run typecheck"
  printf '%s\n' "$pm test"
}

python_bin() {
  if [ -n "${AGM_RUN_PYTHON:-}" ]; then printf '%s\n' "$AGM_RUN_PYTHON"
  elif command -v python3 >/dev/null 2>&1; then printf '%s\n' python3
  elif command -v python >/dev/null 2>&1; then printf '%s\n' python
  else return 1
  fi
}

pyproject_has() { # $1 = table name, e.g. mypy; true only for a real header line, not a comment
  local name
  name=$(printf '%s' "$1" | sed 's/\./[.]/g')
  [ -f "$WT/pyproject.toml" ] \
    && grep -qE "^[[:space:]]*\[tool[.]${name}\][[:space:]]*(#.*)?$" "$WT/pyproject.toml"
}

# One Python gate command per line. A missing interpreter is reported on stderr.
python_gate_cmds() {
  local py qpy
  py=$(python_bin) || {
    printf '%s\n' 'no python interpreter found; set AGM_RUN_PYTHON or pass --gates "CMD"' >&2
    return 1
  }
  qpy=$(printf '%q' "$py")
  printf '%s\n' 'ruff check .' 'ruff format --check .'
  if [ -f "$WT/mypy.ini" ] || [ -f "$WT/.mypy.ini" ] || pyproject_has mypy; then
    printf '%s\n' "$qpy -m mypy ."
  fi
  if [ -f "$WT/pyrightconfig.json" ] || pyproject_has pyright; then
    printf '%s\n' 'pyright'
  fi
  if [ -f "$WT/pytest.ini" ] || [ -f "$WT/conftest.py" ] || [ -f "$WT/tests/conftest.py" ] \
    || pyproject_has pytest.ini_options; then
    printf '%s\n' "$qpy -m pytest -q"
  elif [ -d "$WT/tests" ]; then
    printf '%s\n' "$qpy -m unittest discover -s tests"
  else
    printf '%s\n' "$qpy -m unittest discover"
  fi
}

# The gate commands, joined by "; " for the worker prompt. Every segment must
# fail by exit code and contain no ";", because agm gate run splits the summary on ";".
gate_summary() {
  if [ -n "$GATE_CMD" ]; then printf '%s\n' "$GATE_CMD"; return 0; fi
  local langs lang c out="" cmds=() node_out py_out
  langs=$(detect_langs)
  if [ -z "$langs" ]; then
    printf '%s\n' 'no gates detected (no Cargo.toml, pyproject.toml, setup.py, setup.cfg, package.json or go.mod); pass --gates "CMD"' >&2
    return 1
  fi
  for lang in $langs; do
    case "$lang" in
      rust) cmds+=('cargo fmt --check' 'cargo clippy --all-targets -- -D warnings' 'cargo test --offline --no-fail-fast') ;;
      python)
        py_out=$(python_gate_cmds) || return 1
        while IFS= read -r c; do cmds+=("$c"); done <<<"$py_out" ;;
      node)
        node_out=$(node_gate_cmds) || return 1
        while IFS= read -r c; do cmds+=("$c"); done <<<"$node_out" ;;
      go) cmds+=('test -z "$(gofmt -l .)"' 'go vet ./...' 'go test ./...') ;;
    esac
  done
  for c in "${cmds[@]}"; do out="${out:+$out; }$c"; done
  printf '%s\n' "$out"
}

# MODEL → M_TOOL + M_MODEL: `codex`, `codex:<model>`, `copilot[:<model>]`, or an OpenCode provider/model.
split_model() {
  case "$1" in
    codex) M_TOOL=codex; M_MODEL="$CODEX_MODEL" ;;
    codex:* | codex/*) M_TOOL=codex; M_MODEL="${1#codex?}" ;;
    copilot) M_TOOL=copilot; M_MODEL="" ;;
    copilot:* | copilot/*) M_TOOL=copilot; M_MODEL="${1#copilot?}" ;;
    *) M_TOOL=opencode; M_MODEL="$1" ;;
  esac
}

run_worker() { # $1 = tool, $2 = model, $3 = prompt, $4 = logfile, $5 = run id
  local t="$1" m="$2" p="$3" lf="$4" rid="$5"
  if [ -n "$STUB" ]; then
    ( cd "$WT" && AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" "$STUB" "$p" </dev/null >"$lf" 2>&1 )
    return $?
  fi
  case "$t" in
    codex)
      AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" codex exec \
        -m "${m#openai/}" -C "$WT" ${TOOL_ARGS[@]+"${TOOL_ARGS[@]}"} "$p" </dev/null >"$lf" 2>&1 ;;
    copilot)
      local margs=()
      [ -n "$m" ] && margs=(--model "$m")
      ( cd "$WT" && AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" copilot -p "$p" \
        ${margs[@]+"${margs[@]}"} ${TOOL_ARGS[@]+"${TOOL_ARGS[@]}"} </dev/null >"$lf" 2>&1 ) ;;
    *)
      if [ "$m" != opencode/deepseek-v4.1-flash-free ]; then
        echo "OpenCode requires opencode/deepseek-v4.1-flash-free" >"$lf"
        return 2
      fi
      ( cd "$WT" && AGM_RUN_ID="run:${rid}" timeout "${AGM_RUN_TIMEOUT}" opencode run \
        --model "$m" ${TOOL_ARGS[@]+"${TOOL_ARGS[@]}"} "$p" </dev/null >"$lf" 2>&1 ) ;;
  esac
}

prompt_tail() {
  cat <<'EOF'

You run headless as $AGM_RUN_ID; nobody reads your terminal. When you finish, run:
  agm send parent --type REPORT "<1-2 lines: files changed, tests added>"
If you cannot continue without a decision, run:
  agm send user --type QUESTION "<question>"
and stop. Use no other agm command.
EOF
}

task_prompt() { # $1 = title, $2 = gates
  cat <<EOF
You are implementing ONE task of the plan $PLAN in the repository at $WT (current directory). Read the spec it references and the '$1' section of the plan, then the code it names. Implement only that task, TDD: write the failing tests first, then the code. Run the gates yourself before finishing: $2. Keep each file's existing line endings. Do NOT commit, push, reset, create branches or touch other tasks. Finish by printing a short DONE summary (files changed, tests added).
EOF
  prompt_tail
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

# Start a run and print its id. Retakes copy the worktree, plan, task, title and prompt from RETAKE_OF.
start_run() { # $1 = tool, $2 = model, $3 = task, $4 = title, $5 = prompt
  local args=(run start --tool "$1" --batch "${BATCH:-}" --json)
  [ -n "$2" ] && args+=(--model "$2")
  if [ -n "$RETAKE_OF" ]; then
    args+=(--retake-of "$RETAKE_OF")
    [ -n "$RETAKE_NOTE" ] && args+=(--note "$RETAKE_NOTE")
  else
    args+=(--worktree "$WT" --prompt "$5")
    [ -n "$3" ] && args+=(--task "$3")
    [ -n "$4" ] && args+=(--title "$4")
    [ -n "$PLAN" ] && args+=(--plan "$PLAN")
  fi
  agm "${args[@]}" | sed -n 's/^  "id": *\([0-9]*\).*/\1/p' | head -n1
}

# Finish a failed attempt; on the last model `--stop` also puts one BLOCKED item in the user's inbox.
fail_run() { # $1 = run id, $2 = is last (0/1), rest = finish args
  local rid="$1" last="$2"
  shift 2
  local stop=()
  [ "$last" -eq 1 ] && stop=(--stop)
  agm run finish "$rid" --status failed "$@" ${stop[@]+"${stop[@]}"}
  CURRENT_RUN=""
}

# A hard reset can delete gate-created paths, including paths added to the index and
# gate-created files sitting where the reset must restore a tracked file.
check_restore_paths() {
  local path parent tmp
  tmp=$(mktemp) || return 1
  # Read every list NUL-separated: git quotes non-ASCII names otherwise and the
  # on-disk checks below would miss them. Each list goes through a temp file so a
  # failed git call refuses the restore instead of reading an empty stream.
  git -C "$WT" diff --cached --ita-visible-in-index --name-only \
    --no-renames --diff-filter=AU --ignore-submodules=none -z "$1" -- >"$tmp" ||
    { rm -f "$tmp"; return 1; }
  while IFS= read -r -d '' path; do
    printf 'added or unmerged index path blocks restore: %s\n' "$path" >&2
    rm -f "$tmp"
    return 1
  done < "$tmp"
  # Ignored files neither block the restore nor get deleted by it.
  git -C "$WT" ls-files --others --exclude-standard --directory --no-empty-directory \
    -z >"$tmp" ||
    { rm -f "$tmp"; return 1; }
  while IFS= read -r -d '' path; do
    printf 'untracked path blocks restore: %s\n' "$path" >&2
    rm -f "$tmp"
    return 1
  done < "$tmp"
  # Hard reset would recreate each deleted/typechanged tracked path. Refuse when the
  # path or a parent is occupied by something the reset would replace (an ignored file
  # or a directory holding ignored files).
  git -C "$WT" diff --name-only --no-renames --diff-filter=DT \
    --ignore-submodules=none -z "$1" -- >"$tmp" ||
    { rm -f "$tmp"; return 1; }
  while IFS= read -r -d '' path; do
    [ -n "$path" ] || continue
    if [ -e "$WT/$path" ] || [ -L "$WT/$path" ]; then
      printf 'ignored path would be replaced by restore: %s\n' "$path" >&2
      rm -f "$tmp"
      return 1
    fi
    parent=$path
    while [[ "$parent" == */* ]]; do
      parent=${parent%/*}
      if [ -L "$WT/$parent" ]; then
        printf 'tracked path under a symlink at %s: %s\n' "$parent" "$path" >&2
        rm -f "$tmp"
        return 1
      fi
      if [ -e "$WT/$parent" ] && [ ! -d "$WT/$parent" ]; then
        printf 'tracked path blocked by a file at %s: %s\n' "$parent" "$path" >&2
        rm -f "$tmp"
        return 1
      fi
    done
  done < "$tmp"
  rm -f "$tmp"
}

restore_worker_diff() { # $1 = runner commit, $2 = pre-commit HEAD
  local head status
  head=$(git -C "$WT" rev-parse HEAD) || return 1
  status=$(git -C "$WT" status --porcelain --untracked-files=normal) || return 1
  if [ "$head" != "$1" ] || [ -n "$status" ]; then
    if ! check_restore_paths "$1"; then
      # Restore the staged diff even when the worktree needs manual resolution.
      git -C "$WT" reset -q --mixed "$1" && git -C "$WT" reset -q --soft "$2"
      return 1
    fi
    git -C "$WT" reset -q --hard "$1" || return 1
  fi
  git -C "$WT" reset -q --soft "$2"
}

task_loop() { # $1 = task number, $2 = models comma list, $3 = gates
  local N="$1" MODELS="$2" summary="$3"
  local base title
  base=$(count_tests HEAD)
  local plan_file="$WT/$PLAN"
  case "$PLAN" in /* | [A-Za-z]:*) plan_file="$PLAN" ;; esac
  title=$(grep -m1 -E "^#+ +Task ${N}\b" "$plan_file" 2>/dev/null | sed -E 's/^#+ +//')
  [ -z "$title" ] && title="Task ${N}"
  note "== ${title} (base tests ${base}) models=${MODELS}"
  DONE_OK=0
  local ML
  IFS=, read -ra ML <<<"$MODELS"
  local m rid safe prompt rc now head_before head_after last idx=0 commit_out runner_sha sha reason restore_error
  local gate_args=()
  for m in "${ML[@]}"; do
    idx=$((idx + 1))
    last=0; [ "$idx" -eq "${#ML[@]}" ] && last=1
    wait_health
    case "$(agm run check --batch "${BATCH:-}")" in
      *cancelled*) note "batch ${BATCH:-} cancelled"; return 1 ;;
    esac
    split_model "$m"
    safe=$(echo "$m" | tr '/:' '__')
    prompt="$(task_prompt "$title" "$summary")"
    rid=$(start_run "$M_TOOL" "$M_MODEL" "$N" "$title" "$prompt")
    if [ -z "$rid" ]; then note "agm run start failed for ${m}"; return 1; fi
    CURRENT_RUN="$rid"
    [ -n "$RETAKE_OF" ] && prompt="$(agm run prompt "$rid")"
    note "run ${rid} start: ${m}"
    head_before=$(git -C "$WT" rev-parse HEAD)
    run_worker "$M_TOOL" "$M_MODEL" "$prompt" "$LOG_DIR/task${N}-${safe}.log" "$rid"
    rc=$?
    note "run ${rid} worker exit $rc"
    head_after=$(git -C "$WT" rev-parse HEAD)
    if [ "$head_after" != "$head_before" ]; then
      note "run ${rid}: worker moved HEAD ${head_before:0:7} -> ${head_after:0:7}; stopping"
      fail_run "$rid" 1 --reason gates --detail "worker moved HEAD from ${head_before} to ${head_after}; check the branch history"
      return 1
    fi
    if [ "$rc" -ne 0 ]; then
      reason=exit
      [ "$rc" -eq 124 ] && reason=timeout
      fail_run "$rid" "$last" --reason "$reason" --exit "$rc"
      continue
    fi
    if agm run show "$rid" --json | grep -qE '"asked"[[:space:]]*:[[:space:]]*true'; then
      agm run finish "$rid" --status failed --reason question
      CURRENT_RUN=""
      note "task ${N} stopped: run ${rid} asked the user"
      return 0
    fi
    if [ -z "$(git -C "$WT" status --porcelain)" ]; then
      note "run ${rid}: no changes"
      fail_run "$rid" "$last" --reason no_changes
      continue
    fi
    note "run ${rid} gates..."
    now=$(count_tests_wt)
    if ! [[ " ${NOTEST:-} " == *" $N "* ]] && [ "$now" -le "$base" ]; then
      note "run ${rid}: gates green but tests $base -> $now (no new tests)"
      fail_run "$rid" "$last" --reason no_tests --tests "${base}:${now}"
      continue
    fi
    if ! commit_out=$(git -C "$WT" add -A 2>&1 && git -C "$WT" commit -q -m "$(commit_message "$title" "$m" "$rid")" 2>&1); then
      note "run ${rid}: git commit failed"
      fail_run "$rid" 1 --reason gates --detail "git commit failed: ${commit_out}"
      return 1
    fi
    runner_sha=$(git -C "$WT" rev-parse HEAD) || {
      fail_run "$rid" 1 --reason gates --detail "could not resolve the runner commit"
      return 1
    }
    gate_args=(gate run --worktree "$WT" --base "$head_before" --gates "$summary" --shell bash)
    [ -n "$ENTRY" ] && gate_args+=(--entry "$ENTRY")
    if ! { printf '== gates: %s\n' "$summary"; agm "${gate_args[@]}"; } \
      >"$LOG_DIR/task${N}-${safe}-gates.log" 2>&1; then
      if ! restore_error=$(restore_worker_diff "$runner_sha" "$head_before" 2>&1); then
        note "run ${rid} gates FAIL; stopping: ${restore_error}"
        fail_run "$rid" 1 --reason gates --detail "could not restore worker worktree: ${restore_error}"
        return 1
      fi
      note "run ${rid} gates FAIL"
      fail_run "$rid" "$last" --reason gates --detail "$(tail -60 "$LOG_DIR/task${N}-${safe}-gates.log")"
      continue
    fi
    sha=$(git -C "$WT" rev-parse --short "$runner_sha")
    note "run ${rid} COMMIT ${sha} tests $base -> $now"
    agm run finish "$rid" --status done --commit "$sha" --tests "${base}:${now}"
    CURRENT_RUN=""
    DONE_OK=1
    return 0
  done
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
       scripts/agm-run.sh tasks --worktree DIR --plan PATH [--batch B] [--prefix "feat(x)"] [--no-test-growth "0 14"] [--gates "CMD"] [--entry REPO/SLUG] "N:MODEL[,MODEL…]" …
       scripts/agm-run.sh retake RUN_ID [--models "MODEL[,MODEL…]"] [--note TEXT] [--gates "CMD"]

MODEL is `codex` (model gpt-6.3-astra, or AGM_RUN_CODEX_MODEL), `codex:<model>`, `copilot[:<model>]`,
or `opencode/deepseek-v4.1-flash-free` (Free only).

Default gates run all languages detected at the worktree root, in order:
  Cargo.toml: Rust (cargo fmt, clippy, test)
  pyproject.toml / setup.py / setup.cfg: Python (ruff check, ruff format,
    mypy/pyright when configured, pytest when configured, else unittest)
  package.json: Node (pnpm/yarn/npm by lockfile; verify when present, else
    lint and test, plus typecheck when present; a missing lint or test: fail closed)
  go.mod: Go (gofmt, go vet, go test)
Python uses AGM_RUN_PYTHON, otherwise python3 or python from PATH; none found: fail closed.
--gates "CMD" / GATE_CMD overrides detection; no markers fails closed and requires --gates.
Other setups (another package manager layout, another test runner) pass --gates / GATE_CMD;
a pnpm/yarn repo, mypy/pyright config and unittest are detected, not guessed.
The runner checks gate configuration before starting tasks or retakes. It commits
task changes, then runs `agm gate run` (the lint-bypass guard plus the gates).
A gate failure restores the staged worker diff and preserves untracked files. Pass
--entry REPO/SLUG (or set AGM_RUN_ENTRY) to save a lane receipt that
`agm branch set … status=ready` can require. scripts/check_guardrails.py and an
independent review are still required before merge.

Examples:
  scripts/agm-run.sh one --tool codex --model gpt-6.3-astra --worktree . --title "Task 1: x" --task 1 --batch b1 --prompt-file p.txt
  scripts/agm-run.sh tasks --worktree . --plan docs/plans/2026-12-01-agm-runs-messages.md --batch 20261201-1015-agm-runs-messages "1:codex" "2:codex:gpt-6.3-astra,opencode/deepseek-v4.1-flash-free"
  scripts/agm-run.sh retake 41 --models "codex,opencode/deepseek-v4.1-flash-free" --note "remove it"

Copilot reviews: the --allow-tool list must allow the shell so the worker can run `agm send`.
EOF
}

# One worker, finished by its exit code. Used by `one` and by retakes of runs without a plan task.
one_attempt() { # $1 = tool, $2 = model, $3 = title, $4 = task, $5 = prompt
  local rid prompt="$5" rc reason
  rid=$(start_run "$1" "$2" "$4" "$3" "$prompt")
  if [ -z "$rid" ]; then note "agm run start failed"; return 1; fi
  CURRENT_RUN="$rid"
  [ -n "$RETAKE_OF" ] && prompt="$(agm run prompt "$rid")"
  note "run ${rid} start (one: ${3:-task ${4}})"
  run_worker "$1" "$2" "$prompt" "$LOG_DIR/one-${rid}.log" "$rid"
  rc=$?
  if [ "$rc" -eq 0 ]; then
    agm run finish "$rid" --status done --commit "$(git -C "$WT" rev-parse --short HEAD 2>/dev/null)"
    CURRENT_RUN=""
    note "run ${rid} done"
    return 0
  fi
  reason=exit
  [ "$rc" -eq 124 ] && reason=timeout
  agm run finish "$rid" --status failed --reason "$reason" --exit "$rc"
  CURRENT_RUN=""
  note "run ${rid} failed (${reason})"
  return 1
}

cmd_one() {
  local tool="" model="" title="" task="" prompt="" prompt_file=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --tool) tool="$2"; shift 2 ;;
      --model) model="$2"; shift 2 ;;
      --worktree) WT="$2"; shift 2 ;;
      --title) title="$2"; shift 2 ;;
      --task) task="$2"; shift 2 ;;
      --plan) PLAN="$2"; shift 2 ;;
      --batch) BATCH="$2"; shift 2 ;;
      --prompt) prompt="$2"; shift 2 ;;
      --prompt-file) prompt_file="$2"; shift 2 ;;
      --) shift; TOOL_ARGS=("$@"); break ;;
      *) echo "scripts/agm-run.sh one: unknown argument $1" >&2; exit 2 ;;
    esac
  done
  if [ -n "$prompt_file" ]; then prompt="$(cat "$prompt_file")"; fi
  if [ -z "$prompt" ] || [ -z "$tool" ] || [ -z "$WT" ]; then
    echo "scripts/agm-run.sh one: --tool, --worktree and one of --prompt/--prompt-file are required" >&2
    exit 2
  fi
  if [ "$tool" = codex ] && [ -z "$model" ]; then model="$CODEX_MODEL"; fi
  if [ "$tool" = opencode ] && [ -z "$model" ]; then
    echo "scripts/agm-run.sh one: --model is required for opencode" >&2
    exit 2
  fi
  one_attempt "$tool" "$model" "$title" "$task" "${prompt}$(prompt_tail)" || exit 1
}

cmd_tasks() {
  local specs=() spec summary
  while [ $# -gt 0 ]; do
    case "$1" in
      --worktree) WT="$2"; shift 2 ;;
      --plan) PLAN="$2"; shift 2 ;;
      --batch) BATCH="$2"; shift 2 ;;
      --prefix) PREFIX="$2"; shift 2 ;;
      --no-test-growth) NOTEST="$2"; shift 2 ;;
      --gates) GATE_CMD="$2"; shift 2 ;;
      --entry) ENTRY="$2"; shift 2 ;;
      *) specs+=("$1"); shift ;;
    esac
  done
  summary=$(gate_summary) || exit 1
  BATCH="${BATCH:-$(date +%Y%m%d-%H%M%S)-$(basename "$PLAN" .md)}"
  PREFIX="${PREFIX:-feat($(basename "$PLAN" .md))}"
  for spec in ${specs[@]+"${specs[@]}"}; do
    task_loop "${spec%%:*}" "${spec#*:}" "$summary" || exit 1
  done
  if [ "$DONE_OK" -eq 1 ]; then note "ALL DONE"; fi
}

# Top-level string field of `agm run show --json` (pretty-printed, run fields first), JSON-unescaped.
json_field() { # $1 = json, $2 = field
  printf '%s\n' "$1" | sed -n "s/^  \"$2\": *\"\\(.*\\)\",\\{0,1\\}\$/\\1/p" | head -n1 \
    | sed -e 's/\\"/"/g' -e 's/\\\\/\\/g'
}

cmd_retake() {
  local old="${1:-}"
  if [ -z "$old" ]; then usage; exit 2; fi
  shift
  local models=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --models) models="$2"; shift 2 ;;
      --note) RETAKE_NOTE="$2"; shift 2 ;;
      --gates) GATE_CMD="$2"; shift 2 ;;
      *) echo "scripts/agm-run.sh retake: unknown argument $1" >&2; exit 2 ;;
    esac
  done
  local old_json tool model task title summary
  old_json=$(agm run show "$old" --json) || exit 1
  tool=$(json_field "$old_json" tool)
  model=$(json_field "$old_json" model)
  task=$(json_field "$old_json" task)
  title=$(json_field "$old_json" title)
  WT=$(json_field "$old_json" worktree)
  PLAN=$(json_field "$old_json" plan)
  BATCH=$(json_field "$old_json" batch)
  RETAKE_OF="$old"
  if [ -z "$models" ]; then
    case "$tool" in
      codex) models="codex:${model:-$CODEX_MODEL}" ;;
      copilot) models="copilot${model:+:$model}" ;;
      *) models="$model" ;;
    esac
  fi
  if [ -z "$models" ]; then
    echo "scripts/agm-run.sh retake: run:${old} has no model; pass --models" >&2
    exit 2
  fi
  if [ -n "$PLAN" ] && [ -n "$task" ]; then
    summary=$(gate_summary) || exit 1
    PREFIX="feat($(basename "$PLAN" .md))"
    task_loop "$task" "$models" "$summary" || exit 1
    return 0
  fi
  local ML m
  IFS=, read -ra ML <<<"$models"
  for m in "${ML[@]}"; do
    split_model "$m"
    one_attempt "$M_TOOL" "$M_MODEL" "$title" "$task" "" && return 0
  done
  exit 1
}

cmd="${1:-}"
case "$cmd" in
  one) shift; cmd_one "$@" ;;
  tasks) shift; cmd_tasks "$@" ;;
  retake) shift; cmd_retake "$@" ;;
  -h | --help | help) usage ;;
  *) usage; exit 2 ;;
esac
