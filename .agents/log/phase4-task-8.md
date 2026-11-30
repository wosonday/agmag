# Phase 4 Task 8 — Percent-decoding of `skill://` URIs

Changed `src/skills.rs`: `parse_uri` splits the raw name/path at the first `/`, decodes each component with the new private `decode_segment` (upper/lowercase `%XX`, UTF-8 required), then re-validates the decoded text (no `/`, `\`, `:`, `?`, `#`, NUL, control chars, empty, `.` or `..`) before building `SkillUri::File`. The decoded name must still pass `valid_skill_name`; `skill://index.json` is matched first. No filesystem access in `parse_uri`; `ResourceContent.uri` still echoes the request.

Tests added (written first, observed failing): `skills_test::parse_uri_decodes_percent_escapes`, `parse_uri_rejects_bad_escapes`, `read_decoded_reference`; `mcp_test::resources_read_decoded_reference`. The Phase 3 traversal test is unchanged and still green.

Gates: `cargo fmt` clean; `cargo clippy --offline --all-targets -- -D warnings` clean; `cargo test --offline` all green (0 failures).
