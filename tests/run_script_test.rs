use std::fs;

#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Output};

fn repo_root() -> &'static std::path::Path {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn script_text() -> String {
    fs::read_to_string(repo_root().join("scripts/agm-run.sh"))
        .expect("scripts/agm-run.sh must exist")
}

#[test]
fn script_has_required_calls() {
    let s = script_text();
    for needle in [
        "agm run start",
        "opencode/deepseek-v4.1-flash-free",
        "agm run finish",
        "agm run check",
        "--stop",
        "trap",
        "AGM_RUN_ID=",
        "timeout",
        "</dev/null",
        "cargo fmt --check",
        "cargo clippy --all-targets -- -D warnings",
        "cargo test --offline --no-fail-fast",
        "retake",
        "--retake-of",
        "--reason no_tests",
        "agm send parent --type REPORT",
        "agm send user --type QUESTION",
    ] {
        assert!(
            s.contains(needle),
            "scripts/agm-run.sh must contain {needle}"
        );
    }
    assert!(
        !s.contains("export AGM_RUN_ID"),
        "the runner must not export AGM_RUN_ID to itself"
    );
    assert!(
        !s.contains('\r'),
        "scripts/agm-run.sh must use LF line endings"
    );
    assert!(
        s.ends_with('\n'),
        "scripts/agm-run.sh must end with a newline"
    );
}

#[test]
fn usage_documents_gate_limits() {
    let s = script_text();
    for needle in [
        "fail closed",
        "pnpm/yarn",
        "mypy/pyright",
        "unittest",
        "check_guardrails.py",
    ] {
        assert!(
            s.contains(needle),
            "usage must document gate limits: missing {needle}"
        );
    }
}

#[cfg(unix)]
#[test]
fn script_parses() {
    let ok = Command::new("bash")
        .args(["-n", "scripts/agm-run.sh"])
        .current_dir(repo_root())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(ok, "bash -n scripts/agm-run.sh must exit 0");
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be on PATH")
}

/// Config written after `new_repo_with_markers` must be committed, or the lane's
/// commit would carry a protected-config change that the lint-bypass guard rejects.
#[cfg(unix)]
fn commit_all(repo: &Path, message: &str) {
    assert!(git(repo, &["add", "-A"]).status.success(), "git add -A");
    assert!(
        git(repo, &["commit", "-q", "-m", message]).status.success(),
        "git commit {message}"
    );
}

#[cfg(unix)]
fn agm_env(c: &mut Command, cwd: &Path) {
    c.env("AGM_HOME", cwd.join("home"))
        .env("AGM_CODEX_DIR", cwd.join("codex"))
        .env("AGM_CLAUDE_DIR", cwd.join("claude"))
        .env("AGM_OPENCODE_DB", cwd.join("opencode.db"))
        .env("AGM_AGY_DIR", cwd.join("agy"))
        .env("AGM_HC_BIN", cwd.join("khong-co-hc"))
        .env_remove("HC_TERMINAL_ID")
        .env_remove("AGM_RUN_ID");
}

/// Runs the script with the stub at `<cwd>/stub.sh` in place of every tool.
#[cfg(unix)]
fn run_script(args: &[&str], cwd: &Path) -> Output {
    run_script_env(args, cwd, &[])
}

#[cfg(unix)]
fn run_script_env(args: &[&str], cwd: &Path, env: &[(&str, &str)]) -> Output {
    let mut c = Command::new("bash");
    c.arg(repo_root().join("scripts/agm-run.sh")).args(args);
    agm_env(&mut c, cwd);
    c.env("AGM_BIN", env!("CARGO_BIN_EXE_agm"))
        .env("AGM_RUN_TOOL_OVERRIDE", cwd.join("stub.sh"))
        .env("AGM_RUN_LOG_DIR", cwd.join("logs"))
        .env("AGM_RUN_SKIP_HEALTH", "1")
        .env_remove("GATE_CMD")
        .env_remove("AGM_RUN_PYTHON");
    if cwd.join("bin").is_dir() {
        c.env(
            "PATH",
            format!(
                "{}:{}",
                cwd.join("bin").display(),
                std::env::var("PATH").unwrap()
            ),
        )
        .env("TMP", cwd);
    }
    c.envs(env.iter().copied());
    c.current_dir(cwd)
        .output()
        .expect("spawn scripts/agm-run.sh")
}

#[cfg(unix)]
fn run_agm(cwd: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agm"));
    c.args(args);
    agm_env(&mut c, cwd);
    c.current_dir(cwd).output().unwrap()
}

#[cfg(unix)]
fn agm_json(cwd: &Path, args: &[&str]) -> serde_json::Value {
    let out = run_agm(cwd, args);
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "agm {args:?} --json: {e}; stdout {} stderr {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[cfg(unix)]
fn runs(cwd: &Path) -> Vec<serde_json::Value> {
    agm_json(cwd, &["run", "ls", "--json"])
        .as_array()
        .unwrap()
        .clone()
}

#[cfg(unix)]
fn assert_detected_ok(out: &Output, tmp: &Path) {
    assert!(
        out.status.success(),
        "stdout: {} stderr: {} runs: {:?}",
        String::from_utf8_lossy(&out.stdout),
        stderr(out),
        runs(tmp)
    );
}

/// A PATH with the shell and git, but no python interpreter.
#[cfg(unix)]
fn minimal_bin_dir(dir: &Path) -> PathBuf {
    use std::os::unix::fs::symlink;
    let bin = dir.join("nopy-bin");
    fs::create_dir_all(&bin).unwrap();
    let parent: Vec<PathBuf> = std::env::split_paths(&std::env::var("PATH").unwrap()).collect();
    for name in [
        "bash", "cat", "date", "git", "grep", "head", "mkdir", "sed", "seq", "tail", "tee",
        "timeout", "tr", "wc",
    ] {
        let src = parent
            .iter()
            .map(|p| p.join(name))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("{name} must be on PATH"));
        symlink(src, bin.join(name)).unwrap();
    }
    bin
}

