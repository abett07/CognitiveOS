-- Migration 0011: Increment D Personal Intelligence Depth
-- (COG-03/05/06/07/09/10/15, MEM-01/05/06/10/13, RES-01..04, PERS-11/13)

CREATE TABLE IF NOT EXISTS temporal_facts (
    fact_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    subject TEXT NOT NULL,
    predicate TEXT NOT NULL,
    value TEXT NOT NULL,
    observed_at_ms INTEGER NOT NULL,
    valid_from_ms INTEGER NOT NULL,
    valid_until_ms INTEGER,
    source_ref TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_temporal_facts_scope
    ON temporal_facts(scope, valid_from_ms, valid_until_ms);

CREATE TABLE IF NOT EXISTS derived_conclusions (
    conclusion_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    statement TEXT NOT NULL,
    source_fact_id TEXT NOT NULL REFERENCES temporal_facts(fact_id),
    stale INTEGER NOT NULL DEFAULT 0 CHECK (stale IN (0, 1)),
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS proactive_suggestions (
    suggestion_id TEXT PRIMARY KEY,
    dedup_key TEXT NOT NULL UNIQUE,
    scope TEXT NOT NULL,
    text TEXT NOT NULL,
    evidence_age_ms INTEGER NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'shown',
        'suppressed_quiet',
        'suppressed_budget',
        'suppressed_stale',
        'dismissed'
    )),
    day_bucket TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS decision_journal (
    decision_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    choice TEXT NOT NULL,
    alternatives_json TEXT NOT NULL,
    evidence_refs_json TEXT NOT NULL,
    outcome_note TEXT,
    revision_of_id TEXT REFERENCES decision_journal(decision_id),
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS entity_relations (
    rel_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    from_entity TEXT NOT NULL,
    relation TEXT NOT NULL,
    to_entity TEXT NOT NULL,
    valid_from_ms INTEGER NOT NULL,
    valid_until_ms INTEGER
);

CREATE TABLE IF NOT EXISTS entity_merges (
    merge_id TEXT PRIMARY KEY,
    canonical_entity TEXT NOT NULL,
    alias_entity TEXT NOT NULL UNIQUE,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS research_sources (
    source_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    url TEXT NOT NULL UNIQUE,
    fetched_at_ms INTEGER NOT NULL,
    published_at_ms INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    excerpt TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS projects (
    project_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('active', 'paused', 'completed')),
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS project_items (
    item_id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    title TEXT NOT NULL,
    lane TEXT NOT NULL CHECK (lane IN ('todo', 'in_progress', 'done')),
    goal_id TEXT,
    updated_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (11, '0011_increment_d_intelligence', 0);
