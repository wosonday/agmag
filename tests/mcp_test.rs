mod common;

use std::collections::BTreeMap;
use std::process::Command;

use agmag::git::{Git, GitCli};
use agmag::mcp::{McpCtx, handle_message, serve};
use agmag::store::{ApprovalGrant, Store, TaskRun, TerminalRow};
use anyhow::Result;
use common::{FakeHc, PROVIDER_SCOPE, seed_provider_block};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

struct FakeGit;

impl Git for FakeGit {
    fn head(&self, _cwd: &str) -> Result<String> {
        Ok("abc".into())
    }
    fn is_clean(&self, _cwd: &str) -> Result<bool> {
        Ok(true)
    }
    fn touched_since(&self, _cwd: &str, _since: &str, _path: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn rev_parse(&self, _cwd: &str, _spec: &str) -> Result<String> {
        Ok("abc".into())
    }
}

fn with_ctx<R>(f: impl FnOnce(&McpCtx) -> R) -> R {
    with_ctx_at(PathBuf::from("providers.toml"), f)
}

fn with_ctx_at<R>(cfg_path: PathBuf, f: impl FnOnce(&McpCtx) -> R) -> R {
    with_ctx_role_at(cfg_path, None, None, f)
}

fn with_ctx_role_at<R>(
    cfg_path: PathBuf,
    caller_terminal: Option<&str>,
    role: Option<&str>,
    f: impl FnOnce(&McpCtx) -> R,
) -> R {
    with_ctx_hc_role_at(cfg_path, caller_terminal, role, |ctx, _| f(ctx))
}

fn with_ctx_hc_role_at<R>(
    cfg_path: PathBuf,
    caller_terminal: Option<&str>,
    role: Option<&str>,
    f: impl FnOnce(&McpCtx, &FakeHc) -> R,
) -> R {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path,
        caller_terminal: caller_terminal.map(String::from),
        clock: || 0,
        role: role.map(String::from),
        skills_allow: None,
    };
    f(&ctx, &hc)
}

fn tool_names(ctx: &McpCtx) -> Vec<String> {
    handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"}))
        .unwrap()["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

const RESTRICTED: [&str; 3] = ["agm_send", "agm_quota", "agm_branch_get"];

const GUIDE_TEXT: &str = "# Guide\n\nStart with a failing test.\n";

fn ctx_with_skills(f: impl FnOnce(&McpCtx)) {
    ctx_with_skills_role(None, f)
}

fn ctx_with_skills_role(role: Option<&str>, f: impl FnOnce(&McpCtx)) {
    ctx_with_skills_config(role, "", f)
}

/// `extra` is appended to the `[skills]` table (for example `builtin = false`).
fn ctx_with_skills_config(role: Option<&str>, extra: &str, f: impl FnOnce(&McpCtx)) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("skills");
    let skill = root.join("tdd");
    fs::create_dir_all(skill.join("references")).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: tdd\ndescription: Test-driven development\n---\n# TDD\n",
    )
    .unwrap();
    fs::write(skill.join("references/guide.md"), GUIDE_TEXT).unwrap();
    let cfg_path = temp.path().join("providers.toml");
    let root = root.display().to_string().replace('\\', "/");
    fs::write(
        &cfg_path,
        format!("[skills]\npaths = [\"{root}\"]\n{extra}\n"),
    )
    .unwrap();
    with_ctx_role_at(cfg_path, None, role, f);
}

fn request(ctx: &McpCtx, method: &str, params: Value) -> Value {
    handle_message(
        ctx,
        &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
    )
    .unwrap()
}

fn skills_command(home: &std::path::Path) -> Command {
    let root = home.join("skills");
    for name in ["alpha", "beta"] {
        let skill = root.join(name);
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Skill {name}\n---\n# Skill {name}\n"),
        )
        .unwrap();
    }
    let root = root.display().to_string().replace('\\', "/");
    fs::write(
        home.join("providers.toml"),
        format!("[skills]\npaths = [{root:?}]\n"),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_agm"));
    command
        .arg("mcp")
        .env("AGM_HOME", home)
        .env_remove("AGM_RUN_ID")
        .env_remove("HC_TERMINAL_ID");
    command
}

