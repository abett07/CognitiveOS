-- 0017: FTS5 indexes for universal search (Phase 2 slice B).
-- The pre-existing memory_fts table already covers memory facts; these
-- tables cover the remaining universal-search sources (thread titles,
-- thread message bodies, commitments, tasks, artifacts, goals, inbox).
-- Each index is kept in sync by AFTER INSERT/DELETE/UPDATE triggers, so
-- every write path (API, CLI, worker, branch/copy) re-indexes atomically
-- in the same transaction -- no application code maintains these tables.
-- Backfill covers rows written before this migration.

CREATE VIRTUAL TABLE IF NOT EXISTS thread_fts USING fts5(
    thread_id UNINDEXED,
    title
);
CREATE TRIGGER IF NOT EXISTS trg_thread_fts_ai AFTER INSERT ON conversation_threads BEGIN
    INSERT INTO thread_fts(thread_id, title) VALUES (NEW.thread_id, NEW.title);
END;
CREATE TRIGGER IF NOT EXISTS trg_thread_fts_ad AFTER DELETE ON conversation_threads BEGIN
    DELETE FROM thread_fts WHERE thread_id = OLD.thread_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_thread_fts_au AFTER UPDATE OF title ON conversation_threads BEGIN
    DELETE FROM thread_fts WHERE thread_id = OLD.thread_id;
    INSERT INTO thread_fts(thread_id, title) VALUES (NEW.thread_id, NEW.title);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS thread_message_fts USING fts5(
    message_id UNINDEXED,
    content
);
CREATE TRIGGER IF NOT EXISTS trg_thread_message_fts_ai AFTER INSERT ON conversation_messages BEGIN
    INSERT INTO thread_message_fts(message_id, content) VALUES (NEW.message_id, NEW.content);
END;
CREATE TRIGGER IF NOT EXISTS trg_thread_message_fts_ad AFTER DELETE ON conversation_messages BEGIN
    DELETE FROM thread_message_fts WHERE message_id = OLD.message_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_thread_message_fts_au AFTER UPDATE OF content ON conversation_messages BEGIN
    DELETE FROM thread_message_fts WHERE message_id = OLD.message_id;
    INSERT INTO thread_message_fts(message_id, content) VALUES (NEW.message_id, NEW.content);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS commitment_fts USING fts5(
    commitment_id UNINDEXED,
    title,
    outcome_note
);
CREATE TRIGGER IF NOT EXISTS trg_commitment_fts_ai AFTER INSERT ON commitments BEGIN
    INSERT INTO commitment_fts(commitment_id, title, outcome_note)
    VALUES (NEW.commitment_id, NEW.title, NEW.outcome_note);
END;
CREATE TRIGGER IF NOT EXISTS trg_commitment_fts_ad AFTER DELETE ON commitments BEGIN
    DELETE FROM commitment_fts WHERE commitment_id = OLD.commitment_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_commitment_fts_au AFTER UPDATE OF title, outcome_note ON commitments BEGIN
    DELETE FROM commitment_fts WHERE commitment_id = OLD.commitment_id;
    INSERT INTO commitment_fts(commitment_id, title, outcome_note)
    VALUES (NEW.commitment_id, NEW.title, NEW.outcome_note);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS task_fts USING fts5(
    task_id UNINDEXED,
    input_ref,
    status_reason
);
CREATE TRIGGER IF NOT EXISTS trg_task_fts_ai AFTER INSERT ON tasks BEGIN
    INSERT INTO task_fts(task_id, input_ref, status_reason)
    VALUES (NEW.task_id, NEW.input_ref, NEW.status_reason);
END;
CREATE TRIGGER IF NOT EXISTS trg_task_fts_ad AFTER DELETE ON tasks BEGIN
    DELETE FROM task_fts WHERE task_id = OLD.task_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_task_fts_au AFTER UPDATE OF input_ref, status_reason ON tasks BEGIN
    DELETE FROM task_fts WHERE task_id = OLD.task_id;
    INSERT INTO task_fts(task_id, input_ref, status_reason)
    VALUES (NEW.task_id, NEW.input_ref, NEW.status_reason);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS artifact_fts USING fts5(
    artifact_id UNINDEXED,
    title,
    content
);
CREATE TRIGGER IF NOT EXISTS trg_artifact_fts_ai AFTER INSERT ON workspace_artifacts BEGIN
    INSERT INTO artifact_fts(artifact_id, title, content)
    VALUES (NEW.artifact_id, NEW.title, CASE WHEN NEW.artifact_id LIKE 'xlsx-task-%' THEN '' ELSE NEW.content END);
