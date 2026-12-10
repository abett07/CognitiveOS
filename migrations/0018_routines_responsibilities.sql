-- 0018: routines + responsibilities as versioned, reviewable records
-- (Phase 3 slice A) + the notifications `dismissed` state (Phase 2 slice B
-- follow-up, deferred there pending a schema change).
--
-- Design: TWO tables, not one unified table. Routines and responsibilities
-- share a definition shape (validated by one function in
-- crates/memory/src/routines.rs) but have different state machines and CHECK
-- constraints -- routine: draft/tested/scheduled/paused/disabled/deleted;
-- responsibility: draft/active/paused/completed/disabled/deleted -- and only
-- routines have fixture tests and run history. The existing schema convention
-- is one table per entity (goals/tasks/commitments/notifications), so two
-- tables keep each CHECK tight instead of a union CHECK validated in code.
--
-- Records are never hard-deleted in this slice: DELETE moves the record to
-- state `deleted` and versions + runs are retained for audit (the delete
-- endpoint returns a receipt with the retained counts).
--
-- Stale-data / missed-execution policy (per the reference research: Grok Bot
-- six-point routine confirmation, typed stale-data policy defaulting to
-- fail-and-report; ChatGPT Tasks test-before-schedule):
--   stale_data_policy: 'fail' | 'use_stale_labelled' | 'use_cached'
--     (default 'fail' -- never silently use old data)
--   missed_execution_policy: 'report' | 'catch_up'
--     (default 'report' -- a missed run is reported, never silently caught up)
--
-- Timezones are IANA names; schedules are 5-field cron expressions. The
-- application layer (crates/memory/src/routines.rs) parses the cron, loads
-- the TZif zone file, and computes next_run_ms -- SQLite stores the result,
-- it does not compute it.
--
-- Routines: draft -> tested (passing fixture test) -> scheduled (explicit
-- owner activation) -> paused -> scheduled; edit snapshots the prior version
-- and returns the record to draft (re-test required).
-- Responsibilities: draft -> active -> paused -> completed/disabled. They
-- execute NOTHING in this slice (scheduling/execution wiring is a later
-- slice); the API says so honestly and records no runs for them.