/// Worker stub: runs in the worktree with the prompt as `$1`.
#[cfg(unix)]
fn write_stub(dir: &Path, body: &str) {
    let stub = dir.join("stub.sh");
    fs::write(&stub, format!("#!/usr/bin/env bash\n{body}\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
const ADD_TEST: &str = "printf '#[test] fn t() {}\\n' >> src/a.rs";

#[cfg(unix)]
fn new_repo(tmp: &Path) -> PathBuf {
    new_repo_with_markers(tmp, &["Cargo.toml"])
}

#[cfg(unix)]
fn new_repo_with_markers(tmp: &Path, markers: &[&str]) -> PathBuf {
    let repo = tmp.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "").unwrap();
    for marker in markers {
        let path = repo.join(marker);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "t@example.com"],
        &["config", "user.name", "t"],
        &["add", "-A"],
        &["commit", "-q", "-m", "init"],
    ] {
        assert!(git(&repo, args).status.success(), "git {args:?}");
    }
    fs::write(tmp.join("plan.md"), "### Task 1: Add a test\n").unwrap();
    repo
}

#[cfg(unix)]
fn tasks_with_gates(tmp: &Path, repo: &Path, gates: &str, models: &str) -> Output {
    run_script(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "--batch",
            "b1",
            "--gates",
            gates,
            models,
        ],
        tmp,
    )
}

#[cfg(unix)]
fn tasks(tmp: &Path, repo: &Path, models: &str) -> Output {
    tasks_with_gates(tmp, repo, "true", models)
}

#[cfg(unix)]
fn tasks_detected(tmp: &Path, repo: &Path, env: &[(&str, &str)]) -> Output {
    run_script_env(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "--batch",
            "b1",
            "1:stub/model",
        ],
        tmp,
        env,
    )
}

#[cfg(unix)]
fn node_available() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(unix)]
fn write_gate_stub(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, format!("#!/usr/bin/env bash\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn gate_stubs(tmp: &Path) {
    let bin = tmp.join("bin");
    fs::create_dir(&bin).unwrap();
    for name in [
        "ruff", "python3", "python", "npm", "pnpm", "yarn", "mypy", "pyright", "go", "gofmt",
        "cargo",
    ] {
        write_gate_stub(
            &bin,
            name,
            &format!(
                "echo \"{name}${{*:+ $*}}\" >> \"$TMP/gate-calls\"\nexit \"${{STUB_{}_EXIT:-0}}\"",
                name.to_uppercase()
            ),
        );
    }
    // gofmt -l lists unformatted files but exits 0; emulate that when it "fails".
    write_gate_stub(
        &bin,
        "gofmt",
        "echo \"gofmt $*\" >> \"$TMP/gate-calls\"\n\
         if [ \"${STUB_GOFMT_EXIT:-0}\" -ne 0 ]; then echo a.go; fi\n\
         exit \"${STUB_GOFMT_EXIT:-0}\"",
    );
    // node -e must really read package.json; fall back to NODE_STUB_SCRIPTS when node is absent.
    if !node_available() {
        write_gate_stub(
            &bin,
            "node",
            "printf 'node %s\\n' \"$*\" >> \"$TMP/node-calls\"\n\
             name=\"${@: -1}\"\n\
             case \" ${NODE_STUB_SCRIPTS:-} \" in *\" $name \"*) exit 0 ;; *) exit 1 ;; esac",
        );
    }
}

#[cfg(unix)]
fn package_json(scripts: &[&str]) -> String {
    let body = scripts
        .iter()
        .map(|s| format!("\"{s}\":\"true\""))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"scripts\":{{{body}}}}}")
}

#[cfg(unix)]
#[test]
fn python_repo_runs_ruff_and_pytest() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "conftest.py"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert!(
        out.status.success(),
        "stdout: {}; stderr: {}; runs: {:?}",
        String::from_utf8_lossy(&out.stdout),
        stderr(&out),
        runs(tmp)
    );
    assert_eq!(commits(&repo), "2");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
    let runs = runs(tmp);
    assert_eq!(runs[0]["tests_before"], 0);
    assert_eq!(runs[0]["tests_after"], 1);
}

#[cfg(unix)]
#[test]
fn relative_worktree_detects_gates() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "conftest.py"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > test_a.py");
    let out = tasks_detected(tmp, Path::new("repo"), &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn node_repo_runs_lint_typecheck_and_test() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    fs::create_dir_all(tmp.join("repo/tests")).unwrap();
    fs::write(
        tmp.join("repo/tests/old.spec.ts"),
        "  it('a', () => {});\ntest('b', () => {});\nit.only('c', () => {});\n",
    )
    .unwrap();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(
        repo.join("package.json"),
        package_json(&["lint", "typecheck", "test"]),
    )
    .unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint typecheck test")]);
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "3");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "npm run lint\nnpm run typecheck\nnpm test\n"
    );
    let runs = runs(tmp);
    assert_eq!(runs[0]["tests_before"], 2);
    assert_eq!(runs[0]["tests_after"], 3);
}

#[cfg(unix)]
#[test]
fn node_only_test_does_not_count_as_growth() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["lint", "test"])).unwrap();
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it.only('a', () => {});\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint test")]);
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1");
    assert_eq!(runs(tmp)[0]["reason"], "no_tests");
}

#[cfg(unix)]
#[test]
fn pnpm_lockfile_uses_pnpm() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json", "pnpm-lock.yaml"]);
    fs::write(repo.join("package.json"), package_json(&["lint", "test"])).unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint test")]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "pnpm run lint\npnpm test\n"
    );
}

#[cfg(unix)]
#[test]
fn yarn_lockfile_uses_yarn() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json", "yarn.lock"]);
    fs::write(repo.join("package.json"), package_json(&["lint", "test"])).unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint test")]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "yarn run lint\nyarn test\n"
    );
}

#[cfg(unix)]
#[test]
fn no_lockfile_uses_npm() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["lint", "test"])).unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint test")]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "npm run lint\nnpm test\n"
    );
}

#[cfg(unix)]
#[test]
fn verify_script_runs_only_verify() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(
        repo.join("package.json"),
        package_json(&["verify", "lint", "typecheck", "test"]),
    )
    .unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(
        tmp,
        &repo,
        &[("NODE_STUB_SCRIPTS", "verify lint typecheck test")],
    );
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "npm run verify\n"
    );
}

