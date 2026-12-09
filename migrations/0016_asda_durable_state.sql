-- Migration 0016: ASDA Durable State (CLOSE-04)
-- Explicitly versions ASDA registry CAS state and immutable capability gap identity.

CREATE TABLE IF NOT EXISTS asda_registry_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    revision INTEGER NOT NULL DEFAULT 0,
    checkpoint_json TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS asda_capability_gaps (
    gap_id TEXT PRIMARY KEY,
    originating_task_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    requested_capability TEXT NOT NULL,
    gap_kind TEXT NOT NULL,
    eligible_for_research INTEGER NOT NULL,
    record_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_asda_capability_gaps_scope_time
    ON asda_capability_gaps (scope, created_at_ms);

-- Safely preserve any row from legacy lazy-DDL `asda_registry_snapshots`
-- into `asda_registry_state` at revision 1, then drop the legacy table.
CREATE TABLE IF NOT EXISTS asda_registry_snapshots (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    checkpoint_json TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

INSERT OR IGNORE INTO asda_registry_state (id, revision, checkpoint_json, updated_at_ms)
SELECT id, 1, checkpoint_json, updated_at_ms
FROM asda_registry_snapshots;

DROP TABLE IF EXISTS asda_registry_snapshots;

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (16, '0016_asda_durable_state', 0);
