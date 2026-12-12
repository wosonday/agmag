//! Máy chủ MCP qua stdio: JSON-RPC 2.0, mỗi dòng một thông điệp. Đồng bộ, không tokio.
//! Không in gì ra stdout ngoài writer của `serve`; log (nếu có) ra stderr.
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::Result;
use serde_json::{Value, json};

use crate::config::Config;
use crate::git::Git;
use crate::hc::Hc;
use crate::skills::{self, ResourceError};
use crate::store::Store;

pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub struct McpCtx<'a> {
    pub store: &'a Store,
    pub hc: &'a dyn Hc,
    pub git: &'a dyn Git,
    pub cfg_path: PathBuf,
    pub caller_terminal: Option<String>,
    pub clock: fn() -> i64,
    pub role: Option<String>,
    pub skills_allow: Option<BTreeSet<String>>,
}

/// Role bị hạn chế: chỉ thấy và gọi được `RESTRICTED_TOOLS`.
pub const RESTRICTED_ROLES: [&str; 4] = ["worker", "explore", "auditor", "audit"];
pub const RESTRICTED_TOOLS: [&str; 3] = ["agm_send", "agm_quota", "agm_branch_get"];

/// Lỗi khi chạy tool: tên lạ (→ lỗi JSON-RPC) hoặc tool chạy thất bại (→ isError).
enum ToolError {
    Unknown,
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for ToolError {
    fn from(e: anyhow::Error) -> Self {
        ToolError::Failed(e)
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

/// Kinds `agm_send` accepts: English first, then the legacy Vietnamese aliases, so schema-validating
/// clients do not reject the aliases the description promises.
fn send_kind_enum() -> Vec<&'static str> {
    let legacy = crate::actions::LEGACY_KINDS.map(|(_, vi)| vi);
    crate::actions::KINDS.into_iter().chain(legacy).collect()
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "agm_send",
            "Send a message to a terminal or address the user with to=\"user\". Inside a headless run, to=\"parent\" records a message to the orchestrator, and only QUESTION or BLOCKED messages to the user open inbox items. Kinds: ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL (Vietnamese codes of agm < 0.9 are also accepted).",
            json!({
                "to": {"type": "string"},
                "kind": {"type": "string", "enum": send_kind_enum()},
                "task": {"type": "string"},
                "text": {"type": "string"},
            }),
            &["to", "kind", "text"],
        ),
        tool(
            "agm_inbox",
            "List inbox items (open only unless all=true).",
            json!({"all": {"type": "boolean"}}),
            &[],
        ),
        tool(
            "agm_ps",
            "List terminals (live only unless all=true).",
            json!({"all": {"type": "boolean"}}),
            &[],
        ),
        tool(
            "agm_quota",
            "Show provider quota from the DB; with task, also the task's token total.",
            json!({"task": {"type": "string"}}),
            &[],
        ),
        tool(
            "agm_spawn",
            "Spawn a new terminal from a template for a task (respects max_workers and the task budget).",
            json!({
                "template": {"type": "string"},
                "account": {"type": "string"},
                "task": {"type": "string"},
                "role": {"type": "string"},
                "name": {"type": "string"},
                "cwd": {"type": "string"},
                "text": {"type": "string"},
            }),
            &["template", "task"],
        ),
        tool(
            "agm_branch_get",
            "Read one entry's fields from a BRANCHES.md file.",
            json!({"branches_file": {"type": "string", "description": "absolute path to BRANCHES.md"}, "entry": {"type": "string"}}),
            &["branches_file", "entry"],
        ),
        tool(
            "agm_branch_update",
            "Update (or create) one entry in an existing BRANCHES.md file under a lock; refused for worker terminals.",
            json!({
                "branches_file": {"type": "string", "description": "absolute path to BRANCHES.md"},
                "entry": {"type": "string"},
                "fields": {"type": "object", "additionalProperties": {"type": "string"}},
                "worktree": {"type": "string"},
            }),
            &["branches_file", "entry", "fields"],
        ),
        tool(
            "agm_approval_check",
            "Check whether an action may be auto-approved for a lane/task (hard-prohibited, global whitelist, or an active grant). Read-only: decision, action, lane, task, source.",
            json!({
                "action": {"type": "string"},
                "lane": {"type": "string"},
                "task": {"type": "string"},
            }),
            &["action"],
        ),
        tool(
            "agm_workflow_submit",
            "Queue a workflow for the daemon. Worker terminals may not submit workflows.",
            json!({
                "task_id": {"type": "string"},
                "repo_cwd": {"type": "string", "description": "absolute path to the main checkout"},
                "task_file": {"type": "string"},
                "gate_cmd": {"type": "string"},
                "branch_entry": {"type": "string"},
                "tier": {"type": "string"},
                "manager": {"type": "string"},
            }),
            &["task_id", "repo_cwd"],
        ),
        tool(
            "agm_workflow_status",
            "List active workflow runs, or show one run by task ID.",
            json!({"task_id": {"type": "string"}}),
            &[],
        ),
    ]
}

