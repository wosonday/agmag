# agm 0.11.4 release verify (codex, standing in for agy)

agy was out of weekly quota (t18d in error), so codex gpt verified the release read-only in four rounds. Fixes: f1cb5f3 (round 1, worker run 96), 984a926 and d89a4b7 (CEO). Overrides approved by the user: see CEO-OVERRIDES below.

---

## verify-0.11.4 Verdict (codex)

Overall: FAIL

Reviewed release commit `18544bc` and its merged parent `0dd038a` against the handoff bundle. Runtime evidence comes from the CEO’s runs: Windows 1,575 passed and 0 failed, WSL 63 groups passed, and lint reported 0 errors. The lane A smoke test opened 0 new windows in 30 seconds versus 6 on installed 0.11.3. This verification was read-only and did not run Cargo.

## 1. D1 / Task 1 — FAIL

Every current production spawn uses `quiet_command` or the detached daemon launcher. Standard I/O is captured, piped, nulled, or redirected. Windows gate timeouts still reach `kill_tree` and `TerminateProcess`. Both source scans miss valid Rust inputs, as detailed below. `src/proc.rs:17`, `src/daemon_ctl.rs:216`, `src/daemon_ctl.rs:273`, `src/workflow/gate.rs:78`, `src/workflow/gate.rs:94`, `src/proc.rs:264`, `src/proc.rs:521`, `src/proc.rs:545`

## 2. D2–D4 / Task 2 — FAIL

- **D2 — FAIL.** Retirement is per provider and window, uses the newest row, honors `0`, and restores visibility when fresh data arrives. The CLI, TUI, board, and MCP status discard millisecond precision before applying the cutoff. `policy::provider_quota` is unchanged. `src/report.rs:704`, `src/report.rs:746`, `src/main.rs:1509`, `src/dashboard.rs:428`, `src/board/mod.rs:102`, `src/mcp.rs:406`, `src/policy.rs:63`
- **D3 — PASS.** Exact provider matching and colon-delimited flag prefixes keep `agy` separate from `agy-3p`. The budget check and deletion share a write transaction. Budget, no-data, headless, and worker refusals exit 1. Headless listing remains allowed, and the daemon’s `stop`, `restart`, and `--bg` worker messages retain their exact wording. `src/store/mod.rs:348`, `src/main.rs:921`, `src/main.rs:959`, `src/main.rs:1874`, `src/main.rs:1916`, `src/main.rs:1973`, `src/main.rs:2355`, `tests/cli_test.rs:453`
- **D4 — FAIL.** Dismissal suppresses repeat warnings for the same timestamp. A newer timestamp can be marked warned without an inbox item. `src/policy.rs:320`, `src/store/v2.rs:395`, `tests/policy_test.rs:677`

## 3. D5 / Task 3 — FAIL

Recognition matches the specified Gemini, 3P, and Argon rules. Unknown IDs retain first-seen order, duplicates collapse, missing IDs use `<no id>`, malformed known buckets stay out of the ID list, and disabled buckets stay quiet. Refresh prints the skipped IDs. The warning and seen-key writes share an immediate transaction, but the warning can be suppressed for a distinct ID and quota writes can survive a failed call. `src/agy_quota.rs:37`, `src/agy_quota.rs:75`, `src/agy_quota.rs:117`, `src/main.rs:1477`, `tests/agy_quota_test.rs:94`, `tests/agy_quota_test.rs:158`, `tests/agy_quota_test.rs:207`

## 4. Release docs / Task 4 — FAIL

The version pins, merge date, CRLF changelog, guide upgrade commands, and section-scoped docs test match the plan. The changelog, both READMEs, and guide §12.10 promise one warning per retired state and per unknown ID. The D4 and D5 inputs below break those promises. `Cargo.toml:3`, `Cargo.lock:7`, `tests/cli_test.rs:69`, `tests/cli_test.rs:220`, `tests/mcp_test.rs:668`, `CHANGELOG.md:5`, `CHANGELOG.md:10`, `CHANGELOG.md:15`, `README.md:412`, `README_vi.md:403`, `docs/AGM-0.4.0-GUIDE.md:107`, `docs/AGM-0.4.0-GUIDE.md:678`

