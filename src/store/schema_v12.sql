ALTER TABLE task_runs ADD COLUMN retire_pending TEXT;
ALTER TABLE task_runs ADD COLUMN gate_sha TEXT;
ALTER TABLE task_runs ADD COLUMN review_cap_extra INTEGER NOT NULL DEFAULT 0;