/// Lấy tham số tùy chọn kiểu bool; sai kiểu → lỗi nêu tên tham số.
fn opt_bool(args: &Value, key: &str) -> Result<bool, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(anyhow::anyhow!("Tham số `{key}` phải là boolean").into()),
    }
}

fn opt_str<'v>(args: &'v Value, key: &str) -> Result<Option<&'v str>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(anyhow::anyhow!("Tham số `{key}` phải là chuỗi").into()),
    }
}

fn req_str<'v>(args: &'v Value, key: &str) -> Result<&'v str, ToolError> {
    opt_str(args, key)?.ok_or_else(|| anyhow::anyhow!("Thiếu tham số bắt buộc `{key}`").into())
}

/// Danh tính người gọi MCP: terminal gọi, hoặc "agent" nếu thiếu/rỗng/"user" (không bao giờ giả danh người dùng).
fn mcp_actor<'a>(ctx: &'a McpCtx) -> &'a str {
    match ctx.caller_terminal.as_deref().map(str::trim) {
        Some(t) if !t.is_empty() && !t.eq_ignore_ascii_case("user") => t,
        _ => "agent",
    }
}

fn normalize_role(role: &str) -> Option<String> {
    let role = role.trim().to_ascii_lowercase();
    (!role.is_empty()).then_some(role)
}

/// Cờ `--role` hoặc role của terminal gọi; role bị hạn chế nào cũng thắng (cờ không nới quyền).
/// Lỗi đọc store → fail-closed với role "unknown".
pub fn restricted_role(ctx: &McpCtx) -> Option<String> {
    if let Some(role) = ctx.role.as_deref().and_then(normalize_role)
        && RESTRICTED_ROLES.contains(&role.as_str())
    {
        return Some(role);
    }
    let terminal = ctx.caller_terminal.as_deref()?.trim();
    if terminal.is_empty() {
        return None;
    }
    match ctx.store.terminal(terminal) {
        Ok(row) => {
            let role = row
                .and_then(|row| row.role.or_else(|| row.labels.get("agm.role").cloned()))
                .and_then(|role| normalize_role(&role))?;
            RESTRICTED_ROLES.contains(&role.as_str()).then_some(role)
        }
        Err(_) => Some("unknown".into()),
    }
}

fn refuse_worker(ctx: &McpCtx, what: &str) -> Result<(), ToolError> {
    if let Some(terminal) = ctx.caller_terminal.as_deref().map(str::trim)
        && !terminal.is_empty()
        && let Some(row) = ctx.store.terminal(terminal)?
        && row
            .role
            .as_deref()
            .is_some_and(|role| role.trim().eq_ignore_ascii_case("worker"))
    {
        return Err(anyhow::anyhow!("workers may not {what}").into());
    }
    Ok(())
}

/// `branches_file` phải là đường dẫn tuyệt đối (cwd của máy chủ MCP không đáng tin).
fn abs_branches_file(file: &str) -> Result<PathBuf, ToolError> {
    let p = PathBuf::from(file);
    if !p.is_absolute() {
        return Err(anyhow::anyhow!(
            "Tham số `branches_file` phải là đường dẫn tuyệt đối tới BRANCHES.md (nhận {file})"
        )
        .into());
    }
    Ok(p)
}