## Blockers

1. **Both spawn scans can miss a production call.** Append an ordinary function to `src/proc.rs` after its test modules with `std::process::Command::new("git").arg("--version").status()`. Both scans stop at the first `#[cfg(test)]`, so they miss the raw spawn and inherited stdin. Separately, the stdin scan accepts `quiet_command("git").status()` followed by `quiet_command("git").output()` in the same function because it credits the first builder with the second builder’s `.output()`. `tests/no_window_test.rs:23`, `tests/spawn_stdin_test.rs:20`, `tests/spawn_stdin_test.rs:36`
2. **A quota row one millisecond past the cutoff stays visible.** With the default 14 days, `now_ms = 1_800_000_000_500` and `ts_ms = 1_798_790_400_499` give an age of `14 days + 1 ms`. The views still show the row and omit it from the footer. The daemon uses the full timestamp and can warn about the same row on that tick. `src/main.rs:1509`, `src/report.rs:709`, `src/report.rs:755`, `src/policy.rs:305`
3. **A newer retired observation can lose its warning.** Open a warning for `provider:codex:10080` at `ts_ms = T − 15 days`. Leave it open, insert a row at `ts_ms + 1`, and tick again. Inbox deduplication suppresses the identical text while the settings key advances. Dismiss the first item and tick again. The newer observation never gets an item. `src/policy.rs:320`, `src/policy.rs:329`, `src/store/v2.rs:401`
4. **Distinct unknown IDs can collapse into one inbox item.** In a successful usage response, pass buckets with `(id, window)` values `("x", "a (window b")` and `("x (window a", "b")`. Both IDs appear in `unknown_ids`, but their rendered warning text is identical. Both seen keys are written and only one item opens. `src/agy_quota.rs:79`, `src/agy_quota.rs:124`, `src/store/v2.rs:401`
5. **`record_usage` can return an error after committing quota.** Pass a valid `gemini-weekly` bucket and an unknown `mystery-weekly` bucket, with a database trigger that rejects insertion of `agy_bucket_seen:mystery-weekly`. The function returns an error and rolls back the warning, but the Gemini quota row was already committed. `src/agy_quota.rs:119`, `src/agy_quota.rs:123`, `src/agy_quota.rs:136`, `src/store/mod.rs:327`

## Non-blocking nits

- The plan’s `Stale` expectation holds at the default freshness threshold. With `quota_retire_days = 1` and `quota_stale_min = 2880`, a 36-hour-old `agy-argon` row is hidden while policy still reports it as `Fresh`, consistent with preserving the existing freshness rules. `src/report.rs:746`, `src/report.rs:784`, `src/policy.rs:81`
- The changelog documents the no-data refusal. Both READMEs and guide §12.10 omit it. The upgrade snippet named as §1 in the plan is in guide §3 and uses the requested commands. `CHANGELOG.md:9`, `README.md:320`, `README_vi.md:311`, `docs/AGM-0.4.0-GUIDE.md:101`, `docs/AGM-0.4.0-GUIDE.md:676`
---

## verify-0.11.4 Verdict (codex, round 2)

Overall: FAIL

Reviewed `f1cb5f3` against the release plan. Evidence comes from source inspection and in-memory checks of the scanner logic and SQLite statements. The CEO reported Windows 1,584 passed, 0 failed across 63 groups, and all 63 WSL groups passed. I did not run Cargo.

