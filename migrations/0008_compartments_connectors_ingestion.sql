-- Migration 0008: Context Compartments, Connector Lifecycle Manager, and Local Source Ingestion
-- (Increment B: MEM-08, INT-01, MEM-12, UI-03)

CREATE TABLE IF NOT EXISTS compartments (
    compartment_id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('personal', 'career', 'project')),
    scope TEXT NOT NULL UNIQUE,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS compartment_grants (
    from_compartment_id TEXT NOT NULL REFERENCES compartments(compartment_id),
    to_compartment_id TEXT NOT NULL REFERENCES compartments(compartment_id),
    granted_at_ms INTEGER NOT NULL,
    PRIMARY KEY (from_compartment_id, to_compartment_id)
);

CREATE TABLE IF NOT EXISTS connectors (
    connector_id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    display_name TEXT NOT NULL,
    scopes_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1)),
    token_ref TEXT,
    last_health_status TEXT,
    last_health_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ingested_sources (
    source_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    content_sha256 TEXT NOT NULL,
    byte_len INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1,
    removed INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0, 1)),
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ingested_sources_scope
    ON ingested_sources(scope, removed);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (8, '0008_compartments_connectors_ingestion', 0);
