-- Migration 0012: Experience Reservoir, Dream Engine & Controlled Evolution Governor (Phases E1-E2)
-- Disabled / paused by default (`evolution_paused = 1`) until explicitly opted in by owner (`EVO-T01`).

CREATE TABLE IF NOT EXISTS evolution_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    evolution_paused INTEGER NOT NULL DEFAULT 1,
    pause_reason TEXT,
    daily_token_budget INTEGER NOT NULL DEFAULT 4096,
    tokens_used_total INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO evolution_state (id, evolution_paused, pause_reason, daily_token_budget, tokens_used_total, updated_at_ms)
VALUES (1, 1, 'disabled_by_default_opt_in_required', 4096, 0, 0);

CREATE TABLE IF NOT EXISTS experience_episodes (
    episode_id TEXT PRIMARY KEY,
    source_event_key TEXT NOT NULL UNIQUE,
    goal_id TEXT,
    task_id TEXT,
    scope TEXT NOT NULL,
    outcome_class TEXT NOT NULL CHECK (outcome_class IN ('verified_success','failed','blocked','cancelled','skipped','unknown_outcome')),
    evidence_sha256 TEXT NOT NULL,
    summary TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    deleted_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_experience_episodes_scope
    ON experience_episodes(scope, created_at_ms DESC);

CREATE TABLE IF NOT EXISTS dream_runs (
    run_id TEXT PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('queued','running','completed','cancelled','deferred','failed')),
    budget_tokens INTEGER NOT NULL,
    tokens_used INTEGER NOT NULL DEFAULT 0,
    summary TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_dream_runs_scope
    ON dream_runs(scope, created_at_ms DESC);

CREATE TABLE IF NOT EXISTS learning_proposals (
    proposal_id TEXT PRIMARY KEY,
    dream_run_id TEXT NOT NULL REFERENCES dream_runs(run_id),
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    target_record_id TEXT,
    expected_version INTEGER NOT NULL DEFAULT 1,
    version INTEGER NOT NULL DEFAULT 1,
    claim TEXT NOT NULL,
    source_refs_json TEXT NOT NULL,
    evidence_summary TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('requires_review','approved','rejected','invalidated','deferred')),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    decided_by TEXT
);

CREATE INDEX IF NOT EXISTS idx_learning_proposals_scope
    ON learning_proposals(scope, status, created_at_ms DESC);

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (12, '0012_dream_and_evolution', 0);
