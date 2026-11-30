# Phase 2b Task 6

`ShellGate::run` no longer joins stdout/stderr reader threads: each reader sends its result over a channel and the gate waits with `recv_timeout` against the remaining deadline. The shell exit is polled without losing its identity (`proc::gate_shell_exited`: Windows `try_wait` keeping the handle, Unix `waitid(WNOWAIT)` keeping the shell unreaped). If a descendant still holds the pipes, `proc::kill_exited_gate_tree` rebuilds the exited shell's tree (Windows by preserved parent PID, Unix by the shell's private process group), runs the same `plan_kill` checks, kills it, and the failure reports `gate output still held open after exit`. Late reader sends are ignored, so no panic.

Test added: `exited_gate_times_out_when_a_descendant_holds_output_open`, using an ignored self-spawned fixture that holds stdout for 30 s.

Gates: `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline` all pass.
