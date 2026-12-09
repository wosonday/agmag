I’m tracing Task 6 requirements against the diff, implementation, and Unix test coverage.

I found the restore code and tests; I’m checking whether they actually exercise commit-plus-index and untracked boundaries rather than only the shell text.

VERDICT: PASS
sha: 1ced33fc91ab078f95ef1dfaeb1e0221727c01df

Blockers
- None.

Should fix
- None.

Nits
- None.

Could not verify
- Runtime test execution and native Windows behavior, as review was restricted to file reading/search tools.