| Round-1 blocker | Fixed | Does the new test pin the failing input? |
|---|---|---|
| 1. Spawn after a test module, and stdin credited to the next builder | Yes | The no-window scan flags the appended raw constructor. The stdin tests cover a spawn after a test module using `quiet_command` and catch the original two-line `.status()` then `.output()` case. `tests/no_window_test.rs:21`, `tests/no_window_test.rs:70`, `tests/spawn_stdin_test.rs:96`, `tests/spawn_stdin_test.rs:109` |
| 2. A row `14 days + 1 ms` old stays visible | No | At `now_ms = 1_800_000_000_500` and `ts_ms = 1_798_790_400_499`, the row still appears and stays out of the footer. The policy now rounds down too, so the warning is also delayed. The test uses the exact input and asserts continued visibility, contrary to D2’s millisecond cutoff. `src/main.rs:1509`, `src/report.rs:709`, `src/report.rs:755`, `src/policy.rs:305`, `tests/policy_test.rs:732` |
| 3. A newer retired observation loses its warning after dismissal | Yes | With `ts + 1` arriving while the `ts` warning is open, the test checks that the key stays at `ts` and that dismissing the first item lets the next tick open a distinct item. `src/policy.rs:322`, `src/policy.rs:331`, `tests/policy_test.rs:756` |
| 4. Distinct unknown IDs collapse into one item | No | The exact pairs `("x", "a (window b")` and `("x (window a", "b")` still open only one item on the first response. The test pins recovery after dismissal **and** replay of the same response. If the second ID never appears again, it never gets an item. D5 requires one item per unseen ID. `src/agy_quota.rs:127`, `src/store/v2.rs:401`, `tests/agy_quota_test.rs:207` |
| 5. `record_usage` returns an error after committing quota | Yes | The test uses `gemini-weekly`, `mystery-weekly`, and the trigger that rejects the seen-key insert. It pins the original quota leak by asserting an error and no visible quota rows. The outer transaction also rolls back the inbox insert. `src/agy_quota.rs:123`, `src/agy_quota.rs:144`, `tests/agy_quota_test.rs:231` |

## Additional blockers

1. **The stdin scanner counts braces inside comments and strings.** Put `// {` inside a `#[cfg(test)] mod tests` immediately before a production function that calls `quiet_command("git").status()`. The scanner skips that function. Conversely, `const CLOSE: &str = "}";` inside the test module ends the skip early and makes a later test-only `.status()` fail the scan. The scanner also still accepts `.status();` followed by a second builder’s `.output();` on the same line. `tests/spawn_stdin_test.rs:8`, `tests/spawn_stdin_test.rs:37`, `tests/spawn_stdin_test.rs:53`
2. **A retired state can still disappear without a warning.** Leave the warning for `ts` open, insert `ts + 1` and tick, then insert `ts + 2` and tick. After dismissal, the next tick warns for `ts + 2`. The `ts + 1` state was the latest at its own tick and never gets an item. `src/policy.rs:310`, `src/policy.rs:322`, `src/store/v2.rs:401`
3. **Known-only `record_usage` calls fail inside a caller’s transaction.** Start a transaction on `store.conn()` and pass a successful response containing only `gemini-weekly`. Previously the quota insert used a nested savepoint and succeeded. The new `BEGIN IMMEDIATE` fails with `cannot start a transaction within a transaction`. The current CLI and daemon callers invoke it outside a transaction. `src/agy_quota.rs:117`, `src/store/mod.rs:327`, `src/main.rs:1475`, `src/main.rs:1965`

## Docs and nits

- Both READMEs and guide §12.10 now correctly document the `quota forget` no-data refusal. The release text’s cutoff and warning promises still fail on the inputs above. `README.md:320`, `README_vi.md:311`, `docs/AGM-0.4.0-GUIDE.md:676`, `tests/cli_test.rs:478`, `README.md:412`, `README_vi.md:403`, `docs/AGM-0.4.0-GUIDE.md:678`, `CHANGELOG.md:10`, `CHANGELOG.md:15`
- Guide §12.10 lists quota rows and `quota_limited` flags among the data deleted by `quota forget`. It omits the retired-warning flags, which the command also deletes. `docs/AGM-0.4.0-GUIDE.md:676`, `src/store/mod.rs:348`
---

## verify-0.11.4 Verdict (codex, round 3)

Overall: FAIL

Verified `984a926` against `fix-round3.diff` using source inspection, scanner replays, and SQLite checks run entirely in memory. Reported gates were Windows 1,589 passed and 0 failed across 63 groups, and WSL 63 groups passed. Cargo was not run.

## Round-2 items

