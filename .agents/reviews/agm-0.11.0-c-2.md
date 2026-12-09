VERDICT: PASS
sha: 97efb2a

## CEO decision (2026-12-09), round 2 after agy verify (agm-0.11.0-agy-verify.md, section 3)

- Fixed: `task_prompt()` is language-neutral and lists the gates from `gate_summary` (GATE_CMD, the detected
  languages' commands, or "the command passed with --gates"); Node test counting no longer counts `it.only(` /
  `test.only(`; usage text says auto gates are a minimal baseline and that agm-run.sh does not run the lint-bypass
  guard. Five new unix tests cover them.
- Diff spot-checked by the CEO. WSL Ubuntu-D gate on `97efb2a`: `bash -n`, fmt, clippy, test green.
