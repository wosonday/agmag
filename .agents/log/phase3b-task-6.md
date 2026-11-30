# Phase 3b Task 6 — role-filtered MCP

Changed `src/mcp.rs`: `McpCtx.role`, `RESTRICTED_ROLES`, `RESTRICTED_TOOLS`, `restricted_role`
(flag role wins only when restricted; DB `role`/`labels["agm.role"]` otherwise; flag never widens;
store error fails closed as `unknown`), `tools/list` allowlist filtering, and a `tools/call` denial
before argument parsing (`-32602`, one `mcp_denied` action row, no other side effects). Unknown tool
names keep `unknown tool: <name>`. `src/main.rs` (CRLF): `agm mcp --role <R>` wired into `McpCtx`.

Tests (`tests/mcp_test.rs`): all `McpCtx` literals gained `role: None`; added flag allowlist, denied
spawn/branch-update/workflow-submit side-effect checks, DB role via column and label, flag-cannot-widen,
normalization, audit/explore, store-error fail-closed, resources + send/quota still working, unknown-tool
message, worker no-kill variant. Two existing worker tests now expect `-32602`. `tests/cli_test.rs`:
`cli_mcp_help_mentions_role`.

Gates: fmt, clippy `-D warnings`, full `cargo test` all green.
