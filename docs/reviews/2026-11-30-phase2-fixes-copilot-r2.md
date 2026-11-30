# Phase 2 fixes review round 2 (Copilot)

**Major — `src/workflow/engine.rs:1032`**\
**Problem:** Resubmission preserves `spawn_seq` but drops the prior run’s terminal reference.\
**Failure scenario:** If the old worker is still live—such as when `retire_workers` is disabled or retirement is skipped—the new run uses the same worktree but spawns a new worker. Both can modify it concurrently.\
**Fix:** Track the prior terminal and defer or fail closed on spawning until it is confirmed gone; only retire it when a fresh check confirms it is OpenCode.