#[cfg(unix)]
#[test]
fn missing_lint_script_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["test"])).unwrap();
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "test")]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(commits(&repo), "1");
    let error = stderr(&out);
    assert!(
        error.contains("package.json has no \"lint\" script; add it or pass --gates \"CMD\""),
        "stderr: {error}"
    );
    assert!(runs(tmp).is_empty());
    assert!(!repo.join("a.test.js").exists());
    assert!(!tmp.join("gate-calls").exists());
}

#[cfg(unix)]
#[test]
fn failing_gate_summary_starts_no_run() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["lint"])).unwrap();
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint")]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(commits(&repo), "1");
    let error = stderr(&out);
    assert!(
        error.contains("package.json has no \"test\" script; add it or pass --gates \"CMD\""),
        "stderr: {error}"
    );
    assert!(runs(tmp).is_empty());
    assert!(!repo.join("a.test.js").exists());
    assert!(!tmp.join("gate-calls").exists());
}

#[cfg(unix)]
#[test]
fn tasks_reuses_prechecked_gate_summary_across_models() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["verify"])).unwrap();
    commit_all(&repo, "add verify script");
    gate_stubs(tmp);
    write_gate_stub(
        &tmp.join("bin"),
        "node",
        "echo \"${@: -1}\" >> \"$TMP/node-probes\"\n[ \"${@: -1}\" = verify ]",
    );
    write_stub(tmp, "echo 'test(\"a\", () => {})' > a.test.js");
    let out = run_script_env(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "1:stub/a,stub/b",
        ],
        tmp,
        &[("STUB_NPM_EXIT", "1")],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp).len(), 2);
    assert_eq!(
        fs::read_to_string(tmp.join("node-probes")).unwrap(),
        "verify\n"
    );
}

#[cfg(unix)]
#[test]
fn typecheck_runs_only_when_present() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(
        repo.join("package.json"),
        package_json(&["lint", "typecheck", "test"]),
    )
    .unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(tmp, "printf \"it('a', () => {});\\\\n\" > a.test.js");
    let out = tasks_detected(tmp, &repo, &[("NODE_STUB_SCRIPTS", "lint typecheck test")]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "npm run lint\nnpm run typecheck\nnpm test\n"
    );
}

#[cfg(unix)]
#[test]
fn mypy_runs_when_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "conftest.py"]);
    fs::write(repo.join("pyproject.toml"), "[tool.mypy]\n").unwrap();
    commit_all(&repo, "pyproject.toml");
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m mypy .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn mypy_skipped_without_config() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "conftest.py"]);
    fs::write(repo.join("pyproject.toml"), "[project]\nname = 'x'\n").unwrap();
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn mypy_not_selected_by_comment() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "conftest.py"]);
    fs::write(
        repo.join("pyproject.toml"),
        "[project]\nname = 'x'\n# [tool.mypy]\n",
    )
    .unwrap();
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    let calls = fs::read_to_string(tmp.join("gate-calls")).unwrap();
    assert!(!calls.contains("mypy"), "gate-calls: {calls}");
    assert_eq!(
        calls,
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn mypy_ini_selects_mypy() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "mypy.ini", "tests/.gitkeep"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m mypy .\npython3 -m unittest discover -s tests\n"
    );
}

#[cfg(unix)]
#[test]
fn dot_mypy_ini_selects_mypy() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", ".mypy.ini", "tests/.gitkeep"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m mypy .\npython3 -m unittest discover -s tests\n"
    );
}

#[cfg(unix)]
#[test]
fn pyright_in_pyproject_runs_pyright() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "tests/.gitkeep"]);
    fs::write(repo.join("pyproject.toml"), "[tool.pyright]\n").unwrap();
    commit_all(&repo, "pyproject.toml");
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npyright\npython3 -m unittest discover -s tests\n"
    );
}

#[cfg(unix)]
#[test]
fn pytest_ini_selects_pytest() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "pytest.ini"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn unittest_without_tests_dir_uses_discover() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\\\n' > test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m unittest discover\n"
    );
}

#[cfg(unix)]
#[test]
fn python_missing_interpreter_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    let bin = minimal_bin_dir(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[("PATH", bin.to_str().unwrap())]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(commits(&repo), "1");
    let error = stderr(&out);
    assert!(
        error.contains("no python interpreter found; set AGM_RUN_PYTHON or pass --gates \"CMD\""),
        "stderr: {error}"
    );
    assert!(runs(tmp).is_empty());
}

#[cfg(unix)]
#[test]
fn python_interpreter_path_with_space() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "tests/.gitkeep"]);
    gate_stubs(tmp);
    let dir = tmp.join("my py");
    fs::create_dir_all(&dir).unwrap();
    write_gate_stub(&dir, "python", "echo \"python $*\" >> \"$TMP/gate-calls\"");
    let py = dir.join("python");
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[("AGM_RUN_PYTHON", py.to_str().unwrap())]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython -m unittest discover -s tests\n"
    );
}

#[cfg(unix)]
#[test]
fn pyright_runs_when_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(
        tmp,
        &["pyproject.toml", "pyrightconfig.json", "conftest.py"],
    );
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npyright\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn unittest_used_without_pytest_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "tests/.gitkeep"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m unittest discover -s tests\n"
    );
}

#[cfg(unix)]
#[test]
fn pytest_used_with_conftest() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "tests/conftest.py"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'def test_a(): pass\\n' > tests/test_a.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
}

#[cfg(unix)]
#[test]
fn gate_summary_lists_failing_gofmt_check() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["go.mod"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "printf '%s\\n' \"$1\" > \"$TMP/prompt\"\n\
         printf 'func TestA(t *testing.T) {}\\n' > a_test.go",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    let prompt = fs::read_to_string(tmp.join("prompt")).unwrap();
    assert!(
        prompt.contains("test -z \"$(gofmt -l .)\""),
        "prompt: {prompt}"
    );
}

