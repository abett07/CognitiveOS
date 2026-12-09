-- Migration 0015: Dynamic Temporal World Model & Bounded Causal Reasoning (WM3, WM5)
-- Preserves single-writer SQLite WAL durability, provenance, temporal separation, and source deletion cascade.

CREATE TABLE IF NOT EXISTS wm_observations (
    obs_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    attribute TEXT NOT NULL,
    value_json TEXT NOT NULL,
    evidence_state TEXT NOT NULL CHECK (evidence_state IN (
        'observed_fact',
        'inferred_relation',
        'planned_change',
        'hypothesis',
        'contradicted'
    )),
    source_ref TEXT NOT NULL,
    event_time_ms INTEGER NOT NULL,
    observed_at_ms INTEGER NOT NULL,
    valid_from_ms INTEGER NOT NULL,
    valid_until_ms INTEGER,
    owner_confirmed INTEGER NOT NULL DEFAULT 0,
    superseded_by_obs_id TEXT,
    deleted_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_wm_obs_as_of
    ON wm_observations(scope, entity_id, attribute, deleted_at_ms, valid_from_ms DESC);

CREATE INDEX IF NOT EXISTS idx_wm_obs_source
    ON wm_observations(source_ref);

CREATE TABLE IF NOT EXISTS wm_causal_hypotheses (
    hypothesis_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    cause_desc TEXT NOT NULL,
    effect_desc TEXT NOT NULL,
    preconditions_json TEXT NOT NULL DEFAULT '[]',
    confounders_json TEXT NOT NULL DEFAULT '[]',
    cause_event_ms INTEGER NOT NULL,
    effect_event_ms INTEGER NOT NULL,
    temporal_order_verified INTEGER NOT NULL DEFAULT 0,
    intervention_evidence_ref TEXT,
    relation_strength TEXT NOT NULL CHECK (relation_strength IN (
        'correlation_only',
        'temporal_association',
        'intervention_supported'
    )),
    status TEXT NOT NULL CHECK (status IN ('hypothesis', 'verified', 'refuted')),
    uncertainty TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    deleted_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_wm_causal_scope
    ON wm_causal_hypotheses(scope, deleted_at_ms, created_at_ms DESC);

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (15, '0015_world_model_and_causal', 0);
