-- v9: headless runs recorded by agm run.
CREATE TABLE IF NOT EXISTS headless_runs (
    id           INTEGER PRIMARY KEY,
    tool         TEXT NOT NULL,
    model        TEXT,
    worktree     TEXT NOT NULL,
    plan         TEXT,
    task         TEXT,
    title        TEXT,
    batch        TEXT,
    parent       TEXT NOT NULL,
    retake_of    INTEGER,
    prompt       TEXT NOT NULL,
    log_path     TEXT,
    status       TEXT NOT NULL,
    reason       TEXT,
    exit_code    INTEGER,
    commit_sha   TEXT,
    tests_before INTEGER,
    tests_after  INTEGER,
    detail       TEXT,
    started_ms   INTEGER NOT NULL,
    finished_ms  INTEGER,
    updated_ms   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_headless_runs_status ON headless_runs(status);
CREATE INDEX IF NOT EXISTS idx_headless_runs_batch ON headless_runs(batch);
CREATE INDEX IF NOT EXISTS idx_messages_ts ON messages(ts_ms);
