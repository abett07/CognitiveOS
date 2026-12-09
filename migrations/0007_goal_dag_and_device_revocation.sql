-- Migration 0007: Hierarchical Goal DAG, Dynamic Replanning, and Worker Device Revocation
-- (Increment A: COG-01, COG-02, AGT-01, AGT-08, SEC-02)

CREATE TABLE IF NOT EXISTS goal_nodes (
    node_id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL REFERENCES goals(goal_id),
    parent_node_id TEXT REFERENCES goal_nodes(node_id),
    title TEXT NOT NULL,
    action_kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    payload_sha256 TEXT NOT NULL,
    approval_digest_sha256 TEXT,
    status TEXT NOT NULL CHECK (status IN (
        'pending',
        'ready',
        'completed',
        'failed',
        'blocked',
        'cancelled'
    )),
    output_json TEXT,
    status_reason TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_goal_nodes_goal
    ON goal_nodes(goal_id, created_at_ms, node_id);

CREATE TABLE IF NOT EXISTS goal_node_deps (
    node_id TEXT NOT NULL REFERENCES goal_nodes(node_id),
    depends_on_node_id TEXT NOT NULL REFERENCES goal_nodes(node_id),
    PRIMARY KEY (node_id, depends_on_node_id)
);

CREATE TABLE IF NOT EXISTS revoked_workers (
    worker_id TEXT PRIMARY KEY,
    revoked_at_ms INTEGER NOT NULL,
    reason TEXT NOT NULL
);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (7, '0007_goal_dag_and_device_revocation', 0);