#[cfg(unix)]
#[test]
fn task_prompt_lists_detected_gates_without_rust() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "printf '%s\\n' \"$1\" > \"$TMP/prompt\"\n\
         mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    let prompt = fs::read_to_string(tmp.join("prompt")).unwrap();
    assert!(prompt.contains("ruff check"), "{prompt}");
    assert!(!prompt.contains("cargo"), "{prompt}");
    assert!(!prompt.contains("Rust"), "{prompt}");
}

#[cfg(unix)]
#[test]
fn task_prompt_keeps_cargo_gates_for_rust_repo() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "printf '%s\\n' \"$1\" > \"$TMP/prompt\"\n\
         printf '#[test] fn t() {}\\n' >> src/a.rs",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    let prompt = fs::read_to_string(tmp.join("prompt")).unwrap();
    assert!(
        prompt.contains("cargo clippy --all-targets -- -D warnings"),
        "{prompt}"
    );
}

#[cfg(unix)]
#[test]
fn go_repo_runs_fmt_vet_and_test() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    fs::create_dir_all(tmp.join("repo/tests")).unwrap();
    fs::write(
        tmp.join("repo/tests/old_test.go"),
        "func TestOld(t *testing.T) {}\n",
    )
    .unwrap();
    fs::write(
        tmp.join("repo/tests/not_a_test.go.txt"),
        "func TestNotGo(t *testing.T) {}\n",
    )
    .unwrap();
    let repo = new_repo_with_markers(tmp, &["go.mod"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'func TestA(t *testing.T) {}\\n' > a_test.go");
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "gofmt -l .\ngo vet ./...\ngo test ./...\n"
    );
    let runs = runs(tmp);
    assert_eq!(runs[0]["tests_before"], 1);
    assert_eq!(runs[0]["tests_after"], 2);
}

#[cfg(unix)]
#[test]
fn failing_gofmt_blocks_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["go.mod"]);
    gate_stubs(tmp);
    write_stub(tmp, "printf 'func TestA(t *testing.T) {}\\n' > a_test.go");
    let out = tasks_detected(tmp, &repo, &[("STUB_GOFMT_EXIT", "1")]);
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1");
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "gofmt -l .\n"
    );
}

#[cfg(unix)]
#[test]
fn repo_without_markers_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &[]);
    gate_stubs(tmp);
    write_stub(tmp, ADD_TEST);
    let out = tasks_detected(tmp, &repo, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(commits(&repo), "1");
    assert!(runs(tmp).is_empty());
    assert_eq!(
        stderr(&out).trim_end(),
        "no gates detected (no Cargo.toml, pyproject.toml, setup.py, setup.cfg, package.json or go.mod); pass --gates \"CMD\""
    );
    assert!(!tmp.join("gate-calls").exists());
}

#[cfg(unix)]
#[test]
fn failing_language_gate_blocks_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml", "package.json"]);
    fs::write(repo.join("package.json"), package_json(&["lint", "test"])).unwrap();
    commit_all(&repo, "package.json");
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = tasks_detected(
        tmp,
        &repo,
        &[("STUB_RUFF_EXIT", "1"), ("NODE_STUB_SCRIPTS", "lint test")],
    );
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "2");
    let runs = runs(tmp);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["reason"], "gates");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "ruff check .\n"
    );
}

#[cfg(unix)]
#[test]
fn explicit_gates_override_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py",
    );
    let out = run_script_env(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "--gates",
            "true",
            "1:stub/model",
        ],
        tmp,
        &[("STUB_RUFF_EXIT", "1")],
    );
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");
    assert_eq!(runs(tmp)[0]["status"], "done");
    assert!(!tmp.join("gate-calls").exists());
}

#[cfg(unix)]
#[test]
fn python_change_without_new_test_finishes_no_tests() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    gate_stubs(tmp);
    write_stub(tmp, "echo 'value = 1' > app.py");
    let out = tasks_detected(tmp, &repo, &[]);
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1");
    let runs = runs(tmp);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["reason"], "no_tests");
}

#[cfg(unix)]
#[test]
fn mixed_repo_runs_both_and_counts_both() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    fs::create_dir_all(tmp.join("repo/tests")).unwrap();
    fs::write(tmp.join("repo/tests/old.rs"), "#[test] fn old() {}\n").unwrap();
    fs::write(tmp.join("repo/tests/test_old.py"), "def test_old(): pass\n").unwrap();
    fs::write(tmp.join("repo/.gitignore"), "target/\nnode_modules/\n").unwrap();
    let repo = new_repo_with_markers(tmp, &["Cargo.toml", "pyproject.toml", "conftest.py"]);
    gate_stubs(tmp);
    write_stub(
        tmp,
        "printf '    async def test_a(): pass\\n' > tests/test_a.py\n\
         mkdir -p target node_modules\n\
         printf '#[test] fn ignored() {}\\n' > target/ignored.rs\n\
         printf 'def test_ignored(): pass\\n' > node_modules/ignored.py",
    );
    let out = tasks_detected(tmp, &repo, &[]);
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");
    assert_eq!(
        fs::read_to_string(tmp.join("gate-calls")).unwrap(),
        "cargo fmt --check\ncargo clippy --all-targets -- -D warnings\ncargo test --offline --no-fail-fast\n\
         ruff check .\nruff format --check .\npython3 -m pytest -q\n"
    );
    let runs = runs(tmp);
    assert_eq!(runs[0]["tests_before"], 2);
    assert_eq!(runs[0]["tests_after"], 3);
    let log = fs::read_to_string(tmp.join("logs/task1-stub_model-gates.log")).unwrap();
    assert!(log.contains("cargo fmt --check"), "{log}");
    assert!(log.contains("ruff check ."), "{log}");
}

