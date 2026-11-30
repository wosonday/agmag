# Phase 4 Task 12

Linux opens an owned pidfd before refreshing process identity and sends SIGKILL through that descriptor. ESRCH at open means the target is gone. Other open failures leave the target unsignalled and eligible for the survivor report. Linux child cleanup follows the same rule. A successful signal gets up to 100 ms per PID for exit before survivor verification.

Added four Linux tests first and confirmed the missing-PidFd build failure. Three passed in WSL. The live-child SIGKILL test awaits CI.

Windows formatting and strict Clippy passed. Focused tests passed 12 cases. The isolated offline suite passed 1,072 tests with seven live-termination tests filtered out. Targeted Linux Clippy passed. Linux all-targets Clippy reported existing warnings in `tests/sysmon_test.rs` and `tests/opencode_models_test.rs`.
