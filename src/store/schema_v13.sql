CREATE TABLE IF NOT EXISTS lane_receipts (
    entry TEXT PRIMARY KEY,
    task_id TEXT,
    worktree TEXT NOT NULL,
    head_sha TEXT NOT NULL,
    base_sha TEXT NOT NULL,
    gate_cmd TEXT NOT NULL,
    config_hash TEXT NOT NULL,
    guard_ok INTEGER NOT NULL CHECK (guard_ok IN (0, 1)),
    gate_exit INTEGER NOT NULL,
    finished_ms INTEGER NOT NULL
);
