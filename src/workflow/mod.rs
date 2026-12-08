pub mod brief;
pub mod engine;
pub mod gate;
pub mod meta;
pub mod receipt;

pub use engine::*;
pub use meta::*;

/// Caller used by the workflow engine when it stops a terminal.
pub const WORKFLOW_ACTOR: &str = "agm-workflow";

pub const ACTIVE_STATES: [&str; 6] = [
    "queued",
    "spawning",
    "working",
    "gate_checking",
    "reviewing",
    "docs_updating",
];

pub const FINAL_STATES: [&str; 2] = ["ready", "cancelled"];
