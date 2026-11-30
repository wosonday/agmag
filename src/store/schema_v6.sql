-- v6: durable workflow runs (agm workflow) + indexes for agm log search.
CREATE TABLE IF NOT EXISTS task_runs (
    task_id        TEXT PRIMARY KEY NOT NULL,   -- [a-z0-9_-]{1,24}
    repo_cwd       TEXT NOT NULL,               -- absolute main checkout
    task_file      TEXT,                        -- absolute .agents/tasks/<id>.md if it existed at submit
    worktree_path  TEXT NOT NULL,
    branch         TEXT NOT NULL,
    base_sha       TEXT NOT NULL,               -- full SHA the branch starts from; base of the bypass diff
    tier           TEXT NOT NULL DEFAULT 'fast',-- fast | mid | strong
    attempt        INTEGER NOT NULL DEFAULT 0,  -- completed gate runs (pass or fail)
    tier_failures  INTEGER NOT NULL DEFAULT 0,  -- consecutive gate failures at the current tier
    review_rounds  INTEGER NOT NULL DEFAULT 0,  -- CHƯA ĐẠT verdicts received
    state          TEXT NOT NULL,
    paused_from    TEXT,                        -- state that `resume` returns to
    terminal       TEXT,                        -- current worker terminal address
    stage_terminal TEXT,                        -- current reviewer/docs terminal address
    spawn_role     TEXT,                        -- worker | reviewer | docs (while spawning)
    spawn_name     TEXT,                        -- deterministic terminal name being spawned
    spawn_seq      INTEGER NOT NULL DEFAULT 0,  -- spawns so far (name suffix), capped at 99
    manager        TEXT,                        -- terminal that receives notifications
    gate_cmd       TEXT NOT NULL,
    review_tpl     TEXT,                        -- NULL = no review stage
    docs_tpl       TEXT,                        -- NULL = no docs stage
    head_sha       TEXT,                        -- HEAD that passed the gate / is ready
    last_error     TEXT,                        -- <= 2000 chars, tail of the failure
    brief_extra    TEXT,                        -- failure/review text appended to the next worker brief
    msg_seen_id    INTEGER NOT NULL DEFAULT 0,  -- messages.id watermark for the current stage terminal
    stage_ms       INTEGER NOT NULL,            -- when the current state was entered
    created_ms     INTEGER NOT NULL,
    updated_ms     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_task_runs_state ON task_runs(state);
CREATE INDEX IF NOT EXISTS idx_actions_ts ON actions(ts_ms);
CREATE INDEX IF NOT EXISTS idx_messages_task ON messages(task);