#[cfg(unix)]
#[test]
fn python_markers_and_interpreter_override() {
    for marker in ["setup.py", "setup.cfg"] {
        let tmp = tempfile::tempdir().unwrap();
        let tmp = tmp.path();
        let repo = new_repo_with_markers(tmp, &[marker]);
        gate_stubs(tmp);
        write_stub(tmp, "printf 'def test_a(): pass\\n' > test_a.py");
        let out = tasks_detected(tmp, &repo, &[("AGM_RUN_PYTHON", "python")]);
        assert!(
            out.status.success(),
            "{marker}: stdout: {} stderr: {} runs: {:?}",
            String::from_utf8_lossy(&out.stdout),
            stderr(&out),
            runs(tmp)
        );
        assert_eq!(
            fs::read_to_string(tmp.join("gate-calls")).unwrap(),
            "ruff check .\nruff format --check .\npython -m unittest discover\n"
        );
    }
}

#[cfg(unix)]
fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[cfg(unix)]
fn commits(repo: &Path) -> String {
    String::from_utf8_lossy(&git(repo, &["rev-list", "--count", "HEAD"]).stdout)
        .trim()
        .to_owned()
}

#[cfg(unix)]
fn blocked_items(tmp: &Path) -> usize {
    agm_json(tmp, &["inbox", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "BLOCKED")
        .count()
}

#[cfg(unix)]
#[test]
fn tasks_done_path() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(
        tmp,
        &format!("{ADD_TEST}\n\"$AGM_BIN\" send parent --type REPORT \"added t\""),
    );
    let out = tasks(tmp, &repo, "1:stub/model");
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");

    let runs = runs(tmp);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "done");
    assert_eq!(runs[0]["tool"], "opencode");
    assert_eq!(runs[0]["model"], "stub/model");
    assert_eq!(runs[0]["tests_before"], 0);
    assert_eq!(runs[0]["tests_after"], 1);

    let v = agm_json(tmp, &["run", "show", "1", "--json"]);
    assert!(
        v["prompt"]
            .as_str()
            .unwrap()
            .contains("agm send parent --type REPORT"),
        "the worker prompt must tell it how to report"
    );
    let kinds: Vec<_> = v["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, ["ASSIGN", "REPORT", "REPORT"]);
}

#[cfg(unix)]
#[test]
fn tasks_stop_path() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(tmp, "exit 0");
    let out = tasks(tmp, &repo, "1:stub/model,stub/model");
    assert!(!out.status.success());

    let runs = runs(tmp);
    assert_eq!(runs.len(), 2);
    for run in &runs {
        assert_eq!(run["status"], "failed");
        assert_eq!(run["reason"], "no_changes");
    }
    assert_eq!(blocked_items(tmp), 1, "only the last model's failure stops");
}

#[cfg(unix)]
#[test]
fn tasks_without_new_tests_finish_as_no_tests() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(tmp, "echo 'fn x() {}' >> src/a.rs");
    let out = tasks(tmp, &repo, "1:stub/a,stub/b");
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1");

    let runs = runs(tmp);
    assert_eq!(runs.len(), 2, "every attempt is recorded");
    for run in &runs {
        assert_eq!(run["status"], "failed", "no run is left running");
        assert_eq!(run["reason"], "no_tests");
    }
    assert_eq!(blocked_items(tmp), 1);
}

#[cfg(unix)]
#[test]
fn rejected_commit_is_not_recorded_as_done() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    let hook = repo.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\necho hook says no >&2\nexit 1\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    write_stub(tmp, ADD_TEST);
    let out = tasks(tmp, &repo, "1:stub/a,stub/b");
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1");

    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "a failed commit stops the task");
    assert_eq!(runs[0]["status"], "failed");
    assert!(runs[0]["commit_sha"].is_null());
    let v = agm_json(tmp, &["run", "show", "1", "--json"]);
    assert!(v["detail"].as_str().unwrap().contains("git commit failed"));
}

#[cfg(unix)]
fn head_sha(repo: &Path) -> String {
    String::from_utf8_lossy(&git(repo, &["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_owned()
}

#[cfg(unix)]
#[test]
fn gate_failure_after_commit_restores_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    // The gate must observe the runner's commit (count 2), then fail so the script undoes it.
    let out = tasks_with_gates(
        tmp,
        &repo,
        "git rev-list --count HEAD | grep -qx 2 && echo gate-saw-commit && false",
        "1:stub/a,stub/b",
    );
    assert!(!out.status.success());
    let log = fs::read_to_string(tmp.join("logs/task1-stub_a-gates.log")).unwrap();
    assert!(
        log.contains("gate-saw-commit"),
        "the gate must run after the commit: {log}"
    );
    assert_eq!(commits(&repo), "1", "the runner commit is undone");
    assert_eq!(head_sha(&repo), before);
    let status_log = fs::read_to_string(tmp.join("logs/STATUS.txt")).unwrap();
    assert!(!status_log.contains(" COMMIT "), "{status_log}");
    let runs = runs(tmp);
    assert_eq!(runs.len(), 2, "the next model is tried");
    for run in &runs {
        assert_eq!(run["status"], "failed");
        assert_eq!(run["reason"], "gates");
    }
    let status =
        String::from_utf8_lossy(&git(&repo, &["status", "--porcelain"]).stdout).into_owned();
    assert!(
        status.contains("src/a.rs"),
        "the worker diff is kept: {status:?}"
    );
}

#[cfg(unix)]
#[test]
fn gate_that_commits_and_dirties_tree_restores_worker_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::write(repo.join("tracked.txt"), "base\n").unwrap();
    commit_all(&repo, "add tracked file");
    let before = head_sha(&repo);
    write_stub(
        tmp,
        &format!(
            "{ADD_TEST}\necho worker >> tracked.txt\ngit add -A && git diff --cached > ../worker.diff"
        ),
    );
    let out = tasks_with_gates(
        tmp,
        &repo,
        "echo x >> tracked.txt; git commit -qam gate; echo y >> tracked.txt; exit 1",
        "1:stub/model",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["diff", "--cached"]).stdout,
        fs::read(tmp.join("worker.diff")).unwrap()
    );
    assert!(git(&repo, &["diff", "--exit-code"]).status.success());
}

#[cfg(unix)]
#[test]
fn gate_failure_without_gate_changes_keeps_soft_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    let out = tasks_with_gates(tmp, &repo, "false", "1:stub/model");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["show", ":src/a.rs"]).stdout,
        b"#[test] fn t() {}\n"
    );
    assert!(git(&repo, &["diff", "--exit-code"]).status.success());
}

