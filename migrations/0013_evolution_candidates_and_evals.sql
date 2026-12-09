-- Migration 0013: Phase E3 Versioned Prompt/Skill Candidates, Independent Evaluations & Exact-Digest Promotions

CREATE TABLE IF NOT EXISTS evolution_candidates (
    candidate_id TEXT PRIMARY KEY,
    parent_digest TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('prompt','skill')),
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    version INTEGER NOT NULL,
    content_json TEXT NOT NULL,
    artifact_digest_sha256 TEXT NOT NULL,
    allowed_tools_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('proposed','evaluating','review_ready','rejected','active','rolled_back')),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE(kind, scope, name, version)
);

CREATE INDEX IF NOT EXISTS idx_evolution_candidates_scope
    ON evolution_candidates(scope, kind, name, version DESC);

CREATE TABLE IF NOT EXISTS evolution_evaluations (
    eval_id TEXT PRIMARY KEY,
    candidate_id TEXT NOT NULL REFERENCES evolution_candidates(candidate_id),
    candidate_digest_sha256 TEXT NOT NULL,
    baseline_digest_sha256 TEXT NOT NULL,
    suite_version TEXT NOT NULL,
    dev_passed INTEGER NOT NULL,
    dev_total INTEGER NOT NULL,
    held_out_passed INTEGER NOT NULL,
    held_out_total INTEGER NOT NULL,
    verdict TEXT NOT NULL CHECK (verdict IN ('pass','fail','inconclusive','blocked')),
    failure_category TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS evolution_promotions (
    promotion_id TEXT PRIMARY KEY,
    candidate_id TEXT NOT NULL REFERENCES evolution_candidates(candidate_id),
    approved_digest_sha256 TEXT NOT NULL,
    eval_id TEXT NOT NULL REFERENCES evolution_evaluations(eval_id),
    prior_active_candidate_id TEXT,
    approval_expires_at_ms INTEGER NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('active','rolled_back','revoked')),
    decided_by TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (13, '0013_evolution_candidates_and_evals', 0);
