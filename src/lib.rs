pub mod actions;
pub mod agy;
pub mod agy_quota;
pub mod ask;
pub mod board;
pub mod branches;
pub mod codex_quota;
pub mod config;
pub mod correlate;
pub mod daemon;
pub mod daemon_ctl;
pub mod dashboard;
pub mod gate_cmd;
pub mod git;
pub mod hc;
pub mod history;
pub mod hook;
pub mod ingest;
pub mod launch;
pub mod mcp;
pub mod model;
pub mod opencode;
pub mod opencode_models;
pub mod opencode_quota;
pub mod parse;
pub mod policy;
pub mod proc;
pub mod project;
pub mod project_render;
pub mod ratchet;
pub mod report;
pub mod rotation;
pub mod runs;
pub mod skills;
pub mod store;
pub mod sysmon;
pub mod workflow;
pub mod wsl;

/// Run one blocking operation without keeping a timed-out caller waiting.
fn spawn_result<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::sync::mpsc::Receiver<T> {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if let Err(mpsc::SendError(late_result)) = tx.send(work()) {
            // A timeout or cancellation disconnected the only receiver.
            drop(late_result);
        }
    });
    rx
}
