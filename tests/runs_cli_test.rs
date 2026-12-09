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
    start_run_with_env(tmp, &[]);
}

fn start_run_with_env(tmp: &Path, env: &[(&str, &str)]) {
    let output = stdout(agm_env(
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
        env,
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

    let shown = json_out(agm(path, &["run", "show", "1"]));
    assert_eq!(shown["prompt"], prompt);
    assert_eq!(shown["parent"], "t1q");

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
    let listing = json_out(agm(path, &["run", "ls"]));
    assert_eq!(listing.as_array().unwrap()[0]["id"], 1);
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
fn run_start_finish_cancel_stay_text_when_piped() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);

    let check = stdout(agm(path, &["run", "check", "--batch", "b1"]));
    assert_eq!(check.trim(), "active");
    let finish = stdout(agm(path, &["run", "finish", "1", "--status", "done"]));
    assert_eq!(finish.trim(), "Finished run:1 (done)");
    let cancel = stdout(agm(path, &["run", "cancel", "--batch", "b1"]));
    assert_eq!(cancel.trim(), "Cancelled batch b1");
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

#[test]
fn run_caller_send_is_attributed_to_run() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run_with_env(path, &[("HC_TERMINAL_ID", "t1q")]);
    for run_env in ["run:1", "1"] {
        stdout(agm_env(
            path,
            &["send", "parent", "--type", "REPORT", run_env],
            &[("AGM_RUN_ID", run_env), ("HC_TERMINAL_ID", "t1q")],
        ));
    }
    let run = json_out(agm(path, &["run", "show", "1", "--json"]));
    let messages = run["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    for (message, text) in messages[1..].iter().zip(["run:1", "1"]) {
        assert_eq!(message["from"], "run:1");
        assert_eq!(message["to"], "t1q");
        assert_eq!(message["kind"], "REPORT");
        assert_eq!(message["text"], text);
        assert_eq!(message["status"], "recorded");
    }
}

#[test]
fn run_caller_allowlist() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    let env = &[("AGM_RUN_ID", "run:1")];
    let denied: &[(&[&str], &str)] = &[
        (&["kill", "t1"], "kill"),
        (&["interrupt", "t1"], "interrupt"),
        (&["spawn", "x", "--task", "y"], "spawn"),
        (&["run", "finish", "1", "--status", "done"], "run finish"),
        (
            &[
                "run",
                "start",
                "--tool",
                "codex",
                "--worktree",
                ".",
                "--prompt",
                "x",
            ],
            "run start",
        ),
        (&["run", "cancel", "--batch", "b1"], "run cancel"),
        (&["done", "1"], "done"),
        (&["reply", "1", "x"], "reply"),
        (&["policy", "off"], "policy"),
        (
            &["approval", "add", "lane", "task", "action"],
            "approval add",
        ),
        (&["cleanup", "--all"], "cleanup"),
        (&["budget", "ls"], "budget ls"),
        (&["workflow", "cancel", "x"], "workflow cancel"),
        (&["branch", "set", "x", "state=ready"], "branch set"),
    ];
    for (args, name) in denied {
        let out = agm_env(path, args, env);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?}: {stderr}");
        assert!(
            stderr.contains(&format!("headless run run:1 may not use '{name}'")),
            "{args:?}: {stderr}"
        );
    }
    assert!(!path.join("home").exists());

    start_run_with_env(path, &[("AGM_RUN_ID", "")]);
    let allowed: &[&[&str]] = &[
        &["inbox"],
        &["ps"],
        &["run", "ls"],
        &["run", "show", "1"],
        &["run", "prompt", "1"],
        &["run", "check", "--batch", "b1"],
    ];
    for args in allowed {
        stdout(agm_env(path, args, env));
    }
}

#[test]
fn invalid_run_env_is_still_restricted() {
    let tmp = tempfile::tempdir().unwrap();
    let env = &[("AGM_RUN_ID", "garbage")];
    let kill = agm_env(tmp.path(), &["kill", "t1"], env);
    assert!(!kill.status.success());
    let stderr = String::from_utf8_lossy(&kill.stderr);
    assert!(
        stderr.contains("headless run run:? may not use 'kill'"),
        "{stderr}"
    );
    let send = agm_env(tmp.path(), &["send", "user", "--type", "REPORT", "x"], env);
    assert!(!send.status.success());
    let stderr = String::from_utf8_lossy(&send.stderr);
    assert!(
        stderr.contains("invalid run identity 'garbage'"),
        "{stderr}"
    );
}

#[test]
fn finished_run_cannot_send() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    start_run(path);
    stdout(agm(path, &["run", "finish", "1", "--status", "done"]));
    let out = agm_env(
        path,
        &["send", "parent", "--type", "REPORT", "late"],
        &[("AGM_RUN_ID", "run:1")],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("run:1 is already done"), "{stderr}");
}

#[test]
fn prune_requires_a_human() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path();
    let store = agmag::store::Store::open(&path.join("home").join("agm.db"))?;
    store.add_message(&agmag::store::MessageRow {
        text: "old message".into(),
        ..Default::default()
    })?;
    let prune = ["messages", "prune", "--older-than", "30d"];
    let real = agm(path, &prune);
    let stderr = String::from_utf8_lossy(&real.stderr);
    assert!(!real.status.success());
    assert!(stderr.contains("only the user"), "{stderr}");

    let preview = ["messages", "prune", "--older-than", "30d", "--dry-run"];
    for args in [prune.as_slice(), preview.as_slice()] {
        let run = agm_env(path, args, &[("AGM_RUN_ID", "run:1")]);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(!run.status.success());
        assert!(
            stderr.contains("headless run run:1 may not use 'messages prune'"),
            "{stderr}"
        );
    }

    let counts = stdout(agm(path, &preview));
    for expected in [
        "1 messages",
        "0 resolved inbox items",
        "0 runs",
        "0 open inbox items",
    ] {
        assert!(counts.contains(expected), "{counts}");
    }
    assert_eq!(store.messages(10)?.len(), 1);

    let invalid = agm(
        path,
        &["messages", "prune", "--older-than", "1h", "--dry-run"],
    );
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("24h"));
    Ok(())
}
