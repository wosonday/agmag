# Linux tests Task 1

Reproduced all nine reported failures in WSL. Fixed cwd normalization so Unix project discovery and branch-stage lookup use native paths, while imported Windows drive paths still correlate. Preserved the Windows assertions and added Unix coverage for project roots, session correlation, Claude statusline linking, and approval output failure through a broken pipe. The sanitizer test uses `python3` on Unix. The rotation fixture now reports fresh OpenCode identity through fake HC.

`cargo fmt`, `cargo fmt --check`, and offline Clippy with warnings denied passed. Filtered offline suites passed on Windows and WSL, including all Task 1 cases applicable to each platform. The runs excluded nine Windows and ten WSL tests that intentionally terminate child processes, per the no-kill instruction.
