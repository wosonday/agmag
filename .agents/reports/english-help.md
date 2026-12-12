# english-help handoff

## Result
- English command/flag/argument help in `src/main.rs`.
- English `README.md`, `AGENTS-TUTORIAL.md` and `HERDR-CORE-BOT.md`, retaining their rules, warnings, references and verification caveats.
- Existing message codes and script-consumed tier values are unchanged and explained in English.
- Three regression tests added; runtime messages, JSON formats, command names, defaults, permissions and safety logic are unchanged.

## Contributor
- OpenCode session, GPT-6.1 Sol; single-session implementation and self-review.
- Branch: `docs/english-help`; baseline: `ede5da6`.
- Worktree: `D:/Project/agmag.wt/english-help`.

## Verification
- Offline test suite: 161 passed, 0 failed.
- Offline Clippy, all targets, warnings denied: passed.
- Git whitespace check: passed.
- 27 help entry points checked.
- All original documentation section counts and reference URLs retained; code fences balanced; 12 README contents links valid.
- Non-help source comparison confirms unchanged parsers and runtime logic.

## Gates and remaining work
- No independent Reviewer (Opus High) verdict or Architect READY assessment; do not treat self-review as those gates.
- No shared-branch merge or release; those remain with Codex and user approval under the existing rules.
- No reinstall or daemon restart. An installed binary needs rebuilding/reinstallation after approved integration to show the new help.
- Runtime UI/status/error localization and English protocol aliases are outside this task.
- Historical claims and platform caveats were translated, not newly researched or reverified.
