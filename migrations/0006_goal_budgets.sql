CREATE TABLE IF NOT EXISTS goal_budgets (
    goal_id TEXT PRIMARY KEY REFERENCES goals(goal_id),
    max_steps INTEGER NOT NULL,
    max_tokens INTEGER NOT NULL,
    max_wall_ms INTEGER NOT NULL,
    steps_used INTEGER NOT NULL DEFAULT 0,
    prompt_tokens_used INTEGER NOT NULL DEFAULT 0,
    completion_tokens_used INTEGER NOT NULL DEFAULT 0,
    wall_ms_used INTEGER NOT NULL DEFAULT 0,
    exhausted_reason TEXT,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS standing_goal_budgets (
    standing_id TEXT PRIMARY KEY REFERENCES standing_note_goals(standing_id),
    max_steps INTEGER NOT NULL,
    max_tokens INTEGER NOT NULL,
    max_wall_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (6, '0006_goal_budgets', 0);