#[cfg(unix)]
#[test]
fn gate_restore_stops_before_overwriting_untracked_file() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    let out = tasks_with_gates(
        tmp,
        &repo,
        "git rm -q -f src/a.rs; mkdir -p src/a.rs; echo keep > src/a.rs/untracked.txt; exit 1",
        "1:stub/a,stub/b",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["show", ":src/a.rs"]).stdout,
        b"#[test] fn t() {}\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("src/a.rs/untracked.txt")).unwrap(),
        "keep\n"
    );
    let runs = runs(tmp);
    assert_eq!(
        runs.len(),
        1,
        "the next model must wait for the conflict to be resolved"
    );
    assert!(runs[0]["detail"].as_str().unwrap().contains("untracked"));
}

#[cfg(unix)]
#[test]
fn gate_restore_keeps_files_created_by_the_failing_gate() {
    for stage in [
        "git add gate-output.txt; ",
        "git add -N gate-output.txt; ",
        "",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let tmp = tmp.path();
        let repo = new_repo(tmp);
        let before = head_sha(&repo);
        write_stub(tmp, ADD_TEST);
        let out = tasks_with_gates(
            tmp,
            &repo,
            &format!("echo keep > gate-output.txt; {stage}exit 1"),
            "1:stub/a,stub/b",
        );
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(head_sha(&repo), before);
        assert_eq!(
            fs::read_to_string(repo.join("gate-output.txt"))
                .unwrap_or_else(|err| panic!("gate output lost after {stage:?}: {err}")),
            "keep\n"
        );
        assert_eq!(
            git(&repo, &["diff", "--cached", "--name-only"]).stdout,
            b"src/a.rs\n"
        );
        assert_eq!(
            git(&repo, &["show", ":src/a.rs"]).stdout,
            b"#[test] fn t() {}\n"
        );
        assert_eq!(runs(tmp).len(), 1, "a restore conflict stops the fallback");
    }
}

#[cfg(unix)]
#[test]
fn gitignored_build_dir_does_not_block_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    commit_all(&repo, "ignore target");
    let before = head_sha(&repo);
    fs::create_dir_all(repo.join("target")).unwrap();
    fs::write(repo.join("target/keep.txt"), "keep\n").unwrap();
    write_stub(
        tmp,
        &format!("{ADD_TEST}\ngit add -A && git diff --cached > ../worker.diff"),
    );
    let out = tasks_with_gates(
        tmp,
        &repo,
        "echo x >> src/a.rs; git commit -qam gate; echo y >> src/a.rs; exit 1",
        "1:stub/model",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["diff", "--cached"]).stdout,
        fs::read(tmp.join("worker.diff")).unwrap()
    );
    assert!(git(&repo, &["diff", "--exit-code"]).status.success());
    assert_eq!(
        fs::read_to_string(repo.join("target/keep.txt")).unwrap(),
        "keep\n"
    );
}

#[cfg(unix)]
#[test]
fn ignored_file_colliding_with_deleted_tracked_path_blocks_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    commit_all(&repo, "ignore logs");
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    let out = tasks_with_gates(
        tmp,
        &repo,
        "git rm -q -f src/a.rs; mkdir -p src/a.rs; echo keep > src/a.rs/ignored.log; exit 1",
        "1:stub/a,stub/b",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        fs::read_to_string(repo.join("src/a.rs/ignored.log")).unwrap(),
        "keep\n"
    );
    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "a restore would replace the ignored file");
    assert!(
        runs[0]["detail"]
            .as_str()
            .unwrap()
            .contains("would be replaced"),
        "{}",
        runs[0]["detail"]
    );
}

#[cfg(unix)]
/// Tracks `d/a.txt` inside the ignored directory `d`; `/out/` is ignored too.
fn repo_with_tracked_file_in_ignored_dir(tmp: &Path) -> PathBuf {
    let repo = new_repo(tmp);
    fs::write(repo.join(".gitignore"), "/d\n/out/\n").unwrap();
    fs::create_dir_all(repo.join("d")).unwrap();
    fs::write(repo.join("d/a.txt"), "tracked\n").unwrap();
    assert!(
        git(&repo, &["add", "-f", "d/a.txt"]).status.success(),
        "git add -f d/a.txt"
    );
    commit_all(&repo, "track d/a.txt under an ignored directory");
    repo
}

#[cfg(unix)]
#[test]
fn symlinked_parent_of_deleted_path_blocks_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = repo_with_tracked_file_in_ignored_dir(tmp);
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    let out = tasks_with_gates(
        tmp,
        &repo,
        "rm -r d; mkdir out; ln -s out d; exit 1",
        "1:stub/a,stub/b",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        fs::read_dir(repo.join("out")).unwrap().count(),
        0,
        "the restore must not write through the symlink"
    );
    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "a symlinked parent stops the fallback");
    assert!(
        runs[0]["detail"]
            .as_str()
            .unwrap()
            .contains("tracked path under a symlink at d"),
        "{}",
        runs[0]["detail"]
    );
}

#[cfg(unix)]
#[test]
fn real_directory_parent_restores() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = repo_with_tracked_file_in_ignored_dir(tmp);
    let before = head_sha(&repo);
    write_stub(
        tmp,
        &format!("{ADD_TEST}\ngit add -A && git diff --cached > ../worker.diff"),
    );
    let out = tasks_with_gates(tmp, &repo, "rm d/a.txt; exit 1", "1:stub/model");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["diff", "--cached"]).stdout,
        fs::read(tmp.join("worker.diff")).unwrap()
    );
    assert!(git(&repo, &["diff", "--exit-code"]).status.success());
    assert_eq!(
        fs::read_to_string(repo.join("d/a.txt")).unwrap(),
        "tracked\n"
    );
}

#[cfg(unix)]
/// Tracks `thư mục/é x.txt`: a space and non-ASCII bytes in the parent and the name.
fn track_non_ascii_file(repo: &Path) {
    fs::create_dir_all(repo.join("thư mục")).unwrap();
    fs::write(repo.join("thư mục/é x.txt"), "tracked\n").unwrap();
    commit_all(repo, "track a non-ASCII path");
}