CREATE TABLE IF NOT EXISTS routines (
    routine_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    objective TEXT NOT NULL,
    scope TEXT NOT NULL,
    owner TEXT NOT NULL DEFAULT 'owner',
    trigger_kind TEXT CHECK (trigger_kind IN ('schedule', 'event')),
    schedule TEXT,
    timezone TEXT,
    event_source TEXT,
    event_name TEXT,
    event_filter TEXT,
    allowed_sources TEXT NOT NULL DEFAULT '[]',
    approval_boundary TEXT,
    expected_output TEXT,
    budget_json TEXT NOT NULL DEFAULT '{"max_runs_per_day":10,"max_minutes_per_run":30,"max_actions_per_run":20}',
    success_condition TEXT,
    stop_condition TEXT,
    stale_data_policy TEXT NOT NULL DEFAULT 'fail' CHECK (stale_data_policy IN (
        'fail',
        'use_stale_labelled',
        'use_cached'
    )),
    missed_execution_policy TEXT NOT NULL DEFAULT 'report' CHECK (missed_execution_policy IN (
        'report',
        'catch_up'
    )),
    requires_approval_for TEXT NOT NULL DEFAULT '[]',
    state TEXT NOT NULL DEFAULT 'draft' CHECK (state IN (
        'draft',
        'tested',
        'scheduled',
        'paused',
        'disabled',
        'deleted'
    )),
    paused_from TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    definition_complete INTEGER NOT NULL DEFAULT 0 CHECK (definition_complete IN (0, 1)),
    validation_notes TEXT NOT NULL DEFAULT '[]',
    fixture_test_passed INTEGER NOT NULL DEFAULT 0 CHECK (fixture_test_passed IN (0, 1)),
    fixture_tested_at_ms INTEGER,
    next_run_ms INTEGER,
    last_run_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_routines_state_next
    ON routines (state, next_run_ms);

-- Prior versions of a routine: one row per superseded version, holding the
-- full record snapshot as JSON. The live row always holds the current version.
CREATE TABLE IF NOT EXISTS routine_versions (
    routine_id TEXT NOT NULL REFERENCES routines (routine_id),
    version INTEGER NOT NULL,
    snapshot_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (routine_id, version)
);

-- Per-run outcomes for routines (fixture tests and manual runs in this
-- slice; scheduled runs once the Phase 3 slice B executor exists).
-- state 'queued' means recorded and awaiting an executor; no work has been
-- performed for a queued run. No executor exists in this slice.
CREATE TABLE IF NOT EXISTS routine_runs (
    run_id TEXT PRIMARY KEY,
    routine_id TEXT NOT NULL REFERENCES routines (routine_id),
    trigger TEXT NOT NULL CHECK (trigger IN (
        'scheduled',
        'manual',
        'event',
        'fixture_test'
    )),
    state TEXT NOT NULL CHECK (state IN (
        'queued',
        'running',
        'succeeded',
        'failed',
        'cancelled'
    )),
    checklist_json TEXT NOT NULL DEFAULT '[]',
    outcome_note TEXT NOT NULL DEFAULT '',
    started_at_ms INTEGER NOT NULL,
    finished_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_routine_runs_routine
    ON routine_runs (routine_id, started_at_ms DESC);

CREATE TABLE IF NOT EXISTS responsibilities (
    responsibility_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    objective TEXT NOT NULL,
    scope TEXT NOT NULL,
    owner TEXT NOT NULL DEFAULT 'owner',
    trigger_kind TEXT CHECK (trigger_kind IN ('schedule', 'event')),
    schedule TEXT,
    timezone TEXT,
    event_source TEXT,
    event_name TEXT,
    event_filter TEXT,
    allowed_sources TEXT NOT NULL DEFAULT '[]',
    approval_boundary TEXT,
    expected_output TEXT,
    budget_json TEXT NOT NULL DEFAULT '{"max_runs_per_day":10,"max_minutes_per_run":30,"max_actions_per_run":20}',
    success_condition TEXT,
    stop_condition TEXT,
    stale_data_policy TEXT NOT NULL DEFAULT 'fail' CHECK (stale_data_policy IN (
        'fail',
        'use_stale_labelled',
        'use_cached'
    )),
    missed_execution_policy TEXT NOT NULL DEFAULT 'report' CHECK (missed_execution_policy IN (
        'report',
        'catch_up'
    )),
    requires_approval_for TEXT NOT NULL DEFAULT '[]',
    state TEXT NOT NULL DEFAULT 'draft' CHECK (state IN (
        'draft',
        'active',
        'paused',
        'completed',
        'disabled',
        'deleted'
    )),
    paused_from TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    definition_complete INTEGER NOT NULL DEFAULT 0 CHECK (definition_complete IN (0, 1)),
    validation_notes TEXT NOT NULL DEFAULT '[]',
    next_run_ms INTEGER,
    last_run_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_responsibilities_state
    ON responsibilities (state, updated_at_ms DESC);

CREATE TABLE IF NOT EXISTS responsibility_versions (
    responsibility_id TEXT NOT NULL REFERENCES responsibilities (responsibility_id),
    version INTEGER NOT NULL,
    snapshot_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (responsibility_id, version)
);

-- Notifications `dismissed` state (Slice B follow-up). SQLite cannot widen a
-- CHECK in place, so the table is rebuilt; no trigger or FTS table references
-- `notifications`, so the rebuild is a plain copy. `dismissed_at_ms` records
-- the server time of the dismiss, mirroring `acked_at_ms`.
CREATE TABLE IF NOT EXISTS notifications_new (
    notification_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'queued',
        'delivered',
        'deferred_quiet_hours',
        'acknowledged',
        'dismissed'
    )),
    quiet_start_hour INTEGER,
    quiet_end_hour INTEGER,
    created_at_ms INTEGER NOT NULL,
    acked_at_ms INTEGER,
    dismissed_at_ms INTEGER
);

INSERT INTO notifications_new (
    notification_id, scope, title, body, status, quiet_start_hour,
    quiet_end_hour, created_at_ms, acked_at_ms, dismissed_at_ms
) SELECT
    notification_id, scope, title, body, status, quiet_start_hour,
    quiet_end_hour, created_at_ms, acked_at_ms, NULL
FROM notifications;

DROP TABLE notifications;

ALTER TABLE notifications_new RENAME TO notifications;

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (18, '0018_routines_responsibilities', 0);
