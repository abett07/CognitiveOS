-- Migration 0010: Durable Versioned Workflows, Subtask Delegation, Shared Workspace,
-- Compensation Records, and Skill Registry with Regression Gates
-- (Increment C Complete: AUT-01/02/05/06/07, AGT-02/04/09/10, LRN-02/04)

CREATE TABLE IF NOT EXISTS workflow_versions (
    workflow_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    definition_json TEXT NOT NULL,
    definition_sha256 TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('disabled', 'tested', 'active', 'rolled_back')),
    test_passed INTEGER NOT NULL DEFAULT 0 CHECK (test_passed IN (0, 1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, version)
);

CREATE TABLE IF NOT EXISTS workflow_runs (
    run_id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL,
    workflow_version INTEGER NOT NULL,
    trigger_event_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'running',
        'awaiting_human',
        'completed',
        'failed',
        'ambiguous',
        'compensated'
    )),
    current_step_idx INTEGER NOT NULL DEFAULT 0,
    state_json TEXT NOT NULL,
    status_reason TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (workflow_id, trigger_event_id)
);

CREATE TABLE IF NOT EXISTS delegated_subtasks (
    subtask_id TEXT PRIMARY KEY,
    parent_goal_id TEXT NOT NULL REFERENCES goals(goal_id),
    delegate_role TEXT NOT NULL,
    scope TEXT NOT NULL,
    granted_actions_json TEXT NOT NULL,
    max_tokens INTEGER NOT NULL,
    deadline_ms INTEGER NOT NULL,
    input_json TEXT NOT NULL,
    output_json TEXT,
    status TEXT NOT NULL CHECK (status IN ('queued', 'completed', 'failed')),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS task_workspace_links (
    link_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    role TEXT NOT NULL,
    scope TEXT NOT NULL,
    artifact_kind TEXT NOT NULL,
    artifact_ref TEXT NOT NULL,
    provenance_ref TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS compensation_records (
    comp_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES workflow_runs(run_id),
    step_id TEXT NOT NULL,
    irreversible_external INTEGER NOT NULL CHECK (irreversible_external IN (0, 1)),
    compensating_action TEXT,
    status TEXT NOT NULL CHECK (status IN ('registered', 'executed', 'irreversible_blocked')),
    approval_ref TEXT,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS skill_registry (
    skill_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    permissions_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    regression_passed INTEGER NOT NULL DEFAULT 0 CHECK (regression_passed IN (0, 1)),
    regression_summary TEXT,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (skill_id, version)
);

INSERT OR IGNORE INTO schema_migrations(version, name, applied_at_ms)
VALUES (10, '0010_increment_c_automation_and_skills', 0);
