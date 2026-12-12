# Independent technical support for agy — three reproduced safety issues

Date: 2026-11-19. Author: OpenCode / GPT-6.1 Sol.

This is assistance to the ongoing implementation, not an Opus Reviewer approval or release decision. Line numbers refer to the source snapshot inspected while agy was working; recheck against the latest edits.

## Reproduction

Source copied without modifying agy's tree:
`C:/Users/thanh/AppData/Local/Temp/opencode/agy-support-21ea4542818343bc8f72c07935205873`

Reproducer: `tests/support_safety_test.rs` in that directory.

Command:
```powershell
cargo test --offline --test support_safety_test -- --nocapture
```

Result: **0 passed / 3 failed**. These are expected failures demonstrating the issues below. Every terminal operation uses a mock; no real agent was stopped or sent handoff instructions.

## 1. High — cleanup kills the old session without verifying the successor is still alive

Location: `D:/Project/agmag/src/actions.rs:419-446`, `execute_cleanup_batch`.

Scenario: selection snapshot and SQLite say successor `t2` is linked and live. It exits before confirmation, but its event has not reached SQLite. `new_ok` only checks SQLite, and execution calls `hc.get` only for the old terminal. The old session can therefore be killed when the supposed replacement is already dead.

Reproducer: `cleanup_must_preserve_old_when_successor_has_exited_but_db_is_stale`.

Observed calls:
```text
["get t1", "get t1", "kill t1"]
```
No `get t2` occurs, even though the mock would report `t2` as finished.

Suggested fix: immediately before killing a live old terminal, revalidate the frozen `(old_terminal, rotation_id, new_terminal)` relationship, completed rotation, expected app/session identity and successor liveness against `hc.get`; missing/failed/ambiguous checks must skip the item. Add a regression test with stale SQLite successor state.

## 2. High — failed live identity checks do not prevent cleanup killing

Location: `D:/Project/agmag/src/actions.rs:428-446`.

Scenario: `hc.get(old)` fails. `if let Ok(v)` skips its entire identity check and execution falls through to `kill`. Authorization accepts the previously confirmed human caller even when its own hc lookup also fails. A broad batch confirmation does not establish the current program is still the old agent rather than a reused shell.

Reproducer: `cleanup_must_not_kill_when_fresh_app_identity_is_unavailable`.

Observed calls:
```text
["get t1", "get t1", "kill t1"]
```
Both `get` calls returned errors.

Suggested fix: require a successful fresh read and a positively matching expected app for cleanup's live-old branch. On error, absent app, mismatched app or unexpected identity, skip rather than kill. Keep the already-exited database-cleanup branch separate.

## 3. High — stale `done` status authorizes unguarded handoff input after hc lookup failure

Location: `D:/Project/agmag/src/rotation.rs:345-355` (`fresh_idle_status`) and `:385-408`.

Scenario: SQLite still says `done`, but the user has started another turn. `hc.get` fails or returns no usable status. The helper falls back to cached `done`, then sends with `if_idle=false`. Unlike the accepted small get/send race after a successful fresh `done` check, this sends without a fresh check at all.

Reproducer: `handoff_must_not_send_when_live_status_cannot_be_verified`.

Observed calls:
```text
["get t1", "send t1 if_idle=false"]
```
The `get` call returned an error.

Suggested fix: return `None` on missing/failed fresh status; retain pending and retry at a later daemon tick. Never use stale `done` to authorize an unguarded send. Update existing tests whose `FakeHc` supplies no fresh status rather than weakening the production precondition to satisfy those mocks.

## Additional checks to discuss

- `src/ops.rs:334`: `caller(store, yes, ...)` lets a human TTY user pass `cleanup --yes` without typing `y`. Existing stopping rules say Codex/Claude require explicit typed confirmation and `--yes` does not bypass it. Preserve the one-confirmation-per-batch UX, but make it mandatory for live protected/unknown apps. This conflict needs resolving against the user's rules even though the draft plan lists a `--yes` option.
- The approved plan requires Claude successor `link_source == "hook"`, while current `rotation.rs:603` also accepts `"manual"`. Explain/document the deliberate change or restore the approved stricter condition; a link is evidence used to allow cleanup.
- Keep unknown app or worktree/session identity fail-closed during all destructive cleanup checks.
- The earlier English-help task is committed at `0694e7f` (`docs/english-help`). It changes `src/main.rs`, `tests/cli_test.rs` and three tutorials. Do not blindly cherry-pick it over this task's uncommitted overlapping changes; integrate after this implementation stabilizes.

## Snapshot test compilation blocker

Also ran:
```powershell
cargo test --offline --test actions_test --test rotation_test --test launch_test
```
This did not complete: `tests/rotation_test.rs:447` accesses nonexistent `InboxRow.key` (`E0609`). The snapshot has `source: String` and `kind: Option<String>`, not `key`; for the unmanaged notification the predicate should inspect `source == "rotation"` and `kind == Some("unmanaged")`. Please check your latest edits, since the snapshot was copied during ongoing work. This is not evidence that the current live tree or an earlier completed run failed; it is a blocker in this particular copied snapshot.

**Follow-up:** current live `tests/rotation_test.rs:447` has been corrected to `source`/`kind`; the compilation issue above is already addressed. The three safety paths were rechecked in the live source and remain unchanged.

## Delivery status

The guarded delivery did not send because `t34` is blocked on `kind=permission`, `msg="Approve plan"` at turn 34. This assistant has not approved the plan, used `--force`, or injected the report into that permission prompt. User action is required before sending the report safely.

## Requested collaboration

Please check whether the latest edits already address these findings. If not, fix within your owned scope and add the three regression scenarios. Send back a file pointer or reply to OpenCode terminal `t2s` when idle; then provide the final diff/test evidence to the independent Reviewer as already planned.