fn mcp_responses(command: &mut Command, requests: &[(&str, Value)]) -> Vec<Value> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for (id, (method, params)) in requests.iter().enumerate() {
            let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(stdin, "{message}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let responses: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), requests.len());
    responses
}

fn names(entries: &Value) -> Vec<&str> {
    entries
        .as_array()
        .expect("expected a list")
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect()
}

fn assert_skill_catalog(command: &mut Command, expected: &[&str]) {
    let responses = mcp_responses(
        command,
        &[
            ("resources/list", json!({})),
            ("prompts/list", json!({})),
            ("resources/read", json!({"uri": "skill://index.json"})),
        ],
    );
    let resources = names(&responses[0]["result"]["resources"]);
    assert_eq!(resources[0], "skill-index");
    assert_eq!(&resources[1..], expected);
    assert_eq!(names(&responses[1]["result"]["prompts"]), expected);
    let text = responses[2]["result"]["contents"][0]["text"]
        .as_str()
        .unwrap();
    let index: Value = serde_json::from_str(text).unwrap();
    assert_eq!(names(&index["skills"]), expected);
}

#[test]
fn skills_flag_filters_lists() {
    let home = tempfile::tempdir().unwrap();
    assert_skill_catalog(
        skills_command(home.path()).args(["--skills", "alpha"]),
        &["alpha"],
    );
}

#[test]
fn skills_flag_refuses_unlisted_read() {
    let home = tempfile::tempdir().unwrap();
    let requests = [
        ("resources/read", json!({"uri": "skill://beta/SKILL.md"})),
        ("resources/read", json!({"uri": "skill://missing/SKILL.md"})),
        ("prompts/get", json!({"name": "beta"})),
        ("prompts/get", json!({"name": "missing"})),
    ];
    let responses = mcp_responses(
        skills_command(home.path()).args(["--skills", "alpha"]),
        &requests,
    );
    assert_eq!(responses[0]["error"]["code"], -32002);
    assert_eq!(responses[2]["error"]["code"], -32602);
    for [unlisted, unknown] in responses.as_chunks::<2>().0 {
        assert_eq!(
            unlisted["error"]["message"]
                .as_str()
                .unwrap()
                .replace("beta", "missing"),
            unknown["error"]["message"],
        );
        assert_eq!(unlisted["error"]["code"], unknown["error"]["code"]);
    }
}

#[test]
fn skills_flag_allows_listed_read() {
    let home = tempfile::tempdir().unwrap();
    let responses = mcp_responses(
        skills_command(home.path()).args(["--skills", "alpha,beta"]),
        &[
            ("resources/read", json!({"uri": "skill://alpha/SKILL.md"})),
            ("prompts/get", json!({"name": "beta"})),
        ],
    );
    assert!(
        responses[0]["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("# Skill alpha")
    );
    assert!(
        responses[1]["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("# Skill beta")
    );
}

#[test]
fn worker_role_with_skills_keeps_worker_protocol() {
    let home = tempfile::tempdir().unwrap();
    assert_skill_catalog(
        skills_command(home.path()).args(["--role", "worker", "--skills", "alpha"]),
        &["agm-worker-protocol", "alpha"],
    );
}

#[test]
fn skills_flag_unknown_name_exits_2() {
    let home = tempfile::tempdir().unwrap();
    let output = skills_command(home.path())
        .args(["--skills", "alpha,missing"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unknown skill") && stderr.contains("missing"),
        "{stderr}"
    );
}

#[test]
fn no_skills_flag_lists_everything() {
    let home = tempfile::tempdir().unwrap();
    assert_skill_catalog(
        &mut skills_command(home.path()),
        &[
            "agm-branch-ready-protocol",
            "agm-reviewer-protocol",
            "agm-worker-protocol",
            "alpha",
            "beta",
        ],
    );
}

#[test]
fn initialize_echoes_supported_version_else_latest() {
    with_ctx(|ctx| {
        let req = |v: &str| json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":v}});
        let r = handle_message(ctx, &req("2025-03-26")).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        let r = handle_message(ctx, &req("1999-01-01")).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "agm");
        assert_eq!(r["result"]["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(
            r["result"]["capabilities"]["resources"],
            json!({"subscribe": false, "listChanged": false})
        );
    });
}

#[test]
fn resources_list_is_lightweight() {
    ctx_with_skills_config(None, "builtin = false", |ctx| {
        let r = request(ctx, "resources/list", json!({}));
        assert_eq!(
            r["result"],
            json!({"resources": [
                {
                    "uri": "skill://index.json",
                    "name": "skill-index",
                    "description": "Catalog of all skills (JSON)",
                    "mimeType": "application/json"
                },
                {
                    "uri": "skill://tdd/SKILL.md",
                    "name": "tdd",
                    "description": "Test-driven development",
                    "mimeType": "text/markdown"
                }
            ]})
        );
    });
}

#[test]
fn resources_templates_list_has_two_templates() {
    ctx_with_skills(|ctx| {
        let r = request(ctx, "resources/templates/list", json!({}));
        assert_eq!(
            r["result"],
            json!({"resourceTemplates": [
                {
                    "uriTemplate": "skill://{name}/SKILL.md",
                    "name": "skill",
                    "mimeType": "text/markdown"
                },
                {
                    "uriTemplate": "skill://{name}/references/{path}",
                    "name": "skill-reference"
                }
            ]})
        );
    });
}

#[test]
fn resources_read_returns_file_text() {
    ctx_with_skills(|ctx| {
        let uri = "skill://tdd/references/guide.md";
        let r = request(ctx, "resources/read", json!({"uri": uri}));
        assert_eq!(
            r["result"],
            json!({"contents": [{"uri": uri, "mimeType": "text/markdown", "text": GUIDE_TEXT}]})
        );
    });
}

#[test]
fn resources_read_decoded_reference() {
    ctx_with_skills(|ctx| {
        let temp = ctx.cfg_path.parent().unwrap();
        fs::write(temp.join("skills/tdd/references/my notes.md"), GUIDE_TEXT).unwrap();
        let uri = "skill://tdd/references/my%20notes.md";
        let r = request(ctx, "resources/read", json!({"uri": uri}));
        assert_eq!(
            r["result"],
            json!({"contents": [{"uri": uri, "mimeType": "text/markdown", "text": GUIDE_TEXT}]}),
            "{r}"
        );
    });
}

#[test]
fn resources_read_traversal_is_invalid_params() {
    ctx_with_skills(|ctx| {
        let r = request(
            ctx,
            "resources/read",
            json!({"uri": "skill://tdd/references/../../providers.toml"}),
        );
        assert_eq!(r["error"]["code"], -32602, "{r}");
    });
}

#[test]
fn resources_read_unknown_is_32002() {
    ctx_with_skills(|ctx| {
        for uri in [
            "skill://unknown/SKILL.md",
            "skill://tdd/references/missing.md",
        ] {
            let r = request(ctx, "resources/read", json!({"uri": uri}));
            assert_eq!(r["error"]["code"], -32002, "{r}");
            assert_eq!(r["error"]["message"], format!("resource not found: {uri}"));
        }
    });
}

#[test]
fn resources_read_missing_uri_is_32602() {
    ctx_with_skills(|ctx| {
        for params in [json!({}), json!({"uri": 42})] {
            let r = request(ctx, "resources/read", params);
            assert_eq!(r["error"]["code"], -32602, "{r}");
        }
    });
}

#[test]
fn resources_with_broken_config_is_internal_error() {
    ctx_with_skills(|ctx| {
        fs::write(&ctx.cfg_path, "[skills").unwrap();
        for method in [
            "resources/list",
            "resources/templates/list",
            "resources/read",
        ] {
            let r = request(ctx, method, json!({"uri": "skill://index.json"}));
            assert_eq!(r["error"]["code"], -32603, "{r}");
            assert!(
                r["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("Parse config")
            );
        }
    });
}

#[test]
fn resources_with_builtins_disabled_lists_only_index() {
    let temp = tempfile::tempdir().unwrap();
    let cfg_path = temp.path().join("providers.toml");
    fs::write(&cfg_path, "[skills]\nbuiltin = false\n").unwrap();
    with_ctx_at(cfg_path, |ctx| {
        let r = request(ctx, "resources/list", json!({}));
        let resources = r["result"]["resources"].as_array().unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0]["uri"], "skill://index.json");
    });
}

#[test]
fn resources_list_contains_builtin_skills() {
    ctx_with_skills(|ctx| {
        let r = request(ctx, "resources/list", json!({}));
        let uris: Vec<&str> = r["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|resource| resource["uri"].as_str().unwrap())
            .collect();
        for name in [
            "agm-worker-protocol",
            "agm-reviewer-protocol",
            "agm-branch-ready-protocol",
        ] {
            assert!(
                uris.contains(&format!("skill://{name}/SKILL.md").as_str()),
                "{uris:?}"
            );
        }
    });
}

#[test]
fn restricted_role_can_read_builtin_skill() {
    ctx_with_skills_role(Some("worker"), |ctx| {
        let r = request(
            ctx,
            "resources/read",
            json!({"uri": "skill://agm-branch-ready-protocol/SKILL.md"}),
        );
        let text = r["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.contains("# AGM branch-ready protocol"), "{r}");
    });
}

fn prompt_names(ctx: &McpCtx) -> Vec<String> {
    request(ctx, "prompts/list", json!({}))["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|prompt| prompt["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn initialize_advertises_prompts() {
    with_ctx(|ctx| {
        let r = handle_message(
            ctx,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        )
        .unwrap();
        assert_eq!(
            r["result"]["capabilities"]["prompts"],
            json!({"listChanged": false})
        );
        assert_eq!(
            r["result"]["capabilities"]["tools"],
            json!({"listChanged": false})
        );
        assert_eq!(
            r["result"]["capabilities"]["resources"],
            json!({"subscribe": false, "listChanged": false})
        );
    });
}

#[test]
fn prompts_list_has_catalog_skills() {
    ctx_with_skills(|ctx| {
        let r = request(ctx, "prompts/list", json!({}));
        let prompts = r["result"]["prompts"].as_array().unwrap();
        assert_eq!(
            prompt_names(ctx),
            [
                "agm-branch-ready-protocol",
                "agm-reviewer-protocol",
                "agm-worker-protocol",
                "tdd",
            ]
        );
        for prompt in prompts {
            assert_eq!(
                prompt["arguments"],
                json!([{
                    "name": "request",
                    "description": "What to apply the skill to (optional)",
                    "required": false,
                }]),
                "{prompt}"
            );
            assert!(
                !prompt["description"].as_str().unwrap().is_empty(),
                "{prompt}"
            );
        }
    });
}

#[test]
fn prompts_get_returns_skill_text() {
    ctx_with_skills(|ctx| {
        let r = request(
            ctx,
            "prompts/get",
            json!({"name": "tdd", "arguments": {"request": "parser"}}),
        );
        assert_eq!(r["result"]["description"], "Test-driven development", "{r}");
        let messages = r["result"]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"]["type"], "text");
        let text = messages[0]["content"]["text"].as_str().unwrap();
        assert!(
            text.starts_with("Apply the skill \"tdd\" to: parser.\n\n"),
            "{text}"
        );
        assert!(text.contains("# TDD"), "{text}");

        let r = request(ctx, "prompts/get", json!({"name": "tdd"}));
        let text = r["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(text.starts_with("Apply the skill \"tdd\".\n\n"), "{text}");
    });
}

#[test]
fn prompts_get_errors() {
    ctx_with_skills(|ctx| {
        let temp = ctx.cfg_path.parent().unwrap();
        // A skill-looking directory outside every configured root must never be read.
        let outside = temp.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("SKILL.md"), "SECRET").unwrap();
        let cases = [
            (json!({}), "name must be a string"),
            (json!({"name": 42}), "name must be a string"),
            (json!({"name": "missing"}), "unknown prompt: missing"),
            (json!({"name": "../x"}), "unknown prompt: ../x"),
            (json!({"name": "outside"}), "unknown prompt: outside"),
            (
                json!({"name": "tdd", "arguments": {"foo": "x"}}),
                "unknown prompt argument: foo",
            ),
            (
                json!({"name": "tdd", "arguments": {"request": 1}}),
                "prompt argument request must be a string",
            ),
        ];
        for (params, message) in cases {
            let r = request(ctx, "prompts/get", params);
            assert_eq!(r["error"]["code"], -32602, "{r}");
            assert_eq!(r["error"]["message"], message, "{r}");
            assert!(!r.to_string().contains("SECRET"), "{r}");
        }
    });
}

#[test]
fn prompts_with_broken_config_is_internal_error() {
    ctx_with_skills(|ctx| {
        fs::write(&ctx.cfg_path, "[skills").unwrap();
        for (method, params) in [
            ("prompts/list", json!({})),
            ("prompts/get", json!({"name": "tdd"})),
        ] {
            let r = request(ctx, method, params);
            assert_eq!(r["error"]["code"], -32603, "{r}");
        }
    });
}

#[test]
fn prompts_open_to_restricted_roles() {
    ctx_with_skills_role(Some("worker"), |ctx| {
        let r = request(ctx, "prompts/list", json!({}));
        assert!(r.get("error").is_none(), "{r}");
        assert_eq!(prompt_names(ctx).len(), 4);
        let r = request(ctx, "prompts/get", json!({"name": "agm-worker-protocol"}));
        let text = r["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(
            text.starts_with("Apply the skill \"agm-worker-protocol\".\n\n"),
            "{text}"
        );
    });
}

#[test]
fn initialize_reports_release_version() {
    with_ctx(|ctx| {
        let r = handle_message(
            ctx,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        )
        .unwrap();
        assert_eq!(
            r["result"]["serverInfo"]["version"],
            env!("CARGO_PKG_VERSION")
        );
    });
}

#[test]
fn notification_gets_no_response() {
    with_ctx(|ctx| {
        assert!(
            handle_message(
                ctx,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
            )
            .is_none()
        );
    });
}

#[test]
fn unknown_method_and_unknown_tool_codes() {
    with_ctx(|ctx| {
        let r = handle_message(ctx, &json!({"jsonrpc":"2.0","id":2,"method":"foo/bar"})).unwrap();
        assert_eq!(r["error"]["code"], -32601);
        let r = handle_message(
            ctx,
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"agm_kill","arguments":{}}}),
        )
        .unwrap();
        assert_eq!(r["error"]["code"], -32602);
        assert_eq!(r["error"]["message"], "unknown tool: agm_kill");
    });
}

#[test]
fn serve_survives_garbage_and_every_output_line_is_json() {
    with_ctx(|ctx| {
        let input = "not json\n\n[]\n{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n";
        let mut out = Vec::new();
        serve(ctx, input.as_bytes(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["error"]["code"], -32700);
        assert_eq!(lines[0]["id"], Value::Null);
        assert_eq!(lines[1]["error"]["code"], -32600);
        assert_eq!(lines[2]["id"], 7);
        assert_eq!(lines[2]["result"], json!({}));
    });
}

#[test]
fn tools_list_is_an_array() {
    with_ctx(|ctx| {
        let r =
            handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        assert!(r["result"]["tools"].is_array());
    });
}

#[test]
fn mcp_source_never_builds_user_caller() {
    assert!(!include_str!("../src/mcp.rs").contains("Caller::User"));
}

fn call(ctx: &McpCtx, name: &str, args: Value) -> Value {
    handle_message(
        ctx,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}),
    )
    .unwrap()
}

fn live_term(store: &Store, addr: &str, state: &str, task: Option<&str>) {
    store
        .upsert_terminal(&TerminalRow {
            address: addr.into(),
            state: state.into(),
            task: task.map(String::from),
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn ps_lists_live_terminals_only_by_default() {
    with_ctx(|ctx| {
        live_term(ctx.store, "t1", "live", None);
        live_term(ctx.store, "t2", "exited", None);
        let r = call(ctx, "agm_ps", json!({}));
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(
            r["result"]["structuredContent"]["terminals"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let r = call(ctx, "agm_ps", json!({"all": true}));
        assert_eq!(
            r["result"]["structuredContent"]["terminals"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    });
}

#[test]
fn inbox_returns_open_items() {
    with_ctx(|ctx| {
        let id = ctx
            .store
            .open_inbox(Some("t1"), "blocked", None, "hoi", 1)
            .unwrap()
            .unwrap();
        ctx.store
            .open_inbox(Some("t2"), "blocked", None, "khac", 1)
            .unwrap();
        agmag::actions::dismiss(ctx.store, id, 2).unwrap();
        let r = call(ctx, "agm_inbox", json!({}));
        assert_eq!(
            r["result"]["structuredContent"]["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let r = call(ctx, "agm_inbox", json!({"all": true}));
        assert_eq!(
            r["result"]["structuredContent"]["items"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    });
}

#[test]
fn quota_includes_task_tokens_when_task_given() {
    with_ctx(|ctx| {
        let r = call(ctx, "agm_quota", json!({}));
        let sc = &r["result"]["structuredContent"];
        assert!(sc["quota"].is_array());
        assert!(sc["task"].is_null());
        let r = call(ctx, "agm_quota", json!({"task": "a"}));
        let sc = &r["result"]["structuredContent"];
        assert_eq!(sc["task"]["id"], "a");
        assert_eq!(sc["task"]["tokens"], 0);
    });
}

#[test]
fn branch_get_reports_found_false_for_missing_entry() {
    with_ctx(|ctx| {
        let dir = std::env::temp_dir().join(format!("agm-mcp-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("BRANCHES.md");
        std::fs::write(&file, "").unwrap();
        let r = call(
            ctx,
            "agm_branch_get",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x"}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let sc = &r["result"]["structuredContent"];
        assert_eq!(sc["entry"], "feat/x");
        assert_eq!(sc["found"], false);
        assert_eq!(sc["fields"], json!([]));
        let r = call(ctx, "agm_branch_get", json!({"entry": "feat/x"}));
        assert_eq!(r["result"]["isError"], true);
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("branches_file")
        );
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn wrong_argument_type_is_tool_error() {
    with_ctx(|ctx| {
        let r = call(ctx, "agm_ps", json!({"all": "yes"}));
        assert_eq!(r["result"]["isError"], true);
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("all")
        );
    });
}

#[test]
fn tools_list_has_schema_for_each_tool() {
    with_ctx(|ctx| {
        let r =
            handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        for n in [
            "agm_ps",
            "agm_inbox",
            "agm_quota",
            "agm_branch_get",
            "agm_approval_check",
        ] {
            let t = tools
                .iter()
                .find(|t| t["name"] == n)
                .unwrap_or_else(|| panic!("{n}"));
            assert!(t["description"].as_str().is_some_and(|d| !d.is_empty()));
            assert_eq!(t["inputSchema"]["type"], "object");
            assert_eq!(t["inputSchema"]["additionalProperties"], false);
        }
    });
}

#[test]
fn send_schema_lists_english_kinds_and_vietnamese_aliases() {
    with_ctx(|ctx| {
        let r =
            handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        let send = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "agm_send")
            .unwrap()
            .clone();
        let kinds: Vec<&str> = send["inputSchema"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(kinds[0], "ASSIGN", "English names come first");
        for k in ["REPORT", "QUESTION", "BÁO CÁO", "HỎI", "CHƯA ĐẠT"] {
            assert!(kinds.contains(&k), "{k} missing from {kinds:?}");
        }
    });
}

#[test]
fn approval_check_tool_returns_decision_json_and_reads_global_and_grants() {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("providers.toml");
    std::fs::write(
        &cfg_path,
        "[policy]\ndelegated_actions = [\"continue_review\"]\n",
    )
    .unwrap();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path,
        caller_terminal: None,
        clock: || 0,
        role: None,
        skills_allow: None,
    };

    let r = call(
        &ctx,
        "agm_approval_check",
        json!({"action": "  continue_review  "}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(
        r["result"]["structuredContent"],
        json!({
            "decision": "allowed",
            "action": "continue_review",
            "lane": null,
            "task": null,
            "source": "global",
        })
    );

    let r = call(
        &ctx,
        "agm_approval_check",
        json!({"action": "push", "lane": "lane-a", "task": "task-a"}),
    );
    assert_eq!(
        r["result"]["structuredContent"],
        json!({
            "decision": "hard_prohibited",
            "action": "push",
            "lane": "lane-a",
            "task": "task-a",
            "source": "hard",
        })
    );

    let r = call(
        &ctx,
        "agm_approval_check",
        json!({"action": "spawn_worker", "lane": "lane-a", "task": "task-a"}),
    );
    assert_eq!(
        r["result"]["structuredContent"],
        json!({
            "decision": "requires_human",
            "action": "spawn_worker",
            "lane": "lane-a",
            "task": "task-a",
            "source": "none",
        })
    );

    let id = store
        .add_approval_grant(&ApprovalGrant {
            lane: Some("lane-a".into()),
            task: Some("task-a".into()),
            action: "spawn_worker".into(),
            approved_by: "user".into(),
            approved_ms: 0,
            expires_ms: None,
            reason: "test".into(),
            ..Default::default()
        })
        .unwrap();
    let r = call(
        &ctx,
        "agm_approval_check",
        json!({"action": "spawn_worker", "lane": "lane-a", "task": "task-a"}),
    );
    assert_eq!(
        r["result"]["structuredContent"],
        json!({
            "decision": "allowed",
            "action": "spawn_worker",
            "lane": "lane-a",
            "task": "task-a",
            "source": format!("grant:{id}"),
        })
    );
    assert_eq!(store.approval_grants(false, 0).unwrap().len(), 1);

    let r = call(
        &ctx,
        "agm_approval_check",
        json!({"action": "spawn_worker", "extra": true}),
    );
    assert!(err_text(&r).contains("extra"));
    let r = call(&ctx, "agm_approval_check", json!({}));
    assert!(err_text(&r).contains("action"));
    let r = call(&ctx, "agm_approval_check", json!({"action": "  "}));
    assert!(err_text(&r).contains("action"));
}

#[test]
fn serve_answers_invalid_utf8_line_and_keeps_going() {
    with_ctx(|ctx| {
        let mut input: Vec<u8> = b"\xff\xfe\n".to_vec();
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n");
        let mut out = Vec::new();
        serve(ctx, &input[..], &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["error"]["code"], -32700);
        assert_eq!(lines[1]["id"], 9);
    });
}

#[test]
fn non_object_json_gets_invalid_request() {
    with_ctx(|ctx| {
        let mut out = Vec::new();
        serve(ctx, "5\n\"x\"\n".as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        for l in &lines {
            assert_eq!(l["error"]["code"], -32600);
            assert_eq!(l["id"], Value::Null);
        }
    });
}

fn err_text(r: &Value) -> String {
    assert_eq!(r["result"]["isError"], true, "{r}");
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn tool_list_is_exactly_the_current_set() {
    with_ctx(|ctx| {
        let r =
            handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "agm_send",
                "agm_inbox",
                "agm_ps",
                "agm_quota",
                "agm_spawn",
                "agm_branch_get",
                "agm_branch_update",
                "agm_approval_check",
                "agm_workflow_submit",
                "agm_workflow_status",
            ]
        );
    });
}

#[test]
fn worker_flag_lists_only_allowlisted_tools() {
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        None,
        Some("worker"),
        |ctx| assert_eq!(tool_names(ctx), RESTRICTED),
    );
}

#[test]
fn run_caller_is_a_restricted_worker() {
    with_ctx_hc_role_at(
        PathBuf::from("providers.toml"),
        Some("run:1"),
        Some("worker"),
        |ctx, hc| {
            let run = agmag::runs::start(
                ctx.store,
                agmag::runs::StartReq {
                    tool: "codex".into(),
                    worktree: Some(std::env::current_dir().unwrap().display().to_string()),
                    prompt: Some("do it".into()),
                    ..Default::default()
                },
                "t1q",
                0,
            )
            .unwrap();
            assert_eq!(run.id, 1);
            assert_eq!(tool_names(ctx), RESTRICTED);
            let response = call(
                ctx,
                "agm_send",
                json!({"to":"parent","kind":"REPORT","text":"ok"}),
            );
            assert_eq!(response["result"]["isError"], false, "{response}");
            let messages = ctx.store.messages_for_run(1).unwrap();
            assert_eq!(messages.len(), 2);
            let report = &messages[1];
            assert_eq!(report.from, "run:1");
            assert_eq!(report.to, "t1q");
            assert_eq!(report.kind, "REPORT");
            assert_eq!(report.status, "recorded");
            assert!(hc.calls.borrow().is_empty());

            let init = handle_message(ctx, &json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
                .unwrap();
            let capabilities = &init["result"]["capabilities"];
            assert!(capabilities.get("resources").is_some());
            assert!(capabilities.get("prompts").is_none());
            for method in ["prompts/list", "prompts/get"] {
                let response =
                    handle_message(ctx, &json!({"jsonrpc":"2.0","id":1,"method":method})).unwrap();
                assert_eq!(response["error"]["code"], -32601, "{response}");
            }
            let response = handle_message(
                ctx,
                &json!({"jsonrpc":"2.0","id":1,"method":"resources/list"}),
            )
            .unwrap();
            assert!(response["result"]["resources"].is_array(), "{response}");
        },
    );
}

#[test]
fn run_env_forces_mcp_worker_role() {
    use std::io::Write;
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    for run_env in ["1", "garbage"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agm"))
            .args(["mcp", "--role", "manager"])
            .env("AGM_HOME", tmp.path())
            .env("AGM_RUN_ID", run_env)
            .env("HC_TERMINAL_ID", "t1q")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({
                "jsonrpc":"2.0","id":2,"method":"tools/call","params":{
                    "name":"agm_send","arguments":{"to":"parent","kind":"REPORT","text":"ok"}
                }
            })
        )
        .unwrap();
        drop(stdin);

        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let output = String::from_utf8(out.stdout).unwrap();
        let mut responses = output
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        let tools = responses.next().unwrap();
        let tools = tools["result"]["tools"].as_array().unwrap();
        let names: Vec<_> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, RESTRICTED);
        assert!(
            tools[0]["description"]
                .as_str()
                .unwrap()
                .contains("to=\"parent\"")
        );
        let send = responses.next().unwrap();
        let text = err_text(&send);
        let expected = if run_env == "1" {
            "unknown run:1"
        } else {
            "invalid run"
        };
        assert!(text.contains(expected), "{send}");
    }
}

#[test]
fn worker_flag_blocks_spawn_and_branch_update_and_workflow_submit() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    fs::write(&file, "original\n").unwrap();
    let cfg_path = dir.path().join("providers.toml");
    with_ctx_hc_role_at(cfg_path, None, Some("worker"), |ctx, hc| {
        let calls = [
            ("agm_spawn", json!({"template": "w", "task": "abc"})),
            (
                "agm_branch_update",
                json!({
                    "branches_file": file.to_string_lossy(),
                    "entry": "feat/x",
                    "fields": {"status": "wip"},
                }),
            ),
            (
                "agm_workflow_submit",
                json!({"task_id": "abc", "repo_cwd": dir.path(), "gate_cmd": "git --version"}),
            ),
        ];
        for (i, (name, args)) in calls.into_iter().enumerate() {
            let r = call(ctx, name, args);
            assert_eq!(r["error"]["code"], -32602, "{r}");
            assert!(
                r["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("not available for role worker"),
                "{r}"
            );
            assert!(hc.calls.borrow().is_empty());
            assert_eq!(fs::read_to_string(&file).unwrap(), "original\n");
            assert!(ctx.store.task_run("abc").unwrap().is_none());
            let denied: i64 = ctx
                .store
                .conn()
                .query_row(
                    "SELECT COUNT(*) FROM actions WHERE kind = 'mcp_denied' AND target = ?1 AND ok = 0",
                    [name],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(denied, 1, "{name}");
            let total: i64 = ctx
                .store
                .conn()
                .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))
                .unwrap();
            assert_eq!(total, i as i64 + 1);
        }
    });
}

#[test]
fn db_role_restricts_without_flag() {
    with_ctx_role_at(PathBuf::from("providers.toml"), Some("t9"), None, |ctx| {
        ctx.store
            .upsert_terminal(&TerminalRow {
                address: "t9".into(),
                state: "live".into(),
                role: Some("worker".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tool_names(ctx), RESTRICTED);
    });
    with_ctx_role_at(PathBuf::from("providers.toml"), Some("t10"), None, |ctx| {
        let mut labels = BTreeMap::new();
        labels.insert("agm.role".into(), "explore".into());
        ctx.store
            .upsert_terminal(&TerminalRow {
                address: "t10".into(),
                state: "live".into(),
                labels,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tool_names(ctx), RESTRICTED);
    });
}

#[test]
fn flag_cannot_widen_db_role() {
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        Some("t9"),
        Some("manager"),
        |ctx| {
            ctx.store
                .upsert_terminal(&TerminalRow {
                    address: "t9".into(),
                    state: "live".into(),
                    role: Some("auditor".into()),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(tool_names(ctx), RESTRICTED);
        },
    );
}

#[test]
fn flag_role_is_normalized() {
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        None,
        Some(" Worker "),
        |ctx| assert_eq!(tool_names(ctx), RESTRICTED),
    );
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        None,
        Some("manager"),
        |ctx| {
            let names = tool_names(ctx);
            assert_eq!(names.len(), 10, "{names:?}");
            assert!(names.iter().any(|n| n == "agm_spawn"));
        },
    );
}

#[test]
fn store_error_fails_closed() {
    with_ctx_role_at(PathBuf::from("providers.toml"), Some("t9"), None, |ctx| {
        ctx.store
            .conn()
            .execute("DROP TABLE terminals", [])
            .unwrap();
        assert_eq!(tool_names(ctx), RESTRICTED);
    });
}

#[test]
fn audit_and_explore_are_restricted() {
    for role in ["audit", "explore"] {
        with_ctx_role_at(PathBuf::from("providers.toml"), None, Some(role), |ctx| {
            assert_eq!(tool_names(ctx), RESTRICTED, "{role}");
        });
    }
}

#[test]
fn restricted_role_still_reads_resources() {
    ctx_with_skills_config(Some("worker"), "builtin = false", |ctx| {
        let r = request(ctx, "resources/list", json!({}));
        assert_eq!(r["result"]["resources"].as_array().unwrap().len(), 2, "{r}");
        let uri = "skill://tdd/references/guide.md";
        let r = request(ctx, "resources/read", json!({"uri": uri}));
        assert_eq!(r["result"]["contents"][0]["text"], GUIDE_TEXT, "{r}");
    });
}

#[test]
fn restricted_send_and_quota_still_work() {
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        None,
        Some("worker"),
        |ctx| {
            let r = call(
                ctx,
                "agm_send",
                json!({"to": "user", "kind": "REPORT", "text": "xong"}),
            );
            assert_eq!(r["result"]["isError"], false, "{r}");
            let r = call(ctx, "agm_quota", json!({}));
            assert_eq!(r["result"]["isError"], false, "{r}");
        },
    );
}

#[test]
fn unknown_tool_message_unchanged_for_workers() {
    with_ctx_role_at(
        PathBuf::from("providers.toml"),
        None,
        Some("worker"),
        |ctx| {
            let r = call(ctx, "agm_kill", json!({}));
            assert_eq!(r["error"]["code"], -32602);
            assert_eq!(r["error"]["message"], "unknown tool: agm_kill");
        },
    );
}

#[test]
fn send_without_terminal_id_is_from_agent_never_user() {
    with_ctx(|ctx| {
        let r = call(
            ctx,
            "agm_send",
            json!({"to": "user", "kind": "REPORT", "text": "xong"}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let sc = &r["result"]["structuredContent"];
        assert_eq!(sc["from"], "agent");
        assert_eq!(sc["kind"], "REPORT");
        let items = ctx.store.inbox(true).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].terminal.as_deref(), Some("agent"));
    });
}

#[test]
fn send_accepts_vietnamese_alias_and_rejects_unknown_kind() {
    with_ctx(|ctx| {
        let r = call(
            ctx,
            "agm_send",
            json!({"to": "user", "kind": "HỎI", "text": "ok?"}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(r["result"]["structuredContent"]["kind"], "QUESTION");
        let r = call(
            ctx,
            "agm_send",
            json!({"to": "user", "kind": "PING", "text": "x"}),
        );
        assert!(err_text(&r).contains("PING"));
    });
}

#[test]
fn spawn_respects_max_workers() {
    let dir = std::env::temp_dir().join(format!("agm-mcp-sp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("providers.toml");
    std::fs::write(&cfg, "[policy]\nmax_workers = 1\n").unwrap();
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path: cfg,
        caller_terminal: None,
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    store
        .upsert_terminal(&TerminalRow {
            address: "t1".into(),
            state: "live".into(),
            role: Some("worker".into()),
            ..Default::default()
        })
        .unwrap();
    let r = call(&ctx, "agm_spawn", json!({"template": "w", "task": "abc"}));
    assert!(err_text(&r).contains("max_workers"));
    assert!(!hc.calls.borrow().iter().any(|c| c.starts_with("run")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn branch_update_refuses_worker_caller() {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path: std::path::PathBuf::from("providers.toml"),
        caller_terminal: Some("t9".into()),
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    store
        .upsert_terminal(&TerminalRow {
            address: "t9".into(),
            state: "live".into(),
            role: Some("worker".into()),
            ..Default::default()
        })
        .unwrap();
    let dir = std::env::temp_dir().join(format!("agm-mcp-bu-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("BRANCHES.md");
    let r = call(
        &ctx,
        "agm_branch_update",
        json!({"branches_file": file.to_string_lossy(), "entry": "feat/x", "fields": {"status": "wip"}}),
    );
    assert_eq!(r["error"]["code"], -32602, "{r}");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not available for role worker"),
        "{r}"
    );
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn branch_update_writes_for_non_worker() {
    with_ctx(|ctx| {
        let dir = std::env::temp_dir().join(format!("agm-mcp-bw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("BRANCHES.md");
        std::fs::write(&file, "").unwrap();
        let r = call(
            ctx,
            "agm_branch_update",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x", "fields": {"status": "wip"}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(r["result"]["structuredContent"]["created"], true);
        let r = call(
            ctx,
            "agm_branch_update",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x", "fields": {"status": 5}}),
        );
        assert!(err_text(&r).contains("status"));
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn workflow_submit_rejects_unlisted_gate_from_each_agent_source() {
    let repo = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &FakeGit,
        cfg_path: repo.path().join("providers.toml"),
        caller_terminal: Some("ceo-1".into()),
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    std::fs::write(&ctx.cfg_path, "[workflow]\ndefault_gate = 'echo ok'\n").unwrap();

    let injected = "echo ok; whoami";
    let direct = json!({"task_id": "direct", "repo_cwd": repo.path(), "gate_cmd": injected});
    let result = call(&ctx, "agm_workflow_submit", direct);
    assert_eq!(
        err_text(&result),
        format!("gate command not allow-listed for agent callers: {injected}")
    );
    for key in ["gate", "verify"] {
        let task_file = repo.path().join(format!("{key}.md"));
        std::fs::write(&task_file, format!("{key}: {injected}\n")).unwrap();
        let result = call(
            &ctx,
            "agm_workflow_submit",
            json!({"task_id": key, "repo_cwd": repo.path(), "task_file": task_file}),
        );
        assert_eq!(
            err_text(&result),
            format!("gate command not allow-listed for agent callers: {injected}")
        );
    }
    assert!(store.task_runs(false).unwrap().is_empty());
}

#[test]
fn workflow_submit_accepts_allow_list_and_uses_configured_spelling() {
    let repo = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &FakeGit,
        cfg_path: repo.path().join("providers.toml"),
        caller_terminal: None,
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    std::fs::write(&ctx.cfg_path, "[workflow]\ngate_allow = ['echo ok']\n").unwrap();
    let result = call(
        &ctx,
        "agm_workflow_submit",
        json!({"task_id": "allowed", "repo_cwd": repo.path(), "gate_cmd": "echo\nok"}),
    );
    assert_eq!(result["result"]["isError"], false, "{result}");
    assert_eq!(
        store.task_run("allowed").unwrap().unwrap().gate_cmd,
        "echo ok"
    );
}

#[test]
fn workflow_submit_tool_inserts_queued_run() {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=MCP Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "core.hooksPath=.git/no-hooks",
        "commit",
        "--allow-empty",
        "--no-gpg-sign",
        "-qm",
        "init",
    ]);

    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &GitCli,
        cfg_path: repo.path().join("providers.toml"),
        caller_terminal: Some("ceo-1".into()),
        clock: || 42,
        role: None,
        skills_allow: None,
    };
    std::fs::write(
        &ctx.cfg_path,
        "[workflow]\ndefault_gate = 'git --version'\n",
    )
    .unwrap();
    let r = call(
        &ctx,
        "agm_workflow_submit",
        json!({"task_id": "abc", "repo_cwd": repo.path()}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    let run = store.task_run("abc").unwrap().unwrap();
    assert_eq!(run.state, "queued");
    assert_eq!(run.manager.as_deref(), Some("ceo-1"));
    assert_eq!(run.created_ms, 42);
    assert_eq!(run.gate_cmd, "git --version");
    assert_eq!(r["result"]["structuredContent"], json!(run));

    let r = call(
        &ctx,
        "agm_workflow_submit",
        json!({"task_id": "managed", "repo_cwd": repo.path(), "gate_cmd": "git --version", "manager": "lead"}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["manager"], "lead");

    let ctx = McpCtx {
        caller_terminal: None,
        ..ctx
    };
    let r = call(
        &ctx,
        "agm_workflow_submit",
        json!({"task_id": "anonymous", "repo_cwd": repo.path(), "gate_cmd": "git --version"}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["manager"], Value::Null);
    assert!(hc.calls.borrow().is_empty());
}

#[test]
fn workflow_resubmit_checks_fresh_terminal_status() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let cfg_path = repo.path().join("providers.toml");
    std::fs::write(&cfg_path, "[workflow]\ndefault_gate = 'echo ok'\n")?;
    for (status, fail_get, accepted) in [
        (json!({"address": "old", "state": "finished"}), false, true),
        (json!({"address": "old", "state": "live"}), false, false),
        (json!({"address": "old"}), false, false),
        (
            json!({"address": "other", "state": "finished"}),
            false,
            false,
        ),
        (Value::Null, true, false),
    ] {
        let store = Store::open_in_memory()?;
        let old = TaskRun {
            task_id: "abc".into(),
            state: "ready".into(),
            stage_terminal: Some("old".into()),
            spawn_seq: 4,
            ..Default::default()
        };
        store.insert_task_run(&old)?;
        store.upsert_terminal(&TerminalRow {
            address: "old".into(),
            state: "live".into(),
            ..Default::default()
        })?;
        let hc = FakeHc {
            get_responses: [("old".into(), status)].into(),
            fail_get,
            ..Default::default()
        };
        let ctx = McpCtx {
            store: &store,
            hc: &hc,
            git: &FakeGit,
            cfg_path: cfg_path.clone(),
            caller_terminal: None,
            clock: || 42,
            role: None,
            skills_allow: None,
        };
        let result = call(
            &ctx,
            "agm_workflow_submit",
            json!({"task_id": "abc", "repo_cwd": repo.path()}),
        );
        assert_eq!(result["result"]["isError"], !accepted, "{result}");
        let row = store.task_run("abc")?.unwrap();
        if accepted {
            assert_eq!(row.state, "queued");
            assert_eq!(row.spawn_seq, old.spawn_seq);
        } else {
            assert_eq!(row, old);
            let actions: i64 = store
                .conn()
                .query_row("SELECT COUNT(*) FROM actions", [], |r| r.get(0))?;
            assert_eq!(actions, 0);
        }
        assert!(hc.calls.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn workflow_submit_refuses_worker_caller() {
    let repo = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &FakeGit,
        cfg_path: repo.path().join("providers.toml"),
        caller_terminal: Some("t9".into()),
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    for role in ["worker", " Worker "] {
        store
            .upsert_terminal(&TerminalRow {
                address: "t9".into(),
                role: Some(role.into()),
                state: "live".into(),
                ..Default::default()
            })
            .unwrap();
        let r = call(
            &ctx,
            "agm_workflow_submit",
            json!({"task_id": "abc", "repo_cwd": repo.path(), "gate_cmd": "git --version", "manager": "ceo-1"}),
        );
        assert_eq!(r["error"]["code"], -32602, "{r}");
        assert!(
            r["error"]["message"]
                .as_str()
                .unwrap()
                .contains("not available for role worker"),
            "{r}"
        );
        assert!(store.task_run("abc").unwrap().is_none());
    }
}

#[test]
fn workflow_submit_branch_entry_schema() {
    with_ctx(|ctx| {
        let listed =
            handle_message(ctx, &json!({"jsonrpc":"2.0","id":4,"method":"tools/list"})).unwrap();
        let submit = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "agm_workflow_submit")
            .unwrap();
        assert_eq!(
            submit["inputSchema"]["properties"]["branch_entry"]["type"],
            "string"
        );
    });
}

#[test]
fn workflow_submit_rejects_invalid_branch_entry() {
    let repo = tempfile::tempdir().unwrap();
    with_ctx_at(repo.path().join("providers.toml"), |ctx| {
        let r = call(
            ctx,
            "agm_workflow_submit",
            json!({"task_id": "abc", "repo_cwd": repo.path(), "branch_entry": "Bad Entry"}),
        );
        assert!(err_text(&r).contains("Bad Entry"), "{r}");
        assert!(ctx.store.task_run("abc").unwrap().is_none());
    });
}

#[test]
fn workflow_submit_requires_absolute_repo() {
    with_ctx(|ctx| {
        let r = call(
            ctx,
            "agm_workflow_submit",
            json!({"task_id": "abc", "repo_cwd": ".", "gate_cmd": "git --version"}),
        );
        assert!(err_text(&r).contains("repo_cwd"));
        assert!(ctx.store.task_run("abc").unwrap().is_none());
    });
}

#[test]
fn workflow_status_lists_runs_and_rejects_unknown_id() {
    with_ctx(|ctx| {
        let queued = TaskRun {
            task_id: "abc".into(),
            state: "queued".into(),
            ..Default::default()
        };
        let done = TaskRun {
            task_id: "done".into(),
            state: "ready".into(),
            ..Default::default()
        };
        ctx.store.insert_task_run(&queued).unwrap();
        ctx.store.insert_task_run(&done).unwrap();

        let r = call(ctx, "agm_workflow_status", json!({}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(r["result"]["structuredContent"], json!({"runs": [queued]}));

        let r = call(ctx, "agm_workflow_status", json!({"task_id": "done"}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(r["result"]["structuredContent"], json!({"runs": [done]}));

        let r = call(ctx, "agm_workflow_status", json!({"task_id": "missing"}));
        assert!(err_text(&r).contains("missing"));
    });
}

#[test]
fn no_tool_call_ever_kills() {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path: std::path::PathBuf::from("providers.toml"),
        caller_terminal: None,
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    let dir = std::env::temp_dir().join(format!("agm-mcp-nk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("BRANCHES.md"), "").unwrap();
    let file = dir.join("BRANCHES.md").to_string_lossy().to_string();
    live_term(&store, "t1", "live", None);
    let calls = [
        ("agm_send", json!({"to": "t1", "kind": "GIAO", "text": "x"})),
        ("agm_inbox", json!({})),
        ("agm_ps", json!({})),
        ("agm_quota", json!({})),
        ("agm_spawn", json!({"template": "w", "task": "abc"})),
        (
            "agm_branch_get",
            json!({"branches_file": file, "entry": "feat/x"}),
        ),
        (
            "agm_branch_update",
            json!({"branches_file": file, "entry": "feat/x", "fields": {"status": "wip"}}),
        ),
        ("agm_approval_check", json!({"action": "spawn_worker"})),
        (
            "agm_workflow_submit",
            json!({"task_id": "abc", "repo_cwd": dir, "gate_cmd": "git --version"}),
        ),
        ("agm_workflow_status", json!({})),
    ];
    for (n, a) in calls {
        call(&ctx, n, a);
    }
    let recorded = hc.calls.borrow();
    assert!(
        !recorded
            .iter()
            .any(|c| c.starts_with("kill") || c.starts_with("interrupt")),
        "{recorded:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_tool_call_ever_kills_for_worker_role() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BRANCHES.md");
    std::fs::write(&file, "").unwrap();
    with_ctx_hc_role_at(
        PathBuf::from("providers.toml"),
        Some("t1"),
        Some("worker"),
        |ctx, hc| {
            live_term(ctx.store, "t1", "live", None);
            let file = file.to_string_lossy().to_string();
            let calls = [
                ("agm_send", json!({"to": "t1", "kind": "GIAO", "text": "x"})),
                ("agm_inbox", json!({})),
                ("agm_ps", json!({})),
                ("agm_quota", json!({})),
                ("agm_spawn", json!({"template": "w", "task": "abc"})),
                (
                    "agm_branch_get",
                    json!({"branches_file": file, "entry": "feat/x"}),
                ),
                (
                    "agm_branch_update",
                    json!({"branches_file": file, "entry": "feat/x", "fields": {"status": "wip"}}),
                ),
                ("agm_approval_check", json!({"action": "spawn_worker"})),
                (
                    "agm_workflow_submit",
                    json!({"task_id": "abc", "repo_cwd": dir.path(), "gate_cmd": "git --version"}),
                ),
                ("agm_workflow_status", json!({})),
            ];
            for (n, a) in calls {
                call(ctx, n, a);
            }
            let recorded = hc.calls.borrow();
            assert!(
                !recorded
                    .iter()
                    .any(|c| c.starts_with("kill") || c.starts_with("interrupt")),
                "{recorded:?}"
            );
        },
    );
}

#[test]
fn branch_get_rejects_non_branches_file_name() {
    with_ctx(|ctx| {
        let r = call(
            ctx,
            "agm_branch_get",
            json!({"branches_file": "secrets.txt", "entry": "feat/x"}),
        );
        assert!(err_text(&r).contains("BRANCHES.md"));
    });
}

#[test]
fn unknown_argument_keys_are_rejected() {
    with_ctx(|ctx| {
        let r = call(ctx, "agm_ps", json!({"bogus": 1}));
        assert!(err_text(&r).contains("bogus"));
        let r = call(
            ctx,
            "agm_send",
            json!({"to": "user", "kind": "GIAO", "text": "x", "from": "user"}),
        );
        assert!(err_text(&r).contains("from"));
        for tool in ["agm_workflow_submit", "agm_workflow_status"] {
            let r = call(ctx, tool, json!({"bogus": 1}));
            assert!(err_text(&r).contains("bogus"));
        }
        assert!(ctx.store.inbox(false).unwrap().is_empty());
    });
}

#[test]
fn caller_terminal_user_is_never_used_as_sender() {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc::default();
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path: std::path::PathBuf::from("providers.toml"),
        caller_terminal: Some("User".into()),
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    let r = call(
        &ctx,
        "agm_send",
        json!({"to": "user", "kind": "REPORT", "text": "x"}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["from"], "agent");
    let items = store.inbox(true).unwrap();
    assert_eq!(items[0].terminal.as_deref(), Some("agent"));
}

#[test]
fn branch_update_without_terminal_logs_actor_agent() {
    with_ctx(|ctx| {
        let dir = std::env::temp_dir().join(format!("agm-mcp-la-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("BRANCHES.md");
        std::fs::write(&file, "").unwrap();
        let r = call(
            ctx,
            "agm_branch_update",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x", "fields": {"status": "wip"}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let actor: String = ctx
            .store
            .conn()
            .query_row(
                "SELECT actor FROM actions WHERE kind = 'branch'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actor, "agent");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn branch_tools_reject_relative_path_and_update_rejects_missing_file() {
    with_ctx(|ctx| {
        for (n, a) in [
            (
                "agm_branch_get",
                json!({"branches_file": "BRANCHES.md", "entry": "feat/x"}),
            ),
            (
                "agm_branch_update",
                json!({"branches_file": "BRANCHES.md", "entry": "feat/x", "fields": {"status": "wip"}}),
            ),
        ] {
            let r = call(ctx, n, a);
            assert_eq!(r["result"]["isError"], true, "{r}");
            assert!(err_text(&r).contains("branches_file"), "{r}");
        }
        let dir = std::env::temp_dir().join(format!("agm-mcp-miss-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("BRANCHES.md");
        let r = call(
            ctx,
            "agm_branch_update",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x", "fields": {"status": "wip"}}),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        assert!(!file.exists());
        let r = call(
            ctx,
            "agm_branch_get",
            json!({"branches_file": file.to_string_lossy(), "entry": "feat/x"}),
        );
        assert_eq!(r["result"]["structuredContent"]["found"], false, "{r}");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn send_failed_delivery_is_tool_error() {
    let store = Store::open_in_memory().unwrap();
    let hc = FakeHc {
        fail_send: true,
        ..Default::default()
    };
    let git = FakeGit;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &git,
        cfg_path: std::path::PathBuf::from("providers.toml"),
        caller_terminal: None,
        clock: || 0,
        role: None,
        skills_allow: None,
    };
    live_term(&store, "t1", "live", None);
    let r = call(
        &ctx,
        "agm_send",
        json!({"to": "t1", "kind": "ASSIGN", "text": "x"}),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(err_text(&r).contains("refused"), "{r}");
}

#[test]
fn serve_answers_last_line_without_trailing_newline() {
    with_ctx(|ctx| {
        let input = "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}";
        let mut out = Vec::new();
        serve(ctx, input.as_bytes(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let v: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(v["id"], 3);
    });
}

#[test]
fn serve_handles_crlf_lines() {
    with_ctx(|ctx| {
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\r\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\r\n";
        let mut out = Vec::new();
        serve(ctx, input.as_bytes(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["id"], 2);
        assert!(lines[0].get("error").is_none());
    });
}

#[test]
fn mcp_spawn_refused_by_provider_block() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg_path = dir.path().join("providers.toml");
    fs::write(
        &cfg_path,
        "[templates.worker-mid]\nprovider = \"opencode-go\"\n",
    )?;
    with_ctx_hc_role_at(cfg_path, None, None, |ctx, hc| -> Result<()> {
        seed_provider_block(ctx.store, (ctx.clock)())?;
        let r = call(
            ctx,
            "agm_spawn",
            json!({"template":"worker-mid","task":"abc"}),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        let reason = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(reason.contains(PROVIDER_SCOPE), "{reason}");
        assert!(hc.calls.borrow().is_empty());
        assert!(ctx.store.terminals(false)?.is_empty());
        Ok(())
    })
}

#[test]
fn mcp_spawn_refuses_busy_machine_without_creating_terminal() -> Result<()> {
    let store = Store::open_in_memory()?;
    let hc = FakeHc::default();
    hc.health.borrow_mut().busy.push("ram 99% > 95%".into());
    let dir = tempfile::tempdir()?;
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &FakeGit,
        cfg_path: dir.path().join("providers.toml"),
        caller_terminal: None,
        role: None,
        clock: || 1,
        skills_allow: None,
    };
    let r = call(
        &ctx,
        "agm_spawn",
        json!({"template":"worker-mid","task":"abc","ignore_health":true}),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("ignore_health")
    );
    let r = call(
        &ctx,
        "agm_spawn",
        json!({"template":"worker-mid","task":"abc"}),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert_eq!(
        r["result"]["content"][0]["text"],
        "machine busy: ram 99% > 95%"
    );
    assert!(hc.calls.borrow().is_empty());
    assert!(store.terminals(false)?.is_empty());
    let count: i64 = store.conn().query_row(
        "SELECT COUNT(*) FROM actions WHERE kind = 'spawn_busy' AND ok = 0",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(count, 1);
    Ok(())
}

#[test]
fn mcp_quota_hides_disabled_provider_immediately_after_toml_update() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg_path = dir.path().join("providers.toml");
    std::fs::write(
        &cfg_path,
        "[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\ntools = [\"agy\", \"codex\"]\n",
    )?;
    let store = Store::open_in_memory()?;
    let now_ms = 1_800_000_000_000_i64;
    let resets = now_ms / 1000 + 3600;
    for provider in ["codex", "codex@wsl", "opencode-go"] {
        store.insert_quota(&agmag::model::QuotaSnapshot {
            provider: provider.into(),
            ts_ms: now_ms - 60_000,
            windows: vec![agmag::model::QuotaWindow {
                window_minutes: 300,
                used_percent: 20.0,
                resets_at_s: resets,
            }],
        })?;
    }
    let hc = common::FakeHc::default();
    let ctx = McpCtx {
        store: &store,
        hc: &hc,
        git: &FakeGit,
        cfg_path: cfg_path.clone(),
        caller_terminal: None,
        role: None,
        skills_allow: None,
        clock: || 1_800_000_000_000,
    };

    let providers = |r: &Value| -> Vec<String> {
        r["result"]["structuredContent"]["quota"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["provider"].as_str().unwrap().to_string())
            .collect()
    };

    assert_eq!(
        providers(&call(&ctx, "agm_quota", json!({}))),
        vec!["codex", "codex@wsl", "opencode-go"]
    );

    agmag::config::set_quota_disabled(&cfg_path, "opencode-go", true)?;
    agmag::config::set_quota_disabled(&cfg_path, "codex@wsl", true)?;
    assert_eq!(
        providers(&call(&ctx, "agm_quota", json!({}))),
        vec!["codex"]
    );

    agmag::config::set_quota_disabled(&cfg_path, "codex@wsl", false)?;
    assert_eq!(
        providers(&call(&ctx, "agm_quota", json!({}))),
        vec!["codex", "codex@wsl"]
    );
    Ok(())
}