#[cfg(unix)]
#[test]
fn non_ascii_deleted_path_collision_blocks_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    track_non_ascii_file(&repo);
    let before = head_sha(&repo);
    write_stub(tmp, ADD_TEST);
    let out = tasks_with_gates(
        tmp,
        &repo,
        "git rm -q -f 'thư mục/é x.txt'; mkdir -p 'thư mục/é x.txt'; \
         echo keep > 'thư mục/é x.txt/ignored.log'; exit 1",
        "1:stub/a,stub/b",
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(head_sha(&repo), before);
    let kept = fs::read_to_string(repo.join("thư mục/é x.txt/ignored.log"))
        .unwrap_or_else(|e| panic!("ignored file lost: {e}"));
    assert_eq!(kept, "keep\n");
    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "a restore would replace the ignored file");
    assert!(
        runs[0]["detail"]
            .as_str()
            .unwrap()
            .contains("would be replaced"),
        "{}",
        runs[0]["detail"]
    );
}

#[cfg(unix)]
#[test]
fn non_ascii_deleted_path_without_collision_restores() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    track_non_ascii_file(&repo);
    let before = head_sha(&repo);
    write_stub(
        tmp,
        &format!("{ADD_TEST}\ngit add -A && git diff --cached > ../worker.diff"),
    );
    let out = tasks_with_gates(tmp, &repo, "rm 'thư mục/é x.txt'; exit 1", "1:stub/model");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(runs(tmp)[0]["reason"], "gates");
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        git(&repo, &["diff", "--cached"]).stdout,
        fs::read(tmp.join("worker.diff")).unwrap()
    );
    assert!(git(&repo, &["diff", "--exit-code"]).status.success());
    assert_eq!(
        fs::read_to_string(repo.join("thư mục/é x.txt")).unwrap(),
        "tracked\n"
    );
}

#[cfg(unix)]
#[test]
fn git_failure_in_restore_check_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    commit_all(&repo, "ignore logs");
    let before = head_sha(&repo);
    // Fail only the restore check's DT diff: git status, reset and the worktree
    // stay healthy, so a hidden git failure is the only way the reset can run.
    let shim = tmp.join("gitshim");
    fs::create_dir_all(&shim).unwrap();
    let real = std::env::split_paths(&std::env::var("PATH").unwrap())
        .map(|p| p.join("git"))
        .find(|p| p.is_file())
        .expect("git must be on PATH");
    let shim_git = shim.join("git");
    fs::write(
        &shim_git,
        format!(
            "#!/usr/bin/env bash\n\
             for a in \"$@\"; do\n\
               [ \"$a\" = \"--diff-filter=DT\" ] && {{ echo 'fatal: injected git diff failure' >&2; exit 1; }}\n\
             done\n\
             exec {} \"$@\"\n",
            real.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&shim_git, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", shim.display(), std::env::var("PATH").unwrap());
    write_stub(tmp, ADD_TEST);
    let out = run_script_env(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "--batch",
            "b1",
            "--gates",
            "git rm -q -f src/a.rs; mkdir -p src/a.rs; echo keep > src/a.rs/ignored.log; exit 1",
            "1:stub/a,stub/b",
        ],
        tmp,
        &[("PATH", &path)],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(head_sha(&repo), before);
    assert_eq!(
        fs::read_to_string(repo.join("src/a.rs/ignored.log")).unwrap(),
        "keep\n",
        "a failed git list must not let the restore reset over the ignored file"
    );
    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "a failed restore check stops the fallback");
    assert!(
        runs[0]["detail"]
            .as_str()
            .unwrap()
            .contains("could not restore worker worktree"),
        "{}",
        runs[0]["detail"]
    );
}

#[cfg(unix)]
#[test]
fn commit_prefix_config_does_not_break_runner() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::create_dir_all(tmp.join("home")).unwrap();
    fs::write(
        tmp.join("home/providers.toml"),
        "[workflow]\nrequire_commit_prefix = true\n",
    )
    .unwrap();
    write_stub(tmp, ADD_TEST);

    let out = tasks(tmp, &repo, "1:stub/model");
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");
    assert_eq!(runs(tmp)[0]["status"], "done");
    let status_log = fs::read_to_string(tmp.join("logs/STATUS.txt")).unwrap();
    assert!(status_log.contains(" COMMIT "), "{status_log}");
}

#[cfg(unix)]
#[test]
fn lint_bypass_commit_is_rejected_by_agm_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["pyproject.toml"]);
    write_stub(
        tmp,
        "mkdir -p tests; printf 'def test_a(): pass\\n' > tests/test_a.py\n\
         printf 'value = 1  # noqa\\n' > app.py",
    );
    let out = tasks(tmp, &repo, "1:stub/a");
    assert!(!out.status.success());
    assert_eq!(commits(&repo), "1", "the rejected runner commit is reset");
    let runs = runs(tmp);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["reason"], "gates");
    let detail = runs[0]["detail"].as_str().unwrap();
    assert!(detail.contains("lint bypass"), "detail: {detail}");
}

#[cfg(unix)]
#[test]
fn entry_option_writes_lane_receipt() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    fs::create_dir_all(tmp.join("home")).unwrap();
    fs::write(
        tmp.join("home/providers.toml"),
        "[branches]\nrequire_lane_receipt = true\n",
    )
    .unwrap();
    fs::create_dir_all(repo.join(".agents")).unwrap();
    fs::write(
        repo.join(".agents/BRANCHES.md"),
        "### agmag/x\n- status: wip\n",
    )
    .unwrap();
    commit_all(&repo, "branches");
    write_stub(tmp, ADD_TEST);
    let out = run_script(
        &[
            "tasks",
            "--worktree",
            repo.to_str().unwrap(),
            "--plan",
            tmp.join("plan.md").to_str().unwrap(),
            "--batch",
            "b1",
            "--gates",
            "true",
            "--entry",
            "agmag/x",
            "1:stub/model",
        ],
        tmp,
    );
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "3");
    let reviewed = head_sha(&repo);
    fs::create_dir_all(repo.join(".agents/reviews")).unwrap();
    fs::write(
        repo.join(".agents/reviews/lane-1.md"),
        format!("reviewed {}\n\nverdict: PASS\n", &reviewed[..7]),
    )
    .unwrap();
    commit_all(&repo, "review");
    let head = head_sha(&repo);
    let out = run_agm(
        tmp,
        &[
            "branch",
            "set",
            "agmag/x",
            "status=ready",
            &format!("head={}", &head[..12]),
            &format!("review=.agents/reviews/lane-1.md@{}", &reviewed[..12]),
            "--file",
            repo.join(".agents/BRANCHES.md").to_str().unwrap(),
            "--worktree",
            repo.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "status=ready must accept the lane receipt: stdout {} stderr {}",
        String::from_utf8_lossy(&out.stdout),
        stderr(&out)
    );
}

