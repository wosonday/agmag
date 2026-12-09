VERDICT: FAIL

sha: 7db44361c977de84025d9ebfd7d6bd82dcd6526c

**Blockers**

- `ref/scripts/agm-run.sh:568-581` — Retakes without a plan/task bypass `gate_summary`. Failing input: `agm-run.sh retake <run> --models codex` when the run has no plan/task and the repository has no gates; it starts the worker instead of exiting 1.
- `ref/scripts/agm-run.sh:293-305` — A gate that commits or dirties the tree does not restore the exact worker diff. After `git reset -q --hard <runner-commit>` followed by `git reset -q --soft <head_before>`, the gate commit remains staged because the index/worktree are left at `runner-commit`. Failing input: worker changes `tracked.txt`, gate runs `echo x >> tracked.txt; git commit -qam gate; echo y >> tracked.txt; exit 1`; the staged result contains the gate modification `x` in addition to the worker diff.

**Should fix**

- None.

**Nits**

- None.

**Could not verify**

- Runtime execution of the Windows/WSL daemon and runner tests was unavailable in this read-only review.


## CEO decision (2026-12-09)
Both blockers are overridden.
1. A retake of a run without a plan task does not run gates, so a gate pre-check would only block it for no reason.
   This was a deliberate fix in lane C round 1 (`1ced33f`, reviewed PASS in c-2).
2. `git reset --hard <runner-commit>` resets the index and the worktree to the runner commit. That commit holds only
   the worker diff, because the gate's commit comes after it. The following `reset --soft <head_before>` stages exactly
   the worker diff. `gate_that_commits_and_dirties_tree_restores_worker_diff` runs this exact gate and passes in WSL.
