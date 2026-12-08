CREATE TABLE IF NOT EXISTS audit_receipts (
    task_id TEXT PRIMARY KEY REFERENCES task_runs(task_id) ON DELETE CASCADE,
    head_sha TEXT NOT NULL,
    base_sha TEXT NOT NULL,
    config_hash TEXT NOT NULL,
    guard_ok INTEGER NOT NULL CHECK (guard_ok IN (0, 1)),
    gate_exit INTEGER NOT NULL,
    finished_ms INTEGER NOT NULL
);
