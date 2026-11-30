# Phase 4 — Task 10: MCP prompts

## Changed
- `src/mcp.rs`: `initialize` advertises `prompts: {listChanged: false}`; new `prompts/list` arm (catalog skills, built-ins included, sorted, each with optional `request` argument) and `prompts/get` via private `prompts_get`, returning one user text message prefixed with `Apply the skill "<name>"...`. Name/argument validation returns `-32602` before any skill file read; `read_resource` errors map as in `resources/read`; config errors are `-32603`. Prompts are open to restricted roles.

## Tests added (`tests/mcp_test.rs`)
`initialize_advertises_prompts`, `prompts_list_has_catalog_skills`, `prompts_get_returns_skill_text`, `prompts_get_errors` (incl. directory outside roots), `prompts_with_broken_config_is_internal_error`, `prompts_open_to_restricted_roles`.

## Gates
`cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass; mcp_test 70 passed; no docs edited; tool list unchanged (10).
