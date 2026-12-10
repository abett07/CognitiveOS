//! Scoped Conversation Management (`UI-01`), Versioned Artifact Workspace (`UI-04`),
//! and Owner-Confirmed Application Answer Library (`JOB-03`).

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationThreadView {
    pub thread_id: String,
    pub scope: String,
    pub title: String,
    pub model_id: String,
    pub archived: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessageView {
    pub message_id: String,
    pub thread_id: String,
    pub role: String,
    pub content: String,
    pub model_id: Option<String>,
    pub created_at_ms: i64,
}

/// Durable record of a conversation branch's origin (`UI-02`, DOT-QA-010).
/// `branch_thread_id` is the new thread created by branching; the parent thread and the
/// message branched from are never modified or truncated by the branch operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadBranchView {
    pub branch_thread_id: String,
    pub parent_thread_id: String,
    pub branched_from_message_id: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceArtifactView {
    pub artifact_id: String,
    pub scope: String,
    pub title: String,
    pub format: String,
    pub content: String,
    pub content_sha256: String,
    pub status: String,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerLibraryEntry {
    pub answer_key: String,
    pub scope: String,
    pub answer_text: String,
    pub provenance_ref: String,
    pub is_sensitive: bool,
    pub expires_at_ms: Option<i64>,
    pub confirmed_at_ms: i64,
}

impl DurableStore {
    pub fn create_thread(
        &mut self,
        thread_id: &str,
        scope: &str,
        title: &str,
        model_id: &str,
        now_ms: i64,
    ) -> Result<ConversationThreadView, ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO conversation_threads
                 (thread_id, scope, title, model_id, archived, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
                params![thread_id, scope, title, model_id, now_ms],
            )
            .map_err(storage)?;
        self.get_thread(thread_id)
    }

    pub fn rename_thread(
        &mut self,
        thread_id: &str,
        new_title: &str,
        now_ms: i64,
    ) -> Result<ConversationThreadView, ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE conversation_threads SET title = ?1, updated_at_ms = ?2 WHERE thread_id = ?3",
                params![new_title, now_ms, thread_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("thread {thread_id}")));
        }
        self.get_thread(thread_id)
    }

    pub fn archive_thread(
        &mut self,
        thread_id: &str,
        archived: bool,
        now_ms: i64,
    ) -> Result<ConversationThreadView, ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE conversation_threads SET archived = ?1, updated_at_ms = ?2 WHERE thread_id = ?3",
                params![i32::from(archived), now_ms, thread_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("thread {thread_id}")));
        }
        self.get_thread(thread_id)
    }

    pub fn delete_thread(&mut self, thread_id: &str) -> Result<(), ContractError> {
        let changed = self
            .conn
            .execute(
                "DELETE FROM conversation_threads WHERE thread_id = ?1",
                [thread_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("thread {thread_id}")));
        }
        Ok(())
    }

    /// Appends a message to `thread_id`, updating active `model_id` without mutating `thread_id`.
    pub fn append_thread_message(
        &mut self,
        thread_id: &str,
        role: &str,
        content: &str,
        model_id: Option<&str>,
        now_ms: i64,
    ) -> Result<ConversationMessageView, ContractError> {
        self.ensure_storage_writable()?;
        let _ = self.get_thread(thread_id)?;
        let message_id = self.next_id("msg", now_ms, &format!("{thread_id}:{role}"));
        self.conn
            .execute(
                "INSERT INTO conversation_messages (message_id, thread_id, role, content, model_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![message_id, thread_id, role, content, model_id, now_ms],
            )
            .map_err(storage)?;
        if let Some(mid) = model_id {
            self.conn
                .execute(
                    "UPDATE conversation_threads SET model_id = ?1, updated_at_ms = ?2 WHERE thread_id = ?3",
                    params![mid, now_ms, thread_id],
                )
                .map_err(storage)?;
        }
        Ok(ConversationMessageView {
            message_id,
            thread_id: thread_id.into(),
            role: role.into(),
            content: content.into(),
            model_id: model_id.map(ToOwned::to_owned),
            created_at_ms: now_ms,
        })
    }

    fn ensure_thread_branch_table(&self) -> Result<(), ContractError> {
        // Lazily created so pre-existing databases gain the table without a
        // migration edit to the shared store bootstrap.
        self.conn
            .execute(
                "CREATE TABLE IF NOT EXISTS thread_branches (
                    branch_thread_id TEXT PRIMARY KEY
                        REFERENCES conversation_threads(thread_id) ON DELETE CASCADE,
                    parent_thread_id TEXT NOT NULL
                        REFERENCES conversation_threads(thread_id) ON DELETE CASCADE,
                    branched_from_message_id TEXT NOT NULL
                        REFERENCES conversation_messages(message_id),
                    created_at_ms INTEGER NOT NULL
                 )",
                [],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Returns the recorded branch origin for `thread_id`, if it is a branch (`UI-02`).
    pub fn get_thread_branch(
        &self,
        thread_id: &str,
    ) -> Result<Option<ThreadBranchView>, ContractError> {
        self.ensure_thread_branch_table()?;
        self.conn
            .query_row(
                "SELECT branch_thread_id, parent_thread_id, branched_from_message_id, created_at_ms
                 FROM thread_branches WHERE branch_thread_id = ?1",
                [thread_id],
                |r| {
                    Ok(ThreadBranchView {
                        branch_thread_id: r.get(0)?,
                        parent_thread_id: r.get(1)?,
                        branched_from_message_id: r.get(2)?,
                        created_at_ms: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(storage)
    }

    /// Branches `parent_thread_id` from `message_id` into a new thread (`UI-02`, DOT-QA-010).
    ///
    /// The branch copies the parent history *through* the selected message (inclusive) with
    /// new stable message identities, in the parent's exact scope, and records its origin in
    /// `thread_branches`. The original thread and its messages are never modified, truncated,
    /// or replayed: branching writes only the new thread, its copied messages, and the origin
    /// row — no tasks, effects, approvals, or outbox events are created.
    pub fn branch_thread(
        &mut self,
        parent_thread_id: &str,
        message_id: &str,
        new_thread_id: &str,
        title: Option<&str>,
        now_ms: i64,
    ) -> Result<(ConversationThreadView, ThreadBranchView), ContractError> {
        if new_thread_id.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "branch thread_id must be non-empty".into(),
            ));
        }
        self.ensure_storage_writable()?;
        self.ensure_thread_branch_table()?;
        let parent = self.get_thread(parent_thread_id)?;
        let messages = self.get_thread_messages(parent_thread_id)?;
        let pos = messages
            .iter()
            .position(|m| m.message_id == message_id)
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "message {message_id} not found in thread {parent_thread_id}"
                ))
            })?;
        let branch_title = title
            .filter(|t| !t.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("Branch of {}", parent.title));
        self.conn
            .execute(
                "INSERT INTO conversation_threads
                 (thread_id, scope, title, model_id, archived, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
                params![new_thread_id, parent.scope, branch_title, parent.model_id, now_ms],
            )
            .map_err(storage)?;
        for m in &messages[..=pos] {
            let copied_id = self.next_id(
                "msg",
                now_ms,
                &format!("{new_thread_id}:branch-from:{}", m.message_id),
            );
            self.conn
                .execute(
                    "INSERT INTO conversation_messages
                     (message_id, thread_id, role, content, model_id, created_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        copied_id,
                        new_thread_id,
                        m.role,
                        m.content,
                        m.model_id,
                        m.created_at_ms
                    ],
                )
                .map_err(storage)?;
        }
        self.conn
            .execute(
                "INSERT INTO thread_branches
                 (branch_thread_id, parent_thread_id, branched_from_message_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![new_thread_id, parent_thread_id, message_id, now_ms],
            )
            .map_err(storage)?;
        let branch = ThreadBranchView {
            branch_thread_id: new_thread_id.to_string(),
            parent_thread_id: parent_thread_id.to_string(),
            branched_from_message_id: message_id.to_string(),
            created_at_ms: now_ms,
        };
        Ok((self.get_thread(new_thread_id)?, branch))
    }

    pub fn get_thread(&self, thread_id: &str) -> Result<ConversationThreadView, ContractError> {
        self.conn
            .query_row(
                "SELECT thread_id, scope, title, model_id, archived <> 0, updated_at_ms
                 FROM conversation_threads WHERE thread_id = ?1",
                [thread_id],
                |r| {
                    Ok(ConversationThreadView {
                        thread_id: r.get(0)?,
                        scope: r.get(1)?,
                        title: r.get(2)?,
                        model_id: r.get(3)?,
                        archived: r.get(4)?,
                        updated_at_ms: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("thread {thread_id}")))
    }

    pub fn get_thread_messages(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ConversationMessageView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT message_id, thread_id, role, content, model_id, created_at_ms
                 FROM conversation_messages WHERE thread_id = ?1
                 ORDER BY created_at_ms ASC, message_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([thread_id], |r| {
                Ok(ConversationMessageView {
                    message_id: r.get(0)?,
                    thread_id: r.get(1)?,
                    role: r.get(2)?,
                    content: r.get(3)?,
                    model_id: r.get(4)?,
                    created_at_ms: r.get(5)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn search_threads(
        &self,
        allowed_scopes: &[&str],
        query: &str,
        include_archived: bool,
    ) -> Result<Vec<ConversationThreadView>, ContractError> {
        if allowed_scopes.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let needle_idx = allowed_scopes.len() + 1;
        let arch_idx = allowed_scopes.len() + 2;
        let mut bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        bind.push(rusqlite::types::Value::Text(format!(
            "%{}%",
            query.trim().to_ascii_lowercase()
        )));
        bind.push(rusqlite::types::Value::Integer(i64::from(include_archived)));

        let sql = format!(
            "SELECT thread_id, scope, title, model_id, archived <> 0, updated_at_ms
             FROM conversation_threads
             WHERE scope IN ({placeholders})
               AND (?{arch_idx} = 1 OR archived = 0)
               AND LOWER(title) LIKE ?{needle_idx}
             ORDER BY updated_at_ms DESC, thread_id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(ConversationThreadView {
                    thread_id: r.get(0)?,
                    scope: r.get(1)?,
                    title: r.get(2)?,
                    model_id: r.get(3)?,
                    archived: r.get(4)?,
                    updated_at_ms: r.get(5)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Saves or edits an artifact workspace document, always entering `'draft'` when content changes
    /// (`UI-04`) so verified status is never silently carried over after edits.
    pub fn save_workspace_artifact(
        &mut self,
        artifact_id: &str,
        scope: &str,
        title: &str,
        format: &str,
        content: &str,
        now_ms: i64,
    ) -> Result<WorkspaceArtifactView, ContractError> {
        if artifact_id.starts_with(crate::workbook::WORKBOOK_PREFIX) {
            return Err(ContractError::PolicyDenied { reason: "verified workbook is immutable".into() });
        }
        self.ensure_storage_writable()?;
        let sha = sha256_hex(content.as_bytes());
        self.conn
            .execute(
                "INSERT INTO workspace_artifacts (
                    artifact_id, scope, title, format, content, content_sha256, status, version, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'draft', 1, ?7)
                 ON CONFLICT(artifact_id) DO UPDATE SET
                     title = excluded.title,
                     format = excluded.format,
                     content = excluded.content,
                     content_sha256 = excluded.content_sha256,
                     status = CASE WHEN workspace_artifacts.content_sha256 = excluded.content_sha256
                                   THEN workspace_artifacts.status
                                   ELSE 'draft' END,
                     version = CASE WHEN workspace_artifacts.content_sha256 = excluded.content_sha256
                                    THEN workspace_artifacts.version
                                    ELSE workspace_artifacts.version + 1 END,
                     updated_at_ms = excluded.updated_at_ms",
                params![artifact_id, scope, title, format, content, sha, now_ms],
            )
            .map_err(storage)?;
        self.get_workspace_artifact(artifact_id)
    }

    pub fn verify_workspace_artifact(
        &mut self,
        artifact_id: &str,
        expected_sha256: &str,
        now_ms: i64,
    ) -> Result<WorkspaceArtifactView, ContractError> {
        self.ensure_storage_writable()?;
        let current = self.get_workspace_artifact(artifact_id)?;
        if current.content_sha256 != expected_sha256 {
            return Err(ContractError::SandboxViolation(format!(
                "artifact '{artifact_id}' digest mismatch during verification"
            )));
        }
        self.conn
            .execute(
                "UPDATE workspace_artifacts SET status = 'verified', updated_at_ms = ?1 WHERE artifact_id = ?2",
                params![now_ms, artifact_id],
            )
            .map_err(storage)?;
        self.get_workspace_artifact(artifact_id)
    }

    pub fn get_workspace_artifact(
        &self,
        artifact_id: &str,
    ) -> Result<WorkspaceArtifactView, ContractError> {
        self.conn
            .query_row(
                "SELECT artifact_id, scope, title, format, content, content_sha256, status, version
                 FROM workspace_artifacts WHERE artifact_id = ?1",
                [artifact_id],
                |r| {
                    Ok(WorkspaceArtifactView {
                        artifact_id: r.get(0)?,
                        scope: r.get(1)?,
                        title: r.get(2)?,
                        format: r.get(3)?,
                        content: r.get(4)?,
                        content_sha256: r.get(5)?,
                        status: r.get(6)?,
                        version: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("workspace artifact {artifact_id}")))
    }

    /// Saves an owner-confirmed application answer (`JOB-03`).
    pub fn save_answer_library_entry(
        &mut self,
        entry: &AnswerLibraryEntry,
    ) -> Result<(), ContractError> {
        if entry.answer_key.trim().is_empty() || entry.provenance_ref.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "answer_key and provenance_ref must be non-empty".into(),
            ));
        }
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO career_answer_library (
                    answer_key, scope, answer_text, provenance_ref, is_sensitive, expires_at_ms, confirmed_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(answer_key) DO UPDATE SET
                     scope = excluded.scope,
                     answer_text = excluded.answer_text,
                     provenance_ref = excluded.provenance_ref,
                     is_sensitive = excluded.is_sensitive,
                     expires_at_ms = excluded.expires_at_ms,
                     confirmed_at_ms = excluded.confirmed_at_ms",
                params![
                    entry.answer_key,
                    entry.scope,
                    entry.answer_text,
                    entry.provenance_ref,
                    i32::from(entry.is_sensitive),
                    entry.expires_at_ms,
                    entry.confirmed_at_ms
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Reuses an answer only if non-sensitive and unexpired (`JOB-03`). Fails closed otherwise.
    pub fn lookup_reusable_answer(
        &self,
        answer_key: &str,
        now_ms: i64,
    ) -> Result<AnswerLibraryEntry, ContractError> {
        let entry = self
            .conn
            .query_row(
                "SELECT answer_key, scope, answer_text, provenance_ref,
                        is_sensitive <> 0, expires_at_ms, confirmed_at_ms
                 FROM career_answer_library WHERE answer_key = ?1",
                [answer_key],
                |r| {
                    Ok(AnswerLibraryEntry {
                        answer_key: r.get(0)?,
                        scope: r.get(1)?,
                        answer_text: r.get(2)?,
                        provenance_ref: r.get(3)?,
                        is_sensitive: r.get(4)?,
                        expires_at_ms: r.get(5)?,
                        confirmed_at_ms: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("career answer {answer_key}")))?;

        if entry.is_sensitive {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "sensitive answer '{answer_key}' requires fresh owner confirmation and cannot be auto-reused"
                ),
            });
        }
        if entry.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            return Err(ContractError::PolicyDenied {
                reason: format!("career answer '{answer_key}' expired before reuse"),
            });
        }
        Ok(entry)
    }

    pub fn list_threads(
        &self,
        scope: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<ConversationThreadView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT thread_id, scope, title, model_id, archived <> 0, updated_at_ms
                 FROM conversation_threads
                 WHERE (?1 IS NULL OR scope = ?1)
                   AND (?2 = 1 OR archived = 0)
                 ORDER BY updated_at_ms DESC, thread_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map(params![scope, i32::from(include_archived)], |r| {
                Ok(ConversationThreadView {
                    thread_id: r.get(0)?,
                    scope: r.get(1)?,
                    title: r.get(2)?,
                    model_id: r.get(3)?,
                    archived: r.get(4)?,
                    updated_at_ms: r.get(5)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn list_workspace_artifacts(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<WorkspaceArtifactView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT artifact_id, scope, title, format,
                   CASE WHEN substr(artifact_id,1,10)='xlsx-task-' THEN '' ELSE content END,
                   content_sha256, status, version
                 FROM workspace_artifacts
                 WHERE (?1 IS NULL OR scope = ?1)
                 ORDER BY updated_at_ms DESC, artifact_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map(params![scope], |r| {
                Ok(WorkspaceArtifactView {
                    artifact_id: r.get(0)?,
                    scope: r.get(1)?,
                    title: r.get(2)?,
                    format: r.get(3)?,
                    content: r.get(4)?,
                    content_sha256: r.get(5)?,
                    status: r.get(6)?,
                    version: r.get(7)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
