use std::fs;

#[cfg(unix)]
use std::process::Command;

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
fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be on PATH")
}

#[cfg(unix)]
fn agm_bin() -> &'static str {
    env!("CARGO_BIN_EXE_agm")
}

#[cfg(unix)]
fn run_script(args: &[&str], cwd: &std::path::Path) -> std::process::Output {
    let mut c = Command::new("bash");
    c.arg(repo_root().join("scripts/agm-run.sh")).args(args);
    c.env("AGM_BIN", agm_bin())
        .env("AGM_HOME", cwd.join("home"))
        .env("AGM_CODEX_DIR", cwd.join("codex"))
        .env("AGM_CLAUDE_DIR", cwd.join("claude"))
        .env("AGM_OPENCODE_DB", cwd.join("opencode.db"))
        .env("AGM_AGY_DIR", cwd.join("agy"))
        .env("AGM_HC_BIN", cwd.join("khong-co-hc"))
        .env("AGM_RUN_SKIP_HEALTH", "1")
        .env_remove("HC_TERMINAL_ID")
        .env_remove("AGM_RUN_ID");
    c.current_dir(cwd)
        .output()
        .expect("spawn scripts/agm-run.sh")
}

#[cfg(unix)]
fn run_agm(cwd: &std::path::Path, args: &[&str]) -> std::process::Output {
    let mut c = Command::new(agm_bin());
    c.args(args)
        .env("AGM_HOME", cwd.join("home"))
        .env("AGM_CODEX_DIR", cwd.join("codex"))
        .env("AGM_CLAUDE_DIR", cwd.join("claude"))
        .env("AGM_OPENCODE_DB", cwd.join("opencode.db"))
        .env("AGM_AGY_DIR", cwd.join("agy"))
        .env("AGM_HC_BIN", cwd.join("khong-co-hc"))
        .env_remove("HC_TERMINAL_ID")
        .env_remove("AGM_RUN_ID");
    c.current_dir(cwd).output().unwrap()
}

#[cfg(unix)]
fn write_stub(dir: &std::path::Path, append: bool, send: &str) -> std::path::PathBuf {
    let stub = dir.join("stub.sh");
    let body = if send.is_empty() {
        "#!/usr/bin/env bash\nexit 0\n".to_string()
    } else if append {
        format!(
            "#!/usr/bin/env bash\nprintf '#[test] fn t() {{}} \\n' >> src/a.rs\n\"${{AGM_BIN:-agm}}\" send {send}\n"
        )
    } else {
        format!("#!/usr/bin/env bash\n\"${{AGM_BIN:-agm}}\" send {send}\n")
    };
    fs::write(&stub, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    stub
}

#[cfg(unix)]
fn new_repo(tmp: &std::path::Path) -> std::path::PathBuf {
    let repo = tmp.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "").unwrap();
    assert!(git(&repo, &["init", "-q"]).status.success());
    assert!(git(&repo, &["add", "-A"]).status.success());
    assert!(
        git(
            &repo,
            &[
                "-c",
                "user.email=t@example.com",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "-m",
                "init"
            ]
        )
        .status
        .success()
    );
    let plan = tmp.join("plan.md");
    fs::write(&plan, "### Task 1: Add a test\n").unwrap();
    repo
}

#[cfg(unix)]
fn tasks_done_path() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = new_repo(&tmp);
    write_stub(&tmp, true, "parent --type REPORT \"added t\"");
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
            "1:stub/model",
        ],
        &tmp,
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&git(&repo, &["rev-list", "--count", "HEAD"]).stdout).trim(),
        "2"
    );

    let v = serde_json::from_slice::<serde_json::Value>(
        &run_agm(&tmp, &["run", "ls", "--json"]).stdout,
    )
    .unwrap();
    let runs = v.as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "done");
    assert_eq!(runs[0]["id"], 1);
    assert_eq!(runs[0]["tests_before"], 0);
    assert_eq!(runs[0]["tests_after"], 1);

    let v = serde_json::from_slice::<serde_json::Value>(
        &run_agm(&tmp, &["run", "show", "1", "--json"]).stdout,
    )
    .unwrap();
    let messages = v["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["kind"], "ASSIGN");
    assert_eq!(messages[1]["kind"], "REPORT");
    assert_eq!(messages[2]["kind"], "REPORT");
}

#[cfg(unix)]
#[test]
fn tasks_stop_path() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = new_repo(&tmp);
    write_stub(&tmp, false, "");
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
            "1:stub/model,stub/model",
        ],
        &tmp,
    );
    assert!(
        !out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let v = serde_json::from_slice::<serde_json::Value>(
        &run_agm(&tmp, &["run", "ls", "--json"]).stdout,
    )
    .unwrap();
    let runs = v.as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for run in runs {
        assert_eq!(run["status"], "failed");
        assert_eq!(run["reason"], "no_changes");
    }

    let inbox =
        serde_json::from_slice::<serde_json::Value>(&run_agm(&tmp, &["inbox", "--json"]).stdout)
            .unwrap();
    let items = inbox.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "BLOCKED");
    assert!(items[0]["text"].as_str().unwrap().contains("STOP"));
}

#[cfg(unix)]
#[test]
fn tasks_question_path() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = new_repo(&tmp);
    write_stub(&tmp, false, "user --type QUESTION \"need a decision\"");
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
            "1:stub/model,stub/model",
        ],
        &tmp,
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let v = serde_json::from_slice::<serde_json::Value>(
        &run_agm(&tmp, &["run", "ls", "--json"]).stdout,
    )
    .unwrap();
    let runs = v.as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["reason"], "question");
}

#[cfg(unix)]
#[test]
fn cancelled_batch_starts_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = new_repo(&tmp);
    write_stub(&tmp, false, "");
    let out = run_agm(&tmp, &["run", "cancel", "--batch", "b1"]);
    assert!(out.status.success());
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
            "1:stub/model",
        ],
        &tmp,
    );
    assert!(
        !out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = serde_json::from_slice::<serde_json::Value>(
        &run_agm(&tmp, &["run", "ls", "--json"]).stdout,
    )
    .unwrap();
    assert_eq!(v.as_array().unwrap().len(), 0);
}