/// Từ chối khóa tham số không có trong schema của tool (additionalProperties: false).
fn reject_unknown_keys(name: &str, args: &Value) -> Result<(), ToolError> {
    let Some(def) = tool_definitions().into_iter().find(|t| t["name"] == name) else {
        return Err(ToolError::Unknown);
    };
    let props = &def["inputSchema"]["properties"];
    if let Some(obj) = args.as_object() {
        for key in obj.keys() {
            if props.get(key).is_none() {
                return Err(anyhow::anyhow!("Tham số lạ `{key}` cho tool {name}").into());
            }
        }
    }
    Ok(())
}

/// Nhánh cho từng tool.
fn call_tool(ctx: &McpCtx, name: &str, args: &Value) -> Result<Value, ToolError> {
    reject_unknown_keys(name, args)?;
    match name {
        "agm_send" => {
            let to = req_str(args, "to")?;
            let kind = req_str(args, "kind")?;
            let task = opt_str(args, "task")?;
            let text = req_str(args, "text")?;
            // Người gửi luôn là terminal gọi hoặc "agent"; không bao giờ là "user".
            let from = mcp_actor(ctx);
            let now = (ctx.clock)();
            let row = crate::actions::send(ctx.store, ctx.hc, from, to, kind, task, text, now)?;
            if row.status == "failed" {
                // Giống CLI: gửi thất bại thì báo lỗi, không báo thành công.
                return Err(anyhow::anyhow!(
                    "gửi tới {to} thất bại: {}",
                    row.detail.as_deref().unwrap_or("không rõ lý do")
                )
                .into());
            }
            Ok(serde_json::to_value(row).map_err(anyhow::Error::from)?)
        }
        "agm_spawn" => {
            let req = crate::actions::SpawnReq {
                account: opt_str(args, "account")?.map(String::from),
                template: req_str(args, "template")?.into(),
                task: req_str(args, "task")?.into(),
                role: opt_str(args, "role")?.unwrap_or("worker").into(),
                name: opt_str(args, "name")?.map(String::from),
                cwd: opt_str(args, "cwd")?.map(String::from),
                text: opt_str(args, "text")?
                    .map(String::from)
                    .into_iter()
                    .collect(),
            };
            let cfg = crate::config::Config::load(&ctx.cfg_path)?;
            let caller = crate::actions::Caller::Agent(Some(mcp_actor(ctx).into()));
            let result = crate::actions::spawn_as(
                ctx.store,
                ctx.hc,
                &cfg,
                &req,
                &caller,
                false,
                (ctx.clock)(),
            )?;
            if result.warnings.is_empty() {
                Ok(json!({"address": result.address}))
            } else {
                Ok(json!({"address": result.address, "warnings": result.warnings}))
            }
        }
        "agm_branch_update" => {
            let file = abs_branches_file(req_str(args, "branches_file")?)?;
            let entry = req_str(args, "entry")?;
            let Some(Value::Object(map)) = args.get("fields") else {
                return Err(anyhow::anyhow!("Tham số `fields` phải là object").into());
            };
            let mut fields = Vec::new();
            for (k, v) in map {
                let Value::String(s) = v else {
                    return Err(anyhow::anyhow!("Trường `{k}` trong `fields` phải là chuỗi").into());
                };
                fields.push((k.clone(), s.clone()));
            }
            let req = crate::branches::BranchUpdate {
                file,
                entry: entry.into(),
                fields,
                worktree: opt_str(args, "worktree")?.map(String::from),
            };
            let out = crate::branches::update(
                &crate::config::Config::load(&ctx.cfg_path)?,
                ctx.store,
                ctx.git,
                Some(mcp_actor(ctx)),
                &req,
                crate::branches::LOCK_TIMEOUT,
                (ctx.clock)(),
            )?;
            Ok(serde_json::to_value(out).map_err(anyhow::Error::from)?)
        }
        "agm_approval_check" => {
            let action = req_str(args, "action")?;
            let lane = opt_str(args, "lane")?;
            let task = opt_str(args, "task")?;
            let cfg = crate::config::Config::load(&ctx.cfg_path)?;
            let decision =
                crate::actions::decide(ctx.store, &cfg, action, lane, task, (ctx.clock)())?;
            let (action, lane, task) = (
                crate::actions::normalize_action(action),
                lane.map(crate::actions::normalize_key),
                task.map(crate::actions::normalize_key),
            );
            Ok(decision.to_json(&action, lane.as_deref(), task.as_deref()))
        }
        "agm_workflow_submit" => {
            refuse_worker(ctx, "submit workflows")?;
            let actor = mcp_actor(ctx);
            let req = crate::workflow::SubmitReq {
                task_id: req_str(args, "task_id")?.into(),
                repo_cwd: req_str(args, "repo_cwd")?.into(),
                task_file: opt_str(args, "task_file")?.map(String::from),
                gate: opt_str(args, "gate_cmd")?.map(String::from),
                branch_entry: opt_str(args, "branch_entry")?.map(String::from),
                tier: opt_str(args, "tier")?.map(String::from),
                manager: opt_str(args, "manager")?
                    .or((actor != "agent").then_some(actor))
                    .map(String::from),
                ..Default::default()
            };
            let cfg = crate::config::Config::load(&ctx.cfg_path)?;
            let run = crate::workflow::submit_with_hc(
                ctx.store,
                &cfg,
                Some(ctx.hc),
                ctx.git,
                &req,
                &crate::actions::Caller::Agent(ctx.caller_terminal.clone()),
                actor,
                (ctx.clock)(),
            )?;
            Ok(serde_json::to_value(run).map_err(anyhow::Error::from)?)
        }
        "agm_workflow_status" => {
            let runs = match opt_str(args, "task_id")? {
                Some(id) => {
                    let run = ctx
                        .store
                        .task_run(id)?
                        .ok_or_else(|| anyhow::anyhow!("unknown workflow task_id: {id}"))?;
                    vec![run]
                }
                None => ctx.store.task_runs(true)?,
            };
            Ok(json!({"runs": runs}))
        }
        "agm_ps" => {
            let all = opt_bool(args, "all")?;
            Ok(json!({"terminals": ctx.store.terminals(!all)?}))
        }
        "agm_inbox" => {
            let all = opt_bool(args, "all")?;
            Ok(json!({"items": ctx.store.inbox(!all)?}))
        }
        "agm_quota" => {
            let task = opt_str(args, "task")?;
            let cfg = crate::config::Config::load(&ctx.cfg_path)?;
            let quota = crate::report::quota_with_config(ctx.store, &cfg, (ctx.clock)() / 1000)?;
            let task = match task {
                Some(t) => json!({"id": t, "tokens": crate::policy::task_tokens(ctx.store, t)?}),
                None => Value::Null,
            };
            Ok(json!({"quota": quota, "task": task}))
        }
        "agm_branch_get" => {
            let file = abs_branches_file(req_str(args, "branches_file")?)?;
            let entry = req_str(args, "entry")?;
            if file.file_name().and_then(|n| n.to_str()) != Some("BRANCHES.md") {
                return Err(anyhow::anyhow!(
                    "chỉ được đọc tệp tên BRANCHES.md (nhận {})",
                    file.display()
                )
                .into());
            }
            let got = crate::branches::get(&file, entry)?;
            Ok(json!({
                "entry": entry,
                "found": got.is_some(),
                "fields": got.unwrap_or_default(),
            }))
        }
        _ => Err(ToolError::Unknown),
    }
}

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn err(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

/// Gói kết quả tools/call ở một chỗ duy nhất.
fn tools_call(ctx: &McpCtx, id: &Value, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    // Kiểm tra role trước khi đọc tham số: lời gọi bị từ chối không đụng hc, git, file hay actions.
    if tool_definitions().iter().any(|t| t["name"] == name)
        && let Some(role) = restricted_role(ctx)
        && !RESTRICTED_TOOLS.contains(&name)
    {
        let detail = format!("role={role}");
        if let Err(error) = ctx.store.log_action(
            mcp_actor(ctx),
            "mcp_denied",
            name,
            &detail,
            false,
            (ctx.clock)(),
        ) {
            return err(id, -32603, &format!("{error:#}"));
        }
        return err(
            id,
            -32602,
            &format!("tool not available for role {role}: {name}"),
        );
    }
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);
    match call_tool(ctx, name, args) {
        Ok(v) => {
            let text = serde_json::to_string_pretty(&v).unwrap_or_default();
            ok(
                id,
                json!({"content":[{"type":"text","text":text}],"structuredContent":v,"isError":false}),
            )
        }
        Err(ToolError::Unknown) => err(id, -32602, &format!("unknown tool: {name}")),
        Err(ToolError::Failed(e)) => ok(
            id,
            json!({"content":[{"type":"text","text":format!("{e:#}")}],"isError":true}),
        ),
    }
}