#[cfg(unix)]
#[test]
fn worker_that_moves_head_stops_the_task() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(
        tmp,
        &format!("{ADD_TEST}\ngit add -A && git commit -q -m sneaky"),
    );
    let out = tasks(tmp, &repo, "1:stub/a,stub/b");
    assert!(!out.status.success());

    let runs = runs(tmp);
    assert_eq!(runs.len(), 1, "the second model is not tried");
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(blocked_items(tmp), 1);
}

#[cfg(unix)]
#[test]
fn model_specs_choose_the_tool() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(tmp, "exit 0");
    let out = tasks(
        tmp,
        &repo,
        "1:codex,codex:gpt-x,copilot:claude-y,opencode/deepseek-v4.1-flash-free",
    );
    assert!(!out.status.success());

    let got: Vec<(String, String)> = runs(tmp)
        .iter()
        .map(|r| {
            (
                r["tool"].as_str().unwrap().to_owned(),
                r["model"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect();
    for want in [
        ("codex", "gpt-6.3-astra"),
        ("codex", "gpt-x"),
        ("copilot", "claude-y"),
        ("opencode", "opencode/deepseek-v4.1-flash-free"),
    ] {
        assert!(
            got.contains(&(want.0.to_owned(), want.1.to_owned())),
            "{want:?} missing from {got:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn tasks_question_path() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(
        tmp,
        "\"$AGM_BIN\" send user --type QUESTION \"need a decision\"",
    );
    let out = tasks(tmp, &repo, "1:stub/model,stub/model");
    assert_detected_ok(&out, tmp);

    let runs = runs(tmp);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["reason"], "question");
}

#[cfg(unix)]
#[test]
fn retake_links_the_new_run_and_carries_the_note() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(
        tmp,
        "\"$AGM_BIN\" send user --type QUESTION \"keep the alias?\"",
    );
    assert!(tasks(tmp, &repo, "1:stub/model").status.success());

    write_stub(tmp, &format!("{ADD_TEST}\ngrep -q 'remove it' <<<\"$1\""));
    let out = run_script(
        &["retake", "1", "--note", "remove it", "--gates", "true"],
        tmp,
    );
    assert_detected_ok(&out, tmp);
    assert_eq!(commits(&repo), "2");

    let v = agm_json(tmp, &["run", "show", "2", "--json"]);
    assert_eq!(v["retake_of"], 1);
    assert_eq!(v["status"], "done");
    assert_eq!(v["model"], "stub/model");
    assert_eq!(v["task"], "1");
}

#[cfg(unix)]
#[test]
fn retake_with_invalid_gate_summary_starts_no_new_run() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &["package.json"]);
    fs::write(repo.join("package.json"), package_json(&["lint"])).unwrap();
    gate_stubs(tmp);
    write_stub(tmp, "\"$AGM_BIN\" send user --type QUESTION \"try again?\"");
    assert_detected_ok(&tasks(tmp, &repo, "1:stub/model"), tmp);

    write_stub(tmp, "echo launched > unexpected.txt");
    let out = run_script_env(&["retake", "1"], tmp, &[("NODE_STUB_SCRIPTS", "lint")]);
    assert_eq!(out.status.code(), Some(1));
    let error = stderr(&out);
    assert!(
        error.contains("package.json has no \"test\" script"),
        "{error}"
    );
    assert_eq!(runs(tmp).len(), 1);
    assert!(!repo.join("unexpected.txt").exists());
}

#[cfg(unix)]
#[test]
fn retake_of_one_run_needs_no_gate_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo_with_markers(tmp, &[]);
    write_stub(tmp, "test -d .git");
    let out = run_script(
        &[
            "one",
            "--tool",
            "codex",
            "--worktree",
            repo.to_str().unwrap(),
            "--prompt",
            "review it",
        ],
        tmp,
    );
    assert_detected_ok(&out, tmp);

    let out = run_script(&["retake", "1"], tmp);
    assert_detected_ok(&out, tmp);
    let run = agm_json(tmp, &["run", "show", "2", "--json"]);
    assert_eq!(run["retake_of"], 1);
    assert_eq!(run["status"], "done");
}

#[cfg(unix)]
#[test]
fn one_runs_in_the_worktree_and_finishes_by_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(tmp, "test -d .git");
    let out = run_script(
        &[
            "one",
            "--tool",
            "codex",
            "--worktree",
            repo.to_str().unwrap(),
            "--title",
            "review",
            "--prompt",
            "review it",
        ],
        tmp,
    );
    assert_detected_ok(&out, tmp);

    let runs = runs(tmp);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "done");
    assert_eq!(runs[0]["model"], "gpt-6.3-astra");
    let v = agm_json(tmp, &["run", "show", "1", "--json"]);
    let prompt = v["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("review it"));
    assert!(prompt.contains("agm send parent --type REPORT"));
}

#[cfg(unix)]
#[test]
fn cancelled_batch_starts_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let repo = new_repo(tmp);
    write_stub(tmp, "exit 0");
    assert!(
        run_agm(tmp, &["run", "cancel", "--batch", "b1"])
            .status
            .success()
    );
    let out = tasks(tmp, &repo, "1:stub/model");
    assert!(!out.status.success());
    assert!(runs(tmp).is_empty());
}