END;
CREATE TRIGGER IF NOT EXISTS trg_artifact_fts_ad AFTER DELETE ON workspace_artifacts BEGIN
    DELETE FROM artifact_fts WHERE artifact_id = OLD.artifact_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_artifact_fts_au AFTER UPDATE OF title, content ON workspace_artifacts BEGIN
    DELETE FROM artifact_fts WHERE artifact_id = OLD.artifact_id;
    INSERT INTO artifact_fts(artifact_id, title, content)
    VALUES (NEW.artifact_id, NEW.title, CASE WHEN NEW.artifact_id LIKE 'xlsx-task-%' THEN '' ELSE NEW.content END);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS goal_fts USING fts5(
    goal_id UNINDEXED,
    input_ref,
    goal_kind
);
CREATE TRIGGER IF NOT EXISTS trg_goal_fts_ai AFTER INSERT ON goals BEGIN
    INSERT INTO goal_fts(goal_id, input_ref, goal_kind)
    VALUES (NEW.goal_id, NEW.input_ref, NEW.goal_kind);
END;
CREATE TRIGGER IF NOT EXISTS trg_goal_fts_ad AFTER DELETE ON goals BEGIN
    DELETE FROM goal_fts WHERE goal_id = OLD.goal_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_goal_fts_au AFTER UPDATE OF input_ref, goal_kind ON goals BEGIN
    DELETE FROM goal_fts WHERE goal_id = OLD.goal_id;
    INSERT INTO goal_fts(goal_id, input_ref, goal_kind)
    VALUES (NEW.goal_id, NEW.input_ref, NEW.goal_kind);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS inbox_fts USING fts5(
    inbox_id UNINDEXED,
    raw_text
);
CREATE TRIGGER IF NOT EXISTS trg_inbox_fts_ai AFTER INSERT ON inbox_items BEGIN
    INSERT INTO inbox_fts(inbox_id, raw_text) VALUES (NEW.inbox_id, NEW.raw_text);
END;
CREATE TRIGGER IF NOT EXISTS trg_inbox_fts_ad AFTER DELETE ON inbox_items BEGIN
    DELETE FROM inbox_fts WHERE inbox_id = OLD.inbox_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_inbox_fts_au AFTER UPDATE OF raw_text ON inbox_items BEGIN
    DELETE FROM inbox_fts WHERE inbox_id = OLD.inbox_id;
    INSERT INTO inbox_fts(inbox_id, raw_text) VALUES (NEW.inbox_id, NEW.raw_text);
END;

INSERT INTO thread_fts(thread_id, title)
SELECT thread_id, title FROM conversation_threads;
INSERT INTO thread_message_fts(message_id, content)
SELECT message_id, content FROM conversation_messages;
INSERT INTO commitment_fts(commitment_id, title, outcome_note)
SELECT commitment_id, title, outcome_note FROM commitments;
INSERT INTO task_fts(task_id, input_ref, status_reason)
SELECT task_id, input_ref, status_reason FROM tasks;
INSERT INTO artifact_fts(artifact_id, title, content)
SELECT artifact_id, title, CASE WHEN artifact_id LIKE 'xlsx-task-%' THEN '' ELSE content END FROM workspace_artifacts;
INSERT INTO goal_fts(goal_id, input_ref, goal_kind)
SELECT goal_id, input_ref, goal_kind FROM goals;
INSERT INTO inbox_fts(inbox_id, raw_text)
SELECT inbox_id, raw_text FROM inbox_items;

CREATE VIRTUAL TABLE IF NOT EXISTS project_fts USING fts5(project_id UNINDEXED, name);
CREATE TRIGGER IF NOT EXISTS trg_project_fts_ai AFTER INSERT ON projects BEGIN
    INSERT INTO project_fts(project_id, name) VALUES (NEW.project_id, NEW.name);
END;
CREATE TRIGGER IF NOT EXISTS trg_project_fts_ad AFTER DELETE ON projects BEGIN
    DELETE FROM project_fts WHERE project_id=OLD.project_id;
END;
CREATE TRIGGER IF NOT EXISTS trg_project_fts_au AFTER UPDATE OF name ON projects BEGIN
    DELETE FROM project_fts WHERE project_id=OLD.project_id;
    INSERT INTO project_fts(project_id, name) VALUES (NEW.project_id, NEW.name);
END;
INSERT INTO project_fts(project_id, name) SELECT project_id, name FROM projects;

INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
VALUES (17, '0017_universal_search_fts', 0);