#[derive(Debug, thiserror::Error)]
#[error("unknown skill: {0:?}")]
pub struct UnknownSkill(String);

/// Validates the requested skill names and includes the worker protocol for restricted roles.
pub fn allowed_skills(
    requested: &[String],
    restricted: bool,
    catalog: &skills::Catalog,
) -> Result<BTreeSet<String>> {
    let mut allowed = BTreeSet::new();
    for name in requested {
        if !catalog.skills.iter().any(|skill| &skill.name == name) {
            return Err(UnknownSkill(name.clone()).into());
        }
        allowed.insert(name.clone());
    }
    if restricted {
        allowed.insert("agm-worker-protocol".into());
    }
    Ok(allowed)
}

fn with_skill_catalog(
    ctx: &McpCtx,
    id: &Value,
    respond: impl FnOnce(&skills::Catalog) -> Value,
) -> Value {
    match Config::load(&ctx.cfg_path) {
        Ok(cfg) => {
            let mut catalog = skills::catalog(&cfg.skills);
            if let Some(allowed) = &ctx.skills_allow {
                catalog.skills.retain(|skill| allowed.contains(&skill.name));
            }
            respond(&catalog)
        }
        Err(error) => err(id, -32603, &format!("{error:#}")),
    }
}

fn prompts_list(ctx: &McpCtx, id: &Value) -> Value {
    with_skill_catalog(ctx, id, |catalog| {
        let prompts: Vec<_> = catalog
            .skills
            .iter()
            .map(|skill| {
                json!({
                    "name": skill.name,
                    "description": skills::short_description(&skill.description),
                    "arguments": [{
                        "name": "request",
                        "description": "What to apply the skill to (optional)",
                        "required": false,
                    }],
                })
            })
            .collect();
        ok(id, json!({"prompts": prompts}))
    })
}