| Item | Verdict | Failing input and evidence |
|---|---|---|
| 1. Spawn after a test module and stdin credited to the next builder | Fixed | The appended raw `Command::new("git")` is flagged. The stdin fixtures flag a production `.status()` after a test module and a `.status()` followed by a different builder’s `.output()` on the next line. `tests/no_window_test.rs:70`, `tests/spawn_stdin_test.rs:137`, `tests/spawn_stdin_test.rs:150` |
| 2. A row aged 14 days plus 1 ms stays visible | Overridden-accepted | At `now_ms = 1_800_000_000_500` and `ts_ms = 1_798_790_400_499`, the row stays visible and the warning stays quiet. At the same clock instant, visibility, the footer, and warning eligibility use the same whole-second cutoff. The cutoff differs from the millisecond-exact rule by at most 999 ms. `src/report.rs:709`, `src/report.rs:755`, `src/policy.rs:305`, `tests/policy_test.rs:732` |
| 3. A newer retired observation loses its warning after dismissal | Fixed | When `ts+1` arrives while the `ts` warning is open, the saved warning timestamp stays at `ts`. Dismissal lets the next tick open a distinct item. `src/policy.rs:322`, `src/policy.rs:331`, `tests/policy_test.rs:756` |
| 4. Distinct unknown bucket IDs collapse into one item | Fixed | `("x", "a (window b")` and `("x (window a", "b")` now open two items on the first response. Dismissal and replay open zero. The tests pin both the first-response count and the quoted text. `src/agy_quota.rs:127`, `src/agy_quota.rs:152`, `tests/agy_quota_test.rs:207`, `tests/agy_quota_test.rs:232` |
| 5. `record_usage` errors after committing quota | Fixed | With `gemini-weekly`, `mystery-weekly`, and a trigger that rejects the seen-key insert, the test pins the error and the absence of quota rows. The SQLite replay also confirmed that the inbox insert and seen key roll back. `src/agy_quota.rs:123`, `src/store/mod.rs:397`, `tests/agy_quota_test.rs:258` |
| Additional 1. Braces in comments and strings, plus same-line builders | Fixed | The fixtures pin all three inputs. A `// {` leaves the following production spawn visible to the scanner, `const CLOSE: &str = "}";` keeps the test-only spawn exempt, and a same-line `.output()` on a second builder leaves the first builder’s `.status()` flagged. `tests/spawn_stdin_test.rs:176`, `tests/spawn_stdin_test.rs:189`, `tests/spawn_stdin_test.rs:202` |
| Additional 2. An intermediate retired timestamp gets no separate warning | Overridden-accepted | With the `ts` warning open, ticks at `ts+1` and `ts+2` keep one item with the same text. After dismissal, the next tick warns for `ts+2`. The replay confirmed the approved behavior. The existing test pins dismissal with one newer row. `src/policy.rs:310`, `src/policy.rs:322`, `src/store/v2.rs:401`, `tests/policy_test.rs:756` |
| Additional 3. `record_usage` fails inside a caller transaction | Fixed | A known-only `gemini-weekly` response succeeds inside `BEGIN IMMEDIATE` in the SQLite replay, and the caller can roll it back. The Rust fixture pins the same nesting path with one known bucket and one unknown bucket and checks both writes after the caller commits. `src/agy_quota.rs:123`, `src/store/mod.rs:397`, `tests/agy_quota_test.rs:244` |

## New blocker

**A concurrent write can drop an unknown-only agy warning.** Give `agm quota --refresh` a successful `/usage` response whose only enabled bucket is a new `gemini-flash-weekly` with `window: "weekly"`. With zero recognized snapshots, `record_usage` reads the seen key before its first write. If the daemon commits a quota row to the same WAL database between that read and the inbox insert, SQLite returns `SQLITE_BUSY_SNAPSHOT` (`517`). The in-memory WAL replay reproduced the failure with the current SQL and the configured five-second busy timeout. The CLI reports a refresh error, and the warning and seen key are absent. The previous `BEGIN IMMEDIATE` acquired the writer lock before the read. `src/agy_quota.rs:123`, `src/agy_quota.rs:131`, `src/store/mod.rs:73`, `src/store/mod.rs:397`, `src/main.rs:1475`, `src/main.rs:1489`

