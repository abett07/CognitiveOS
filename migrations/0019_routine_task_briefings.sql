-- Explicit owner grant for one local recipe and one tested revision.
CREATE TABLE routine_task_briefings (
    routine_id TEXT PRIMARY KEY REFERENCES routines(routine_id),
    version INTEGER NOT NULL,
    scope TEXT NOT NULL,
    authority_sha256 TEXT NOT NULL,
    quiet_start INTEGER NOT NULL CHECK (quiet_start BETWEEN 0 AND 23),
    quiet_end INTEGER NOT NULL CHECK (quiet_end BETWEEN 0 AND 23)
);

ALTER TABLE routine_runs ADD COLUMN definition_version INTEGER;
ALTER TABLE routine_runs ADD COLUMN occurrence_scope TEXT;
ALTER TABLE routine_runs ADD COLUMN authority_sha256 TEXT;
ALTER TABLE routine_runs ADD COLUMN due_ms INTEGER;
ALTER TABLE routine_runs ADD COLUMN task_id TEXT REFERENCES tasks(task_id);
ALTER TABLE routine_runs ADD COLUMN eligible_ms INTEGER;
ALTER TABLE routine_runs ADD COLUMN notification_id TEXT REFERENCES notifications(notification_id);

CREATE UNIQUE INDEX routine_scheduled_occurrence
    ON routine_runs(routine_id, definition_version, occurrence_scope, due_ms)
    WHERE due_ms IS NOT NULL;
CREATE INDEX routine_pending_delivery
    ON routine_runs(state, eligible_ms) WHERE eligible_ms IS NOT NULL;
CREATE INDEX routine_delivery_budget
    ON routine_runs(routine_id, finished_at_ms) WHERE notification_id IS NOT NULL;
CREATE INDEX tasks_scoped_queue ON tasks(scope, status)
    WHERE task_id NOT GLOB 'task-briefing-*';

-- Protect the queue boundary even if an alternative lease caller selects
-- a controller-owned task without applying the ordinary dispatch filter.
CREATE TRIGGER prevent_briefing_worker_lease BEFORE UPDATE OF lease_worker_id, status ON tasks
WHEN NEW.task_id GLOB 'task-briefing-*' AND
    (NEW.lease_worker_id IS NOT NULL OR NEW.status IN ('leased','planning','executing','verifying'))
BEGIN
    SELECT RAISE(ABORT,'local task briefing is controller owned');
END;

CREATE TRIGGER retire_routine_task_briefing AFTER UPDATE OF version, state ON routines
WHEN NEW.version <> OLD.version OR NEW.state IN ('disabled', 'deleted')
BEGIN
    UPDATE routine_runs SET state='cancelled', eligible_ms=NULL,
        outcome_note='Routine disabled, deleted or superseded', finished_at_ms=NEW.updated_at_ms
    WHERE routine_id=NEW.routine_id AND due_ms IS NOT NULL AND state='queued';
    DELETE FROM routine_task_briefings WHERE routine_id=NEW.routine_id;
END;

-- A controller-owned goal has one local task. Keep the run, queue, goal
-- and history consistent, including owner cancellations from either surface.
CREATE UNIQUE INDEX routine_run_task ON routine_runs(task_id) WHERE task_id IS NOT NULL;
CREATE TRIGGER settle_task_briefing AFTER UPDATE OF state ON routine_runs
WHEN OLD.state='queued' AND NEW.state IN ('cancelled','failed','succeeded')
    AND EXISTS (SELECT 1 FROM tasks WHERE task_id=NEW.task_id AND status='queued')
BEGIN
    UPDATE tasks SET status=CASE NEW.state WHEN 'succeeded' THEN 'completed' ELSE NEW.state END,
        status_reason=NEW.outcome_note, version=version+1, updated_at_ms=NEW.finished_at_ms
    WHERE task_id=NEW.task_id;
    INSERT INTO task_history(task_id,from_status,to_status,lease_generation,reason,correlation_id,recorded_at_ms)
        SELECT task_id,'queued',status,lease_generation,status_reason,'corr-' || goal_id,updated_at_ms
        FROM tasks WHERE task_id=NEW.task_id;
    UPDATE goals SET status=CASE
        WHEN EXISTS (SELECT 1 FROM tasks WHERE goal_id=goals.goal_id AND status='failed') THEN 'failed'
        WHEN EXISTS (SELECT 1 FROM tasks WHERE goal_id=goals.goal_id AND status='cancelled') THEN 'cancelled'
        ELSE 'completed' END, updated_at_ms=NEW.finished_at_ms
    WHERE goal_id=(SELECT goal_id FROM tasks WHERE task_id=NEW.task_id)
        AND status IN ('active','suspended')
        AND NOT EXISTS (SELECT 1 FROM tasks WHERE goal_id=goals.goal_id
            AND status NOT IN ('completed','failed','cancelled'));
END;

CREATE TRIGGER cancel_task_briefing AFTER UPDATE OF status ON tasks
WHEN NEW.status='cancelled' AND OLD.status<>'cancelled'
BEGIN
    UPDATE routine_runs SET state='cancelled', eligible_ms=NULL, finished_at_ms=NEW.updated_at_ms,
        outcome_note='Owner cancelled queued task'
    WHERE task_id=NEW.task_id AND state='queued';
END;

INSERT INTO schema_migrations(version, name, applied_at_ms)
VALUES (19, '0019_routine_task_briefings', 0);
