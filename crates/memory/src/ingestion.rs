//! Incremental Local Folder Ingestion (`MEM-12`) and Scope-First Universal Search (`UI-03`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

const MAX_INGEST_FILE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestionReport {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestedSourceView {
    pub source_id: String,
    pub scope: String,
    pub path: String,
    pub content_sha256: String,
    pub byte_len: usize,
    pub revision: i64,
    pub removed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniversalSearchHit {
    pub entity_kind: String,
    pub entity_id: String,
    pub scope: String,
    pub snippet: String,
}

fn collect_markdown_and_text_files(root: &Path, curr: &Path, out: &mut Vec<PathBuf>) -> Result<(), ContractError> {
    let entries = std::fs::read_dir(curr)
        .map_err(|e| ContractError::Storage(format!("read_dir '{}': {e}", curr.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| ContractError::Storage(e.to_string()))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_markdown_and_text_files(root, &path, out)?;
        } else if meta.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("md" | "txt")) {
                let canon = path.canonicalize().map_err(|e| ContractError::Storage(e.to_string()))?;
                if canon.starts_with(root) {
                    out.push(canon);
                }
            }
        }
    }
    Ok(())
}

impl DurableStore {
    /// Incrementally ingests regular `.md` / `.txt` files from `dir` into `scope` (`MEM-12`),
    /// tracking content SHA-256 revisions, updating modified files, and removing derived memory/FTS
    /// records when files disappear from disk.
    pub fn ingest_local_directory(
        &mut self,
        scope: &str,
        dir: &Path,
        now_ms: i64,
    ) -> Result<IngestionReport, ContractError> {
        if scope.trim().is_empty() {
            return Err(ContractError::InvalidState("scope must be non-empty".into()));
        }
        self.ensure_storage_writable()?;
        let canonical_dir = dir
            .canonicalize()
            .map_err(|e| ContractError::Storage(format!("canonicalize '{}': {e}", dir.display())))?;

        let mut files = Vec::new();
        collect_markdown_and_text_files(&canonical_dir, &canonical_dir, &mut files)?;
        files.sort();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;

        // Load previously active tracked sources for this scope under canonical_dir.
        let existing_rows: Vec<(String, String, String, i64, bool)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT source_id, path, content_sha256, revision, removed <> 0
                     FROM ingested_sources
                     WHERE scope = ?1",
                )
                .map_err(storage)?;
            let out = stmt
                .query_map([scope], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)?;
            out
        };
        let mut by_path: BTreeMap<String, (String, String, i64, bool)> = BTreeMap::new();
        for (sid, path, sha, rev, rem) in existing_rows {
            by_path.insert(path, (sid, sha, rev, rem));
        }

        let mut report = IngestionReport {
            added: 0,
            updated: 0,
            unchanged: 0,
            removed: 0,
        };
        let mut seen_paths = BTreeSet::new();

        for file in files {
            let bytes = std::fs::read(&file)
                .map_err(|e| ContractError::Storage(format!("read '{}': {e}", file.display())))?;
            if bytes.len() > MAX_INGEST_FILE_BYTES {
                continue;
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            let path_str = file.to_string_lossy().into_owned();
            seen_paths.insert(path_str.clone());

            let content_sha = sha256_hex(&bytes);
            let source_id = format!("src-{}", &sha256_hex(path_str.as_bytes())[..16]);
            let mem_id = format!("mem-{source_id}");

            match by_path.get(&path_str) {
                Some((_, old_sha, _rev, false)) if old_sha == &content_sha => {
                    report.unchanged += 1;
                }
                Some((_, _, _old_rev, old_removed)) => {
                    tx.execute(
                        "UPDATE ingested_sources
                         SET content_sha256 = ?1,
                             byte_len = ?2,
                             revision = revision + 1,
                             removed = 0,
                             updated_at_ms = ?3
                         WHERE source_id = ?4",
                        params![content_sha, bytes.len() as i64, now_ms, source_id],
                    )
                    .map_err(storage)?;
                    upsert_ingested_memory(&tx, &mem_id, scope, &path_str, text, now_ms)?;
                    if *old_removed {
                        report.added += 1;
                    } else {
                        report.updated += 1;
                    }
                }
                None => {
                    tx.execute(
                        "INSERT INTO ingested_sources (
                            source_id, scope, path, content_sha256, byte_len, revision, removed, updated_at_ms
                         ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 0, ?6)",
                        params![source_id, scope, path_str, content_sha, bytes.len() as i64, now_ms],
                    )
                    .map_err(storage)?;
                    upsert_ingested_memory(&tx, &mem_id, scope, &path_str, text, now_ms)?;
                    report.added += 1;
                }
            }
        }

        let dir_prefix = canonical_dir.to_string_lossy().into_owned();
        for (path_str, (source_id, _, _, was_removed)) in by_path {
            if !was_removed && path_str.starts_with(&dir_prefix) && !seen_paths.contains(&path_str) {
                tx.execute(
                    "UPDATE ingested_sources SET removed = 1, updated_at_ms = ?1 WHERE source_id = ?2",
                    params![now_ms, source_id],
                )
                .map_err(storage)?;
                let mem_id = format!("mem-{source_id}");
                tx.execute("DELETE FROM memory_fts WHERE record_id = ?1", [&mem_id])
                    .map_err(storage)?;
                tx.execute("DELETE FROM memory_records WHERE record_id = ?1", [&mem_id])
                    .map_err(storage)?;
                report.removed += 1;
            }
        }

        tx.commit().map_err(storage)?;
        Ok(report)
    }

    pub fn list_ingested_sources(&self, scope: &str) -> Result<Vec<IngestedSourceView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT source_id, scope, path, content_sha256, byte_len, revision, removed <> 0
                 FROM ingested_sources
                 WHERE scope = ?1
                 ORDER BY path ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([scope], |r| {
                Ok(IngestedSourceView {
                    source_id: r.get(0)?,
                    scope: r.get(1)?,
                    path: r.get(2)?,
                    content_sha256: r.get(3)?,
                    byte_len: r.get::<_, i64>(4)? as usize,
                    revision: r.get(5)?,
                    removed: r.get(6)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Unified scope-first FTS5 search (UI-03, Phase 2 slice B): ranked
    /// `MATCH` over `memory_fts` (memory facts, keeping the superseded /
    /// tombstone / provenance-ancestor filters of the old LIKE search),
    /// `goal_fts`, `inbox_fts`, `artifact_fts`, `commitment_fts`,
    /// `task_fts`, thread titles (`thread_fts`), and thread message bodies
    /// (`thread_message_fts`, one hit per thread, snippet from the
    /// best-ranked match). Every branch filters `scope IN (allowed_scopes)`
    /// before any ranking, so protected content is never surfaced outside
    /// its scope. Results are ordered by FTS5 `bm25` rank (best first),
    /// then `entity_kind`, `entity_id`. The query is tokenized with
    /// `thread_reply_fts_terms` (alphanumeric terms, at least 2 chars,
    /// at most 8) and each term is a prefix query, so partial words still
    /// recall. Stores opened at schema version < 17 have no FTS tables:
    /// those fall back to the legacy LIKE search instead of failing.
    pub fn universal_search(
        &self,
        allowed_scopes: &[&str],
        query: &str,
        limit: usize,
    ) -> Result<Vec<UniversalSearchHit>, ContractError> {
        if allowed_scopes.is_empty() || query.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let terms = crate::workspace_ui::thread_reply_fts_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        if !self.universal_search_fts_ready()? {
            return self.universal_search_like(allowed_scopes, query, limit);
        }
        // Terms are alphanumeric-only (see thread_reply_fts_terms), so the
        // MATCH string cannot inject FTS5 syntax.
        let fts_query = terms
            .iter()
            .map(|t| format!("\"{t}\"*"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let scopes = serde_json::to_string(allowed_scopes)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let sql = "SELECT entity_kind, entity_id, scope, snippet FROM (
                SELECT 'memory' AS entity_kind, m.record_id AS entity_id, m.scope,
                       m.statement AS snippet, bm25(memory_fts) AS rank
                FROM memory_fts JOIN memory_records m ON m.record_id = memory_fts.record_id
                WHERE memory_fts MATCH ?2 AND m.scope IN (SELECT value FROM json_each(?1))
                  AND m.superseded_by_id IS NULL
                  AND m.record_id NOT IN (SELECT record_id FROM deletion_tombstones)
                  AND NOT EXISTS (
                      WITH RECURSIVE ancestors(id) AS (
                          SELECT parent_record_id FROM memory_derivations
                           WHERE derived_kind='memory_record' AND derived_ref=m.record_id
                          UNION
                          SELECT edge.parent_record_id FROM ancestors a JOIN memory_derivations edge
                            ON edge.derived_kind='memory_record' AND edge.derived_ref=a.id
                      )
                      SELECT 1 FROM ancestors
                        LEFT JOIN memory_records parent ON parent.record_id=ancestors.id
                        LEFT JOIN deletion_tombstones deleted ON deleted.record_id=ancestors.id
                       WHERE parent.record_id IS NULL OR deleted.record_id IS NOT NULL
                          OR parent.superseded_by_id IS NOT NULL
                          OR parent.scope NOT IN (SELECT value FROM json_each(?1))
                  )
                UNION ALL
                SELECT 'goal' AS entity_kind, g.goal_id AS entity_id, g.scope,
                       g.input_ref AS snippet, bm25(goal_fts) AS rank
                FROM goal_fts JOIN goals g ON g.goal_id = goal_fts.goal_id
                WHERE goal_fts MATCH ?2 AND g.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'inbox' AS entity_kind, i.inbox_id AS entity_id, i.scope,
                       i.raw_text AS snippet, bm25(inbox_fts) AS rank
                FROM inbox_fts JOIN inbox_items i ON i.inbox_id = inbox_fts.inbox_id
                WHERE inbox_fts MATCH ?2 AND i.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'artifact' AS entity_kind, a.artifact_id AS entity_id, a.scope,
                       CASE WHEN a.artifact_id LIKE 'xlsx-task-%' THEN a.title
                            ELSE a.title || ' — ' || substr(a.content, 1, 160) END AS snippet,
                       bm25(artifact_fts) AS rank
                FROM artifact_fts JOIN workspace_artifacts a ON a.artifact_id = artifact_fts.artifact_id
                WHERE artifact_fts MATCH ?2 AND a.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'commitment' AS entity_kind, c.commitment_id AS entity_id, c.scope,
                       c.title AS snippet, bm25(commitment_fts) AS rank
                FROM commitment_fts JOIN commitments c ON c.commitment_id = commitment_fts.commitment_id
                WHERE commitment_fts MATCH ?2 AND c.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'task' AS entity_kind, t.task_id AS entity_id, t.scope,
                       t.input_ref AS snippet, bm25(task_fts) AS rank
                FROM task_fts JOIN tasks t ON t.task_id = task_fts.task_id
                WHERE task_fts MATCH ?2 AND t.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'project' AS entity_kind, p.project_id AS entity_id, p.scope,
                       p.name AS snippet, bm25(project_fts) AS rank
                FROM project_fts JOIN projects p ON p.project_id=project_fts.project_id
                WHERE project_fts MATCH ?2 AND p.scope IN (SELECT value FROM json_each(?1))
                UNION ALL
                SELECT 'thread' AS entity_kind, thread_id AS entity_id, scope, snippet,
                       MIN(rank) AS rank FROM (
                    SELECT t.thread_id, t.scope, t.title AS snippet, bm25(thread_fts) AS rank
                    FROM thread_fts JOIN conversation_threads t ON t.thread_id = thread_fts.thread_id
                    WHERE thread_fts MATCH ?2 AND t.scope IN (SELECT value FROM json_each(?1))
                      AND t.archived = 0
                    UNION ALL
                    SELECT t.thread_id, t.scope, substr(m.content, 1, 200) AS snippet,
                           bm25(thread_message_fts) AS rank
                    FROM thread_message_fts
                    JOIN conversation_messages m ON m.message_id = thread_message_fts.message_id
                    JOIN conversation_threads t ON t.thread_id = m.thread_id
                    WHERE thread_message_fts MATCH ?2 AND t.scope IN (SELECT value FROM json_each(?1))
                      AND t.archived = 0
                ) GROUP BY thread_id, scope
             )
             ORDER BY rank ASC, entity_kind ASC, entity_id ASC
             LIMIT ?3";
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(params![scopes, fts_query, limit as i64], |r| {
                Ok(UniversalSearchHit {
                    entity_kind: r.get(0)?,
                    entity_id: r.get(1)?,
                    scope: r.get(2)?,
                    snippet: r.get(3)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// True when all eight scoped FTS tables exist (schema v17+).
    fn universal_search_fts_ready(&self) -> Result<bool, ContractError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN
                 ('thread_fts','thread_message_fts','commitment_fts','task_fts',
                  'artifact_fts','goal_fts','inbox_fts','project_fts')",
                [],
                |r| r.get(0),
            )
            .map_err(storage)?;
        Ok(count == 8)
    }

    /// Legacy LIKE search, used only when the store predates schema v17 (no
    /// FTS tables). Kept verbatim so databases opened with
    /// `open_up_to_version(path, <= 16)` keep the old search behaviour
    /// instead of failing.

    fn universal_search_like(
        &self,
        allowed_scopes: &[&str],
        query: &str,
        limit: usize,
    ) -> Result<Vec<UniversalSearchHit>, ContractError> {
        if allowed_scopes.is_empty() || query.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let needle = format!("%{}%", query.trim().to_ascii_lowercase());
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let needle_idx = allowed_scopes.len() + 1;
        let limit_idx = allowed_scopes.len() + 2;

        let mut bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        bind.push(rusqlite::types::Value::Text(needle));
        bind.push(rusqlite::types::Value::Integer(limit as i64));

        let sql = format!(
            "SELECT entity_kind, entity_id, scope, snippet FROM (
                SELECT 'memory' AS entity_kind, m.record_id AS entity_id, m.scope, m.statement AS snippet
                FROM memory_records m
                WHERE m.scope IN ({placeholders})
                  AND m.superseded_by_id IS NULL
                  AND m.record_id NOT IN (SELECT record_id FROM deletion_tombstones)
                  AND LOWER(m.statement) LIKE ?{needle_idx}
                  AND NOT EXISTS (
                      WITH RECURSIVE ancestors(id) AS (
                          SELECT parent_record_id FROM memory_derivations
                           WHERE derived_kind='memory_record' AND derived_ref=m.record_id
                          UNION
                          SELECT edge.parent_record_id FROM ancestors a JOIN memory_derivations edge
                            ON edge.derived_kind='memory_record' AND edge.derived_ref=a.id
                      )
                      SELECT 1 FROM ancestors
                        LEFT JOIN memory_records parent ON parent.record_id=ancestors.id
                        LEFT JOIN deletion_tombstones deleted ON deleted.record_id=ancestors.id
                       WHERE parent.record_id IS NULL OR deleted.record_id IS NOT NULL
                          OR parent.superseded_by_id IS NOT NULL
                          OR parent.scope NOT IN ({placeholders})
                  )
                UNION ALL
                SELECT 'goal' AS entity_kind, goal_id AS entity_id, scope, input_ref AS snippet
                FROM goals
                WHERE scope IN ({placeholders})
                  AND (LOWER(input_ref) LIKE ?{needle_idx} OR LOWER(goal_kind) LIKE ?{needle_idx})
                UNION ALL
                SELECT 'inbox' AS entity_kind, inbox_id AS entity_id, scope, raw_text AS snippet
                FROM inbox_items
                WHERE scope IN ({placeholders})
                  AND LOWER(raw_text) LIKE ?{needle_idx}
                UNION ALL
                SELECT 'artifact' AS entity_kind, artifact_id AS entity_id, scope,
                       CASE WHEN artifact_id LIKE 'xlsx-task-%' THEN title
                            ELSE title || ' — ' || substr(content, 1, 160) END AS snippet
                FROM workspace_artifacts
                WHERE scope IN ({placeholders})
                  AND (LOWER(title) LIKE ?{needle_idx} OR (artifact_id NOT LIKE 'xlsx-task-%' AND LOWER(content) LIKE ?{needle_idx}))
                UNION ALL
                SELECT 'thread' AS entity_kind, thread_id AS entity_id, scope, title AS snippet
                FROM conversation_threads
                WHERE scope IN ({placeholders})
                  AND archived = 0
                  AND LOWER(title) LIKE ?{needle_idx}
             )
             ORDER BY entity_kind ASC, entity_id ASC
             LIMIT ?{limit_idx}"
        );

        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(UniversalSearchHit {
                    entity_kind: r.get(0)?,
                    entity_id: r.get(1)?,
                    scope: r.get(2)?,
                    snippet: r.get(3)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }
}

fn upsert_ingested_memory(
    tx: &rusqlite::Transaction<'_>,
    mem_id: &str,
    scope: &str,
    path_str: &str,
    text: &str,
    now_ms: i64,
) -> Result<(), ContractError> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM memory_records WHERE record_id = ?1)",
            [mem_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(storage)?
        .unwrap_or(false);
    let source_ref = format!("file://{path_str}");
    let trimmed = text.trim();
    if exists {
        tx.execute(
            "UPDATE memory_records SET statement = ?1, valid_from_ms = ?2 WHERE record_id = ?3",
            params![trimmed, now_ms, mem_id],
        )
        .map_err(storage)?;
        tx.execute("DELETE FROM memory_fts WHERE record_id = ?1", [mem_id])
            .map_err(storage)?;
    } else {
        tx.execute(
            "INSERT INTO memory_records (
                record_id, memory_class, scope, sensitivity, source_kind, source_ref,
                statement, confidence_bp, valid_from_ms, expires_at_ms, superseded_by_id, created_at_ms
             ) VALUES (?1, 'semantic', ?2, 'personal', 'owner_confirmed', ?3, ?4, 10000, ?5, NULL, NULL, ?5)",
            params![mem_id, scope, source_ref, trimmed, now_ms],
        )
        .map_err(storage)?;
    }
    tx.execute(
        "INSERT INTO memory_fts (record_id, statement) VALUES (?1, ?2)",
        params![mem_id, trimmed],
    )
    .map_err(storage)?;
    Ok(())
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