fn prompts_get(ctx: &McpCtx, id: &Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return err(id, -32602, "name must be a string");
    };
    let request = match params.get("arguments") {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => {
            let mut request = None;
            for (key, value) in map {
                if key != "request" {
                    return err(id, -32602, &format!("unknown prompt argument: {key}"));
                }
                let Value::String(text) = value else {
                    return err(
                        id,
                        -32602,
                        &format!("prompt argument {key} must be a string"),
                    );
                };
                request = Some(text.as_str());
            }
            request
        }
        Some(_) => return err(id, -32602, "arguments must be an object"),
    };
    with_skill_catalog(ctx, id, |catalog| {
        // Catalog membership is checked before any skill file is read.
        let Some(skill) = catalog.skills.iter().find(|skill| skill.name == name) else {
            return err(id, -32602, &format!("unknown prompt: {name}"));
        };
        let uri = format!("skill://{name}/SKILL.md");
        match skills::read_resource(catalog, &uri) {
            Ok(content) => {
                let mut text = format!("Apply the skill \"{name}\"");
                if let Some(request) = request.filter(|request| !request.is_empty()) {
                    text.push_str(&format!(" to: {request}"));
                }
                text.push_str(".\n\n");
                text.push_str(&content.text);
                ok(
                    id,
                    json!({
                        "description": skills::short_description(&skill.description),
                        "messages": [{"role": "user", "content": {"type": "text", "text": text}}],
                    }),
                )
            }
            Err(ResourceError::Invalid(message)) => err(id, -32602, &message),
            Err(ResourceError::NotFound(_)) => {
                err(id, -32002, &format!("resource not found: {uri}"))
            }
            Err(ResourceError::Io(message)) => err(id, -32603, &message),
        }
    })
}

