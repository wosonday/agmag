verdict: PASS
sha: b8d1a57

## Blocker
None.

## Should fix
- [src/branches.rs:717-730](file:///D:/Project/agmag.wt/review-t3/src/branches.rs#L717-L730) & [src/branches.rs:574-581](file:///D:/Project/agmag.wt/review-t3/src/branches.rs#L574-L581): `store.task_runs(false)` includes `cancelled` runs and requires `review=` to match *every* matching run's `review_ref`; if a cancelled or prior run with a different `task_id` targeted the same `branch_entry` with a different `review_ref`, `ready` is permanently blocked. Consider filtering out `cancelled` runs (or checking only the latest matching run) and skipping the DB query when `!cfg.require_verdict`.
- [src/branches.rs:449-458](file:///D:/Project/agmag.wt/review-t3/src/branches.rs#L449-L458): `review_tag` only strips `*` once after `:`, so bold-key + bold-value like `**Verdict:** **PASS**` (or `**Verdict:** **FAIL**` followed by `verdict: PASS`) leaves `**` on the value and fails to match; trimming `['*', ' ', '\t']` or stripping `*` again handles it.
- [src/branches.rs:497-505](file:///D:/Project/agmag.wt/review-t3/src/branches.rs#L497-L505): `class:` slices up to the first char outside `[a-z0-9-]` without checking a trailing word/token boundary, so `class: spec_extra` or `class: spec/foo` matches `"spec"` (same as upstream `CLASS_RE`, but tightening prevents prefix false-accepts).
- [docs/AGM-0.4.0-GUIDE.md:264](file:///D:/Project/agmag.wt/review-t3/docs/AGM-0.4.0-GUIDE.md#L264): stale note still says `không chứng minh review **ĐẠT** (verdict không được đọc)`, contradicting lines 238–244 immediately above it.

## Not verified
- Compilation, formatting, lint, and test execution (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline`) — shell commands disallowed.
- `git diff f26b033..b8d1a57` completeness (e.g. any files outside the listed review set, `Cargo.toml` dependency diff, and `git ls-files --eol` line-ending check) — shell/git commands disallowed.
