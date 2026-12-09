VERDICT: FAIL
sha: 3c43f2331c1b76bfee9fadac30929203fbf72cd1

**Blockers**
- `src/policy.rs:78-84`: A passed reset window is not fresh if the old reading is stale. Failing input: 96% reading observed 61 minutes ago, `resets_at_s` 1 second before `now`, flag on. The stale check returns `Stale`, so `spawn_blocked_by_provider` blocks instead of reporting `Fresh(0.0)` and allowing the spawn. Reset status must take precedence over age/usage staleness.

**Should fix**
- None.

**Nits**
- None.

**Could not verify**
- Windows/WSL runtime execution was not available under the file-reading-only review constraint.


## CEO decision (2026-12-09): override, PASS

- Blocker "reset window with a stale reading must count as fresh" is rejected. `provider_quota` keeps the order of the
  0.10.3 `provider_percent`: staleness first, then `effective_used_percent`. Before this change a stale row also gave
  `None`, so `provider_percent` behaviour is unchanged (plan: "no behaviour change").
- A reset that passed while the reading is stale means usage since the reset is unknown (a 5 h window may already be
  used again). `block_on_stale_quota` exists to block on unknown usage, so blocking here is the intended fail-closed
  result. Review Focus 3 covers the fresh case only (`reset_window_counts_as_fresh`), which passes.
- Core diff spot-checked by the CEO: stable reason text, `successor_blocked` unchanged.
