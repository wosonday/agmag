# Phase 2 review fixes — Task 1

MCP and agent CLI workflow submissions now require a full whitespace-normalized match against `default_gate` or `gate_allow`. The engine rejects unmatched commands before writing a run and stores the configured command spelling for approved agent submissions. Interactive users can still submit custom gates. Both READMEs document the setting.

Test-first coverage checks MCP refusals for explicit, `gate:`, and `verify:` commands with no run created, configured and default gate acceptance, non-TTY CLI refusal, interactive caller acceptance at the CLI handler, and compatibility with older config.

`cargo fmt`, `cargo fmt --check`, and offline Clippy with warnings denied passed. Offline tests passed (891). Four existing tests that deliberately terminate subprocesses were filtered out under the no-kill instruction. Tracked line endings were verified.
