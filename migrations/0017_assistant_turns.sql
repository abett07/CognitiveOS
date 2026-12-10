CREATE TABLE assistant_conversations (
    thread_id TEXT PRIMARY KEY REFERENCES conversation_threads(thread_id) ON DELETE CASCADE
);
CREATE TABLE assistant_turns (
    turn_id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES assistant_conversations(thread_id) ON DELETE CASCADE,
    owner_message_id TEXT NOT NULL UNIQUE REFERENCES conversation_messages(message_id) ON DELETE CASCADE,
    reply_message_id TEXT UNIQUE REFERENCES conversation_messages(message_id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK(state IN ('queued','running','complete','unavailable')),
    lease_until_ms INTEGER NOT NULL DEFAULT 0,
    generation INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL
);
CREATE UNIQUE INDEX assistant_one_pending ON assistant_turns(thread_id) WHERE state IN ('queued','running');
CREATE INDEX assistant_turn_order ON assistant_turns(thread_id, created_at_ms, turn_id);
PRAGMA user_version = 17;
INSERT INTO schema_migrations (version, name, applied_at_ms)
VALUES (17, '0017_assistant_turns', CAST(strftime('%s','now') AS INTEGER) * 1000);
