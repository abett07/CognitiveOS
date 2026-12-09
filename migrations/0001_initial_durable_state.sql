-- CognitiveOS v3 Initial Durable State & Memory Schema (SQLite 3.46+ WAL / FTS5)
-- Owned exclusively by cognitive-controller on local POSIX/ext4 disk.

CREATE TABLE IF NOT EXISTS system_control (
    singleton_id INTEGER PRIMARY KEY CHECK (singleton_id = 1),
    global_pause INTEGER NOT NULL DEFAULT 0 CHECK (global_pause IN (0, 1)),
    pause_reason TEXT,
    updated_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO system_control (singleton_id, global_pause, pause_reason, updated_at_ms)
VALUES (1, 0, NULL, 0);

CREATE TABLE IF NOT EXISTS goals (
    goal_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL UNIQUE,
    request_sha256 TEXT NOT NULL,
    owner TEXT NOT NULL,
    scope TEXT NOT NULL,
    goal_kind TEXT NOT NULL,
    input_ref TEXT NOT NULL,
    input_sha256 TEXT NOT NULL,
    input_payload BLOB,
    priority INTEGER NOT NULL DEFAULT 50,
    status TEXT NOT NULL CHECK (status IN ('active', 'suspended', 'completed', 'failed', 'cancelled')),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tasks (
    task_id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL REFERENCES goals(goal_id) ON DELETE RESTRICT,
    task_kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    input_ref TEXT NOT NULL,
    input_sha256 TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'queued',
        'leased',
        'planning',
        'awaiting_approval',
        'executing',
        'verifying',
        'completed',
        'retry_wait',
        'blocked',
        'failed',
        'cancelled',
        'unknown_outcome'
    )),
    status_reason TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    attempt_count INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 3,
    next_eligible_at_ms INTEGER NOT NULL,
    active_attempt_id TEXT,
    lease_generation INTEGER NOT NULL DEFAULT 0,
    lease_worker_id TEXT,
    lease_deadline_ms INTEGER,
    last_checkpoint TEXT,
    result_category TEXT,
    result_artifact_ref TEXT,
    result_digest_sha256 TEXT,
    backend_id TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tasks_dispatch
    ON tasks(status, next_eligible_at_ms, created_at_ms);

CREATE INDEX IF NOT EXISTS idx_tasks_goal
    ON tasks(goal_id);

CREATE TABLE IF NOT EXISTS task_attempts (
    attempt_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE RESTRICT,
    worker_id TEXT NOT NULL,
    lease_generation INTEGER NOT NULL,
    leased_at_ms INTEGER NOT NULL,
    deadline_ms INTEGER NOT NULL,
    heartbeat_at_ms INTEGER NOT NULL,
    last_checkpoint TEXT,
    outcome TEXT,
    UNIQUE(task_id, lease_generation)
);

CREATE TABLE IF NOT EXISTS task_history (
    history_id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE RESTRICT,
    from_status TEXT,
    to_status TEXT NOT NULL,
    lease_generation INTEGER NOT NULL,
    reason TEXT,
    correlation_id TEXT NOT NULL,
    recorded_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_task_history_task
    ON task_history(task_id, history_id);

CREATE TABLE IF NOT EXISTS approvals (
    approval_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE RESTRICT,
    action_type TEXT NOT NULL,
    schema_version INTEGER NOT NULL,
    normalized_args_json TEXT NOT NULL,
    target_ref TEXT NOT NULL,
    action_digest_sha256 TEXT NOT NULL,
    scope TEXT NOT NULL,
    allowed_effects INTEGER NOT NULL CHECK (allowed_effects >= 1),
    consumed_effects INTEGER NOT NULL DEFAULT 0 CHECK (consumed_effects >= 0),
    issued_by TEXT NOT NULL,
    issued_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    revoked_at_ms INTEGER,
    revocation_reason TEXT
);

CREATE INDEX IF NOT EXISTS idx_approvals_task_digest
    ON approvals(task_id, action_digest_sha256);

CREATE TABLE IF NOT EXISTS effects (
    effect_key TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE RESTRICT,
    approval_id TEXT NOT NULL REFERENCES approvals(approval_id) ON DELETE RESTRICT,
    action_digest_sha256 TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('prepared', 'verified', 'reconciled_adopted', 'ambiguous_suspended')),
    artifact_ref TEXT NOT NULL,
    artifact_sha256 TEXT,
    verifier_version TEXT,
    observation_note TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS outbox_events (
    event_id TEXT PRIMARY KEY,
    correlation_id TEXT NOT NULL,
    origin_transition TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    delivery_status TEXT NOT NULL CHECK (delivery_status IN ('pending', 'delivered', 'dead_letter')),
    attempt_count INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    delivered_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_outbox_pending
    ON outbox_events(delivery_status, created_at_ms);

-- §9 Persistent Memory, Provenance, Derivation Graph, and Deletion Tombstones

CREATE TABLE IF NOT EXISTS memory_records (
    record_id TEXT PRIMARY KEY,
    memory_class TEXT NOT NULL CHECK (memory_class IN (
        'working', 'episodic', 'semantic', 'procedural', 'prospective', 'archival'
    )),
    scope TEXT NOT NULL,
    sensitivity TEXT NOT NULL CHECK (sensitivity IN ('public', 'personal', 'private_career', 'restricted')),
    source_kind TEXT NOT NULL CHECK (source_kind IN (
        'owner_confirmed', 'tool_verified', 'model_inferred', 'untrusted_external'
    )),
    source_ref TEXT NOT NULL,
    statement TEXT NOT NULL,
    confidence_bp INTEGER NOT NULL CHECK (confidence_bp BETWEEN 0 AND 10000),
    valid_from_ms INTEGER NOT NULL,
    expires_at_ms INTEGER,
    superseded_by_id TEXT REFERENCES memory_records(record_id),
    created_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_active
    ON memory_records(scope, memory_class, superseded_by_id, expires_at_ms);

CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    record_id UNINDEXED,
    statement
);

CREATE TABLE IF NOT EXISTS memory_derivations (
    parent_record_id TEXT NOT NULL,
    derived_kind TEXT NOT NULL CHECK (derived_kind IN ('memory_record', 'artifact_file', 'summary_cache')),
    derived_ref TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (parent_record_id, derived_kind, derived_ref)
);

CREATE TABLE IF NOT EXISTS deletion_tombstones (
    record_id TEXT PRIMARY KEY,
    record_id_sha256 TEXT NOT NULL,
    deleted_at_ms INTEGER NOT NULL,
    reason_code TEXT NOT NULL
);
