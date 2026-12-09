-- Migration 0014: Metacognitive Memory, Strategy Evolution & Meta-Metacognitive Audits (MC6-MC8)
-- Preserves single-writer SQLite WAL durability, scope isolation, deletion propagation, and exact digests.

CREATE TABLE IF NOT EXISTS metacognitive_records (
    record_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    task_category TEXT NOT NULL,
    model_id TEXT NOT NULL,
    strategy TEXT NOT NULL,
    predicted_confidence REAL NOT NULL,
    verified_correct INTEGER NOT NULL,
    tokens_used INTEGER NOT NULL DEFAULT 0,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    revision_outcome TEXT NOT NULL DEFAULT 'none',
    error_class TEXT NOT NULL DEFAULT 'none',
    created_at_ms INTEGER NOT NULL,
    deleted_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_meta_records_scope_cat
    ON metacognitive_records(scope, task_category, deleted_at_ms, created_at_ms DESC);

CREATE INDEX IF NOT EXISTS idx_meta_records_task
    ON metacognitive_records(task_id);

CREATE TABLE IF NOT EXISTS metacognitive_strategy_evals (
    eval_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    task_category TEXT NOT NULL,
    strategy_name TEXT NOT NULL,
    version INTEGER NOT NULL,
    artifact_digest_sha256 TEXT NOT NULL,
    baseline_success_rate REAL NOT NULL,
    candidate_success_rate REAL NOT NULL,
    baseline_mean_tokens REAL NOT NULL,
    candidate_mean_tokens REAL NOT NULL,
    sample_size INTEGER NOT NULL,
    verdict TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'proposed',
    trusted_criteria_sha256 TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_meta_strategy_scope_cat
    ON metacognitive_strategy_evals(scope, task_category, status, version DESC);

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (14, '0014_metacognition_memory', 0);
