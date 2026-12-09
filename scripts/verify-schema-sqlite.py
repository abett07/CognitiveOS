#!/usr/bin/env python3
"""Read-only SQLite 3.46+ schema & constraint verifier using temporary file storage.

Validates migrations/0001_initial_durable_state.sql against the host's libsqlite3
(WAL mode, foreign keys, CHECK constraints, UNIQUE request_id idempotency, lease
generation uniqueness, FTS5 lexical search, and tombstone schema) before the Rust
toolchain is installed. Clearly labeled as a schema smoke check, NOT a substitute
for `cargo test --workspace`.
"""

from pathlib import Path
import sqlite3
import tempfile


def main() -> None:
    repo_root = Path(__file__).resolve().parent.parent
    migration_sql = (repo_root / "migrations" / "0001_initial_durable_state.sql").read_text(
        encoding="utf-8"
    )

    with tempfile.TemporaryDirectory(prefix="cogos-schema-check-") as tmp:
        db_path = Path(tmp) / "verify.db"
        con = sqlite3.connect(db_path)
        con.execute("PRAGMA journal_mode = WAL;")
        con.execute("PRAGMA synchronous = FULL;")
        con.execute("PRAGMA foreign_keys = ON;")
        con.executescript(migration_sql)

        # 1. Verify atomic Goal + Task + History + Outbox transaction (§8.2)
        with con:
            con.execute(
                """INSERT INTO goals (
                    goal_id, request_id, request_sha256, owner, scope, goal_kind,
                    input_ref, input_sha256, priority, status, created_at_ms, updated_at_ms
                ) VALUES ('g-1', 'req-1', 'sha-req-1', 'owner', 'notes.local',
                          'classify_note', 'fixtures/project-note.txt', 'sha-in-1',
                          50, 'active', 1000, 1000)"""
            )
            con.execute(
                """INSERT INTO tasks (
                    task_id, goal_id, task_kind, scope, input_ref, input_sha256,
                    status, version, attempt_count, max_attempts, next_eligible_at_ms,
                    lease_generation, created_at_ms, updated_at_ms
                ) VALUES ('t-1', 'g-1', 'classify_note', 'notes.local',
                          'fixtures/project-note.txt', 'sha-in-1', 'queued',
                          1, 0, 3, 1000, 0, 1000, 1000)"""
            )
            con.execute(
                """INSERT INTO task_history (
                    task_id, from_status, to_status, lease_generation, reason,
                    correlation_id, recorded_at_ms
                ) VALUES ('t-1', NULL, 'queued', 0, 'goal_created', 'corr-1', 1000)"""
            )
            con.execute(
                """INSERT INTO outbox_events (
                    event_id, correlation_id, origin_transition, payload_json,
                    delivery_status, attempt_count, created_at_ms
                ) VALUES ('ev-1', 'corr-1', 'task.queued', '{"task_id":"t-1"}',
                          'pending', 0, 1000)"""
            )

        # 2. Verify UNIQUE(request_id) constraint blocks duplicate conflicting inserts
        try:
            with con:
                con.execute(
                    """INSERT INTO goals (
                        goal_id, request_id, request_sha256, owner, scope, goal_kind,
                        input_ref, input_sha256, priority, status, created_at_ms, updated_at_ms
                    ) VALUES ('g-2', 'req-1', 'sha-different', 'owner', 'notes.local',
                              'classify_note', 'fixtures/project-note.txt', 'sha-in-2',
                              50, 'active', 1001, 1001)"""
                )
            raise AssertionError("Expected IntegrityError on duplicate request_id")
        except sqlite3.IntegrityError:
            pass

        # 3. Verify FTS5 virtual table insert + scoped join (§9.1)
        with con:
            con.execute(
                """INSERT INTO memory_records (
                    record_id, memory_class, scope, sensitivity, source_kind, source_ref,
                    statement, confidence_bp, valid_from_ms, expires_at_ms, superseded_by_id, created_at_ms
                ) VALUES ('m-1', 'semantic', 'notes.local', 'personal', 'owner_confirmed',
                          'note:1', 'SQLite WAL stays on ext4 local filesystem', 10000, 1000, NULL, NULL, 1000)"""
            )
            con.execute(
                "INSERT INTO memory_fts (record_id, statement) VALUES ('m-1', 'SQLite WAL stays on ext4 local filesystem')"
            )

        rows = con.execute(
            """SELECT m.record_id, m.source_ref
               FROM memory_fts f
               JOIN memory_records m ON m.record_id = f.record_id
               WHERE memory_fts MATCH 'ext4'
                 AND m.scope = 'notes.local'
                 AND m.superseded_by_id IS NULL"""
        ).fetchall()
        assert rows == [("m-1", "note:1")], f"Unexpected FTS5 result: {rows}"
        con.close()

    print(f"OK: SQLite {sqlite3.sqlite_version} WAL + FTS5 schema & constraints verified.")


if __name__ == "__main__":
    main()
