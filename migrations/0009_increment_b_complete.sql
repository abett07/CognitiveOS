-- Migration 0009: Incremental Sync, Synthetic Email/Calendar, Quiet-Hour Notifications,
-- Scoped Conversations, Versioned Artifact Workspace, and Answer Library
-- (Increment B Complete: INT-02, PERS-01, PERS-02, PERS-12, UI-01, UI-04, JOB-03)

CREATE TABLE IF NOT EXISTS connector_sync_cursors (
    connector_id TEXT PRIMARY KEY REFERENCES connectors(connector_id),
    cursor_token TEXT NOT NULL,
    last_sync_ms INTEGER NOT NULL,
    deliveries_seen INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS connector_deliveries (
    connector_id TEXT NOT NULL REFERENCES connectors(connector_id),
    delivery_id TEXT NOT NULL,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('email', 'calendar')),
    payload_sha256 TEXT NOT NULL,
    received_at_ms INTEGER NOT NULL,
    linked_inbox_id TEXT,
    PRIMARY KEY (connector_id, delivery_id)
);

CREATE TABLE IF NOT EXISTS calendar_events (
    event_id TEXT PRIMARY KEY,
    connector_id TEXT NOT NULL REFERENCES connectors(connector_id),
    external_id TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    start_at_ms INTEGER NOT NULL,
    end_at_ms INTEGER NOT NULL,
    timezone TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS notifications (
    notification_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'queued',
        'delivered',
        'deferred_quiet_hours',
        'acknowledged'
    )),
    quiet_start_hour INTEGER,
    quiet_end_hour INTEGER,
    created_at_ms INTEGER NOT NULL,
    acked_at_ms INTEGER
);

CREATE TABLE IF NOT EXISTS conversation_threads (
    thread_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    title TEXT NOT NULL,
    model_id TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS conversation_messages (
    message_id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES conversation_threads(thread_id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('owner', 'assistant', 'system')),
    content TEXT NOT NULL,
    model_id TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS workspace_artifacts (
    artifact_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    title TEXT NOT NULL,
    format TEXT NOT NULL,
    content TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('draft', 'verified')),
    version INTEGER NOT NULL DEFAULT 1,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS career_answer_library (
    answer_key TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    answer_text TEXT NOT NULL,
    provenance_ref TEXT NOT NULL,
    is_sensitive INTEGER NOT NULL CHECK (is_sensitive IN (0, 1)),
    expires_at_ms INTEGER,
    confirmed_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (9, '0009_increment_b_complete', 0);