fn resources_read(ctx: &McpCtx, id: &Value, params: &Value) -> Value {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return err(id, -32602, "uri must be a string");
    };
    // Reject malformed requests before loading config or scanning any skill roots.
    if let Err(error) = skills::parse_uri(uri) {
        return err(id, -32602, &error.to_string());
    }
    with_skill_catalog(ctx, id, |catalog| {
        match skills::read_resource(catalog, uri) {
            Ok(content) => ok(
                id,
                json!({"contents": [{
                    "uri": content.uri,
                    "mimeType": content.mime_type,
                    "text": content.text,
                }]}),
            ),
            Err(ResourceError::Invalid(message)) => err(id, -32602, &message),
            Err(ResourceError::NotFound(_)) => {
                err(id, -32002, &format!("resource not found: {uri}"))
            }
            Err(ResourceError::Io(message)) => err(id, -32603, &message),
        }
    })
}

pub fn handle_message(ctx: &McpCtx, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let run_caller = ctx
        .caller_terminal
        .as_deref()
        .is_some_and(|party| party.starts_with("run:"));
    Some(match method {
        "initialize" => {
            let want = params.get("protocolVersion").and_then(Value::as_str);
            let ver = want
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            let mut capabilities = json!({
                "tools": {"listChanged": false},
                "resources": {"subscribe": false, "listChanged": false},
            });
            if !run_caller {
                capabilities["prompts"] = json!({"listChanged": false});
            }
            ok(
                id,
                json!({
                    "protocolVersion": ver,
                    "capabilities": capabilities,
                    "serverInfo": {"name": "agm", "version": env!("CARGO_PKG_VERSION")},
                }),
            )
        }
        "ping" => ok(id, json!({})),
        "tools/list" => {
            let mut tools = tool_definitions();
            if restricted_role(ctx).is_some() {
                tools.retain(|t| {
                    t["name"]
                        .as_str()
                        .is_some_and(|name| RESTRICTED_TOOLS.contains(&name))
                });
            }
            ok(id, json!({"tools": tools}))
        }
        "tools/call" => tools_call(ctx, id, &params),
        "resources/list" => with_skill_catalog(ctx, id, |catalog| {
            ok(id, json!({"resources": skills::list_resources(catalog)}))
        }),
        "resources/templates/list" => with_skill_catalog(ctx, id, |_| {
            ok(
                id,
                json!({"resourceTemplates": [
                    {
                        "uriTemplate": "skill://{name}/SKILL.md",
                        "name": "skill",
                        "mimeType": "text/markdown",
                    },
                    {
                        "uriTemplate": "skill://{name}/references/{path}",
                        "name": "skill-reference",
                    },
                ]}),
            )
        }),
        "resources/read" => resources_read(ctx, id, &params),
        "prompts/list" if !run_caller => prompts_list(ctx, id),
        "prompts/get" if !run_caller => prompts_get(ctx, id, &params),
        _ => err(id, -32601, &format!("method not found: {method}")),
    })
}

fn write_line(output: &mut impl Write, v: &Value) -> Result<()> {
    writeln!(output, "{v}")?;
    output.flush()?;
    Ok(())
}

pub fn serve(ctx: &McpCtx, mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        let reply = match std::str::from_utf8(&buf) {
            Err(e) => Some(err(&Value::Null, -32700, &format!("parse error: {e}"))),
            Ok(line) if line.trim().is_empty() => continue,
            Ok(line) => match serde_json::from_str::<Value>(line) {
                Err(e) => Some(err(&Value::Null, -32700, &format!("parse error: {e}"))),
                Ok(Value::Array(_)) => Some(err(&Value::Null, -32600, "batch not supported")),
                Ok(msg @ Value::Object(_)) => handle_message(ctx, &msg),
                Ok(_) => Some(err(&Value::Null, -32600, "invalid request")),
            },
        };
        if let Some(r) = reply {
            write_line(&mut output, &r)?;
        }
    }
    Ok(())
}