## Docs and nits

- All four touched docs match the JSON-quoted bucket message. Guide §12.10 now also lists both flag families deleted by `quota forget`. `CHANGELOG.md:15`, `README.md:412`, `README_vi.md:403`, `docs/AGM-0.4.0-GUIDE.md:676`, `docs/AGM-0.4.0-GUIDE.md:678`, `src/store/mod.rs:348`
- The release docs still promise a `retired_budget` item per state. That wording overstates the approved behavior when several observations arrive while an identical warning remains open. `CHANGELOG.md:10`, `README.md:412`, `README_vi.md:403`, `docs/AGM-0.4.0-GUIDE.md:678`
- The scanner remains line-based. A raw test fixture such as `r#"prefix " }"#` can end the test-module skip early, and braces in multiline strings can also skew the count. Both scanner replays passed on the 69 current Rust source files. `tests/spawn_stdin_test.rs:8`, `tests/spawn_stdin_test.rs:22`
---

## verify-0.11.4 Verdict (codex, round 4)

Overall: PASS

Verified `d89a4b7` against `fix-round4.diff` using source inspection and an in-memory SQLite WAL replay. Cargo was not run.

## Findings

- **Round 3 blocker fixed.** The replay reproduced `SQLITE_BUSY_SNAPSHOT` (517) with the old deferred savepoint and the unknown-only `gemini-flash-weekly` response. With `BEGIN IMMEDIATE` before the seen-key read, the competing writer waited for commit. The inbox item and seen key persisted exactly once. `src/agy_quota.rs:126`, `src/agy_quota.rs:144`
- **Nested transactions still work.** The caller’s commit or rollback controlled the quota row, inbox item, and seen key. An injected write failure rolled back all three on both paths and preserved an unrelated write in the caller’s transaction. `src/agy_quota.rs:131`, `src/store/mod.rs:397`, `tests/agy_quota_test.rs:244`
- **No regression found in either production caller.** Refresh and daemon polling both reach the autocommit path. Refresh still reports skipped IDs and continues after an agy error. The daemon still handles agy errors without stopping polling. `src/main.rs:1475`, `src/main.rs:1965`, `src/agy_quota.rs:239`
- **The four docs match the usual `retired_budget` behavior.** With the same retirement threshold, newer retired observations coalesce while the warning is open. After dismissal, the next tick warns for the latest newer observation. `src/policy.rs:322`, `src/policy.rs:334`, `CHANGELOG.md:10`, `README.md:412`, `README_vi.md:403`, `docs/AGM-0.4.0-GUIDE.md:678`

## Nits

- The four sentences could specify that deduplication applies to **identical warning text**. The retirement threshold is part of that text. If the threshold changes and a newer observation is retired, a second item can open while the old one remains open. The replay confirmed this edge case. `src/policy.rs:327`, `src/store/v2.rs:401`
---

## CEO decisions on codex round 2 (approved by the user: "Sửa rẻ + codex vòng 3")

Fixed in the round-3 commit (see fix-round3.diff): blocker 4 (JSON-quoted bucket text), additional blocker 1 (comment/string braces, same-line builders), additional blocker 3 (savepoint), the guide nit.

Overridden, with reasons:

- **Round-1 blocker 2 (sub-second cutoff).** The view API (`report::quota_with_config`, used by the CLI, dashboard, board and MCP) takes `now` in whole seconds. Since f1cb5f3 the daemon's retired-budget check truncates to the same whole second, so views and warnings always agree. A pair is hidden at most 999 ms later than an ms-exact cutoff on a 14-day threshold. Changing the shared API to milliseconds would touch four callers for no user-visible effect. Pinned by `retired_budget_uses_the_view_second_boundary`.
- **Additional blocker 2 (intermediate retired state ts+1 never gets its own item).** While the `ts` item is open, the inbox already shows an open item with exactly the same text ("budget <scope> points at quota <p> ... with no data for more than N days"). The user is told about the condition, and after dismissal the latest state warns again (`newer_retired_row_warns_after_first_item_is_dismissed`). One warning per condition on screen is the intended behaviour; an item per intermediate timestamp would be noise.
