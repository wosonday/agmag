use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn agm_env(tmp: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agm"));
    c.args(args)
        .current_dir(tmp)
        .env("AGM_HOME", tmp.join("home"))
        .env("AGM_CODEX_DIR", tmp.join("codex"))
        .env("AGM_CLAUDE_DIR", tmp.join("claude"))
        .env("AGM_OPENCODE_DB", tmp.join("opencode.db"))
        .env("AGM_AGY_DIR", tmp.join("agy"))
        .env("AGM_HC_BIN", tmp.join("khong-co-hc"))
        .env_remove("HC_TERMINAL_ID")
        .env_remove("AGM_RUN_ID");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn agm(tmp: &Path, args: &[&str]) -> Output {
    agm_env(tmp, args, &[])
}

fn stdout(out: Output) -> String {
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn json_out(out: Output) -> Value {
    serde_json::from_str(&stdout(out)).unwrap()
}

fn start_run(tmp: &Path) {
    let output = stdout(agm(
        tmp,
        &[
            "run",
            "start",
            "--tool",
            "codex",
            "--worktree",
            ".",
            "--prompt",
            "do it",
            "--task",
            "3",
            "--batch",
            "b1",
        ],
    ));
    assert_eq!(output.trim(), "1");
}

#[test]
fn start_prints_id_and_show_prints_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    let prompt = "Implement the task.\nRun the gates.";
    fs::write(path.join("p.txt"), prompt).unwrap();
    let started = json_out(agm_env(
        path,
        &[
            "run",
            "start",
            "--tool",
            "codex",
            "--model",
            "gpt-6.2-sol",
            "--worktree",
            path.to_str().unwrap(),
            "--title",
            "Task 3: x",
            "--task",
            "3",
            "--batch",
            "b1",
            "--prompt-file",
            "p.txt",
            "--json",
        ],
        &[("HC_TERMINAL_ID", "t1q")],
    ));
    assert_eq!(started, json!({"id": 1, "run": "run:1"}));

    let shown = stdout(agm(path, &["run", "show", "1"]));
    assert!(shown.contains(prompt), "{shown}");
    assert!(shown.contains("Parent: t1q"), "{shown}");

    let run = json_out(agm(path, &["run", "show", "1", "--json"]));
    assert_eq!(run["asked"], false);
    assert_eq!(run["prompt"], prompt);
    assert_eq!(run["messages"][0]["kind"], "ASSIGN");

    let noted = stdout(agm(path, &["run", "prompt", "1", "--note", "hi"]));
    assert_eq!(
        noted,
        format!("{prompt}\n\nUser note (retake of run:1): hi")
    );
}

#[test]
fn start_validates_prompt_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    let base = ["run", "start", "--tool", "codex", "--worktree", "."];
    let missing = agm(path, &base);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("run prompt is required"));
    fs::write(path.join("p.txt"), "from a file").unwrap();
    let both = [&base[..], &["--prompt", "inline", "--prompt-file", "p.txt"]].concat();
    let conflicting = agm(path, &both);
    assert!(!conflicting.status.success());
    assert_eq!(json_out(agm(path, &["run", "ls", "--json"])), json!([]));
}

#[test]
fn start_rejects_a_blank_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let out = agm(
        tmp.path(),
        &[
            "run",
            "start",
            "--tool",
            "codex",
            "--worktree",
            " ",
            "--prompt",
            "do it",
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("run worktree is required"));
}

#[test]
fn finish_and_ls() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);
    assert!(
        !agm(path, &["run", "finish", "1", "--status", "bogus"])
            .status
            .success()
    );
    assert!(
        !agm(
            path,
            &["run", "finish", "1", "--status", "done", "--tests", "10"]
        )
        .status
        .success()
    );
    let finish = [
        "run", "finish", "1", "--status", "done", "--commit", "abc1234", "--tests", "10:12",
    ];
    stdout(agm(path, &finish));
    assert!(!agm(path, &finish).status.success());

    let rows = json_out(agm(
        path,
        &["run", "ls", "--task", "3", "--limit", "1", "--json"],
    ));
    assert_eq!(rows.as_array().unwrap().len(), 1);
    let row = &rows[0];
    assert_eq!(row["id"], 1);
    assert_eq!(row["parent"], "agent");
    assert!(Path::new(row["worktree"].as_str().unwrap()).is_absolute());
    assert_eq!(row["status"], "done");
    assert_eq!(row["commit_sha"], "abc1234");
    assert_eq!(row["tests_before"], 10);
    assert_eq!(row["tests_after"], 12);
    let listing = stdout(agm(path, &["run", "ls"]));
    assert!(listing.contains("run:1"), "{listing}");
    assert!(listing.contains("done abc1234"), "{listing}");
    for (flag, value) in [("--batch", "other"), ("--task", "99")] {
        assert_eq!(
            json_out(agm(path, &["run", "ls", flag, value, "--json"])),
            json!([])
        );
    }
}

#[test]
fn finish_detail_file_and_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);
    let detail = "clippy failed\nerror: unused import";
    fs::write(path.join("gates.log"), detail).unwrap();
    stdout(agm(
        path,
        &[
            "run",
            "finish",
            "1",
            "--status",
            "failed",
            "--reason",
            "gates",
            "--detail-file",
            "gates.log",
            "--stop",
        ],
    ));
    let run = json_out(agm(path, &["run", "show", "1", "--json"]));
    assert_eq!(run["detail"], detail);
    let inbox = json_out(agm(path, &["inbox", "--json"]));
    assert_eq!(inbox.as_array().unwrap().len(), 1);
    assert_eq!(inbox[0]["kind"], "BLOCKED");
}

#[test]
fn cancel_and_check() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);
    let check = ["run", "check", "--batch", "b1"];
    assert_eq!(stdout(agm(path, &check)).trim(), "active");
    stdout(agm(path, &["run", "cancel", "--batch", "b1"]));
    assert_eq!(stdout(agm(path, &check)).trim(), "cancelled");
    assert_eq!(
        stdout(agm(path, &["run", "check", "--batch", "b2"])).trim(),
        "active"
    );
    let run = json_out(agm(path, &["run", "show", "1", "--json"]));
    assert_eq!(run["status"], "running");
}

#[test]
fn retake_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);
    let started = json_out(agm(
        path,
        &[
            "run",
            "start",
            "--retake-of",
            "1",
            "--note",
            "use X",
            "--json",
        ],
    ));
    assert_eq!(started, json!({"id": 2, "run": "run:2"}));
    let run = json_out(agm(path, &["run", "show", "2", "--json"]));
    assert_eq!(run["retake_of"], 1);
    assert_eq!(run["tool"], "codex");
    assert_eq!(run["task"], "3");
    assert_eq!(run["prompt"], "do it\n\nUser note (retake of run:1): use X");
}
