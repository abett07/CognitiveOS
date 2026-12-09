-- CognitiveOS v3 Migration 0002: §10.1 Health/Degraded Operation & §16.1-16.3 Inbox/Today/Review

CREATE TABLE IF NOT EXISTS backup_audit (
    singleton_id INTEGER PRIMARY KEY CHECK (singleton_id = 1),
    last_backup_at_ms INTEGER,
    last_backup_path TEXT,
    last_backup_sha256 TEXT,
    last_restore_drill_at_ms INTEGER,
    last_restore_drill_note TEXT
);

INSERT OR IGNORE INTO backup_audit (singleton_id) VALUES (1);

CREATE TABLE IF NOT EXISTS worker_nodes (
    worker_id TEXT PRIMARY KEY,
    protocol_version INTEGER NOT NULL,
    compatible INTEGER NOT NULL CHECK (compatible IN (0, 1)),
    compatibility_reason TEXT,
    capabilities_json TEXT NOT NULL,
    model_ready INTEGER NOT NULL CHECK (model_ready IN (0, 1)),
    suspended_reason TEXT,
    free_storage_bytes INTEGER NOT NULL,
    sampled_at_ms INTEGER NOT NULL,
    last_contact_ms INTEGER NOT NULL,
    heartbeat_expires_at_ms INTEGER NOT NULL
);

ALTER TABLE tasks ADD COLUMN required_capability TEXT NOT NULL DEFAULT 'inference.system2';
ALTER TABLE tasks ADD COLUMN route_selected_by TEXT;
ALTER TABLE tasks ADD COLUMN review_dismissed_at_ms INTEGER;

ALTER TABLE approvals ADD COLUMN approval_state TEXT NOT NULL DEFAULT 'approved'
    CHECK (approval_state IN ('pending_review', 'approved', 'rejected', 'revoked'));
ALTER TABLE approvals ADD COLUMN review_version INTEGER NOT NULL DEFAULT 1;

ALTER TABLE memory_records ADD COLUMN topic_key TEXT;
ALTER TABLE memory_records ADD COLUMN review_version INTEGER NOT NULL DEFAULT 1;

CREATE TABLE IF NOT EXISTS inbox_items (
    inbox_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL UNIQUE,
    request_sha256 TEXT NOT NULL,
    raw_text TEXT NOT NULL,
    source TEXT NOT NULL,
    scope TEXT NOT NULL,
    url_ref TEXT,
    status TEXT NOT NULL CHECK (status IN ('open', 'confirmed', 'dismissed')),
    proposed_title TEXT NOT NULL,
    proposed_local_date TEXT,
    date_ambiguous INTEGER NOT NULL CHECK (date_ambiguous IN (0, 1)),
    linked_commitment_id TEXT,
    captured_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS commitments (
    commitment_id TEXT PRIMARY KEY,
    confirm_request_id TEXT NOT NULL UNIQUE,
    origin_inbox_id TEXT NOT NULL REFERENCES inbox_items(inbox_id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    due_local_date TEXT,
    due_at_ms INTEGER,
    is_all_day INTEGER NOT NULL CHECK (is_all_day IN (0, 1)),
    timezone TEXT NOT NULL,
    scope TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('upcoming', 'completed', 'cancelled')),
    outcome_note TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    created_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_commitments_due
    ON commitments(status, due_local_date, due_at_ms);

CREATE TABLE IF NOT EXISTS recurring_reminders (
    reminder_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    scope TEXT NOT NULL,
    timezone TEXT NOT NULL,
    local_hour INTEGER NOT NULL CHECK (local_hour BETWEEN 0 AND 23),
    local_minute INTEGER NOT NULL CHECK (local_minute BETWEEN 0 AND 59),
    skipped_hour_policy TEXT NOT NULL DEFAULT 'shift_forward'
        CHECK (skipped_hour_policy IN ('shift_forward', 'skip')),
    repeated_hour_policy TEXT NOT NULL DEFAULT 'first_occurrence'
        CHECK (repeated_hour_policy IN ('first_occurrence', 'second_occurrence')),
    catchup_policy TEXT NOT NULL DEFAULT 'single_digest'
        CHECK (catchup_policy IN ('single_digest', 'latest_only')),
    quiet_start_hour INTEGER,
    quiet_end_hour INTEGER,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS reminder_occurrences (
    occurrence_key TEXT PRIMARY KEY,
    reminder_id TEXT NOT NULL REFERENCES recurring_reminders(reminder_id) ON DELETE RESTRICT,
    local_date TEXT NOT NULL,
    scheduled_due_ms INTEGER NOT NULL,
    snoozed_until_ms INTEGER,
    delivery_state TEXT NOT NULL
        CHECK (delivery_state IN ('pending', 'quiet_deferred', 'delivered', 'catchup_digested')),
    delivered_at_ms INTEGER,
    completion_state TEXT NOT NULL DEFAULT 'open'
        CHECK (completion_state IN ('open', 'completed')),
    digest_batch_id TEXT
);

CREATE INDEX IF NOT EXISTS idx_reminder_occ_due
    ON reminder_occurrences(delivery_state, completion_state, scheduled_due_ms);
