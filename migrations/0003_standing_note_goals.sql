CREATE TABLE standing_note_goals (
    standing_id TEXT PRIMARY KEY,
    schedule_json TEXT NOT NULL,
    input_bytes BLOB NOT NULL,
    first_due_ms INTEGER NOT NULL,
    expires_ms INTEGER NOT NULL,
    max_runs INTEGER NOT NULL CHECK (max_runs > 0),
    runs INTEGER NOT NULL DEFAULT 0 CHECK (runs >= 0 AND runs <= max_runs),
    stopped INTEGER NOT NULL DEFAULT 0 CHECK (stopped IN (0, 1)),
    last_due_ms INTEGER,
    last_goal_id TEXT REFERENCES goals(goal_id)
);

CREATE INDEX idx_standing_note_due
    ON standing_note_goals(first_due_ms, expires_ms) WHERE stopped = 0;
