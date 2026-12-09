CREATE TABLE IF NOT EXISTS standing_review_triggers (
    standing_id TEXT PRIMARY KEY REFERENCES standing_note_goals(standing_id),
    first_pending_ms INTEGER,
    last_pending_ms INTEGER,
    dispatched_ms INTEGER
);

CREATE TABLE IF NOT EXISTS standing_review_events (
    event_id TEXT PRIMARY KEY,
    standing_id TEXT NOT NULL REFERENCES standing_review_triggers(standing_id),
    correlation_id TEXT NOT NULL,
    observed_ms INTEGER NOT NULL,
    received_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations(version,name,applied_at_ms)
VALUES (5,'0005_standing_note_events',0);
