-- Explicit owner grant for a fixed, local-only overdue-commitment recipe.
-- Old responsibility activation remains record-only.
CREATE TABLE responsibility_followup_grants (
 responsibility_id TEXT NOT NULL REFERENCES responsibilities(responsibility_id),
 version INTEGER NOT NULL,
 scope TEXT NOT NULL,
 quiet_start INTEGER NOT NULL CHECK(quiet_start BETWEEN 0 AND 23),
 quiet_end INTEGER NOT NULL CHECK(quiet_end BETWEEN 0 AND 23),
 authority_sha256 TEXT NOT NULL,
 eligible_after_ms INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(responsibility_id,version)
);
CREATE TABLE responsibility_followup_runs (
 responsibility_id TEXT NOT NULL,
 version INTEGER NOT NULL,
 scope TEXT NOT NULL,
 scheduled_ms INTEGER NOT NULL,
 finished_ms INTEGER NOT NULL,
 outcome TEXT NOT NULL CHECK(outcome IN ('delivered','no_due','missed','budget_exhausted')),
 overdue_count INTEGER CHECK(overdue_count BETWEEN 0 AND 101),
 notification_id TEXT REFERENCES notifications(notification_id),
 authority_sha256 TEXT NOT NULL,
 PRIMARY KEY(responsibility_id,version,scheduled_ms),
 FOREIGN KEY(responsibility_id,version) REFERENCES responsibility_followup_grants(responsibility_id,version)
);
CREATE INDEX responsibility_followup_runs_daily ON responsibility_followup_runs(responsibility_id,finished_ms);
INSERT INTO schema_migrations(version,name,applied_at_ms) VALUES(20,'0020_responsibility_followups',0);
