CREATE TABLE IF NOT EXISTS world_fact_sources (
    record_id TEXT PRIMARY KEY REFERENCES memory_records(record_id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    relation TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_world_subject_relation ON world_fact_sources(subject,relation);
INSERT OR IGNORE INTO schema_migrations(version,name,applied_at_ms)
VALUES (4,'0004_world_facts',0);

CREATE TABLE IF NOT EXISTS world_context (
    scope TEXT NOT NULL,
    subject TEXT NOT NULL,
    relation TEXT NOT NULL,
    built_at INTEGER NOT NULL,
    valid_until INTEGER,
    answer_json TEXT NOT NULL,
    PRIMARY KEY(scope,subject,relation)
);
CREATE TRIGGER IF NOT EXISTS world_source_added AFTER INSERT ON world_fact_sources BEGIN
    DELETE FROM world_context WHERE subject=NEW.subject AND relation=NEW.relation
      AND scope=(SELECT scope FROM memory_records WHERE record_id=NEW.record_id);
END;
CREATE TRIGGER IF NOT EXISTS world_memory_changed BEFORE UPDATE ON memory_records BEGIN
    DELETE FROM world_context WHERE scope=OLD.scope AND (subject,relation) IN
        (SELECT subject,relation FROM world_fact_sources WHERE record_id=OLD.record_id);
END;
CREATE TRIGGER IF NOT EXISTS world_memory_removed BEFORE DELETE ON memory_records BEGIN
    DELETE FROM world_context WHERE scope=OLD.scope AND (subject,relation) IN
        (SELECT subject,relation FROM world_fact_sources WHERE record_id=OLD.record_id);
END;
CREATE INDEX IF NOT EXISTS idx_memory_derivation_child
    ON memory_derivations(derived_kind,derived_ref,parent_record_id);
