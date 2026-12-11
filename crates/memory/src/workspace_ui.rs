//! Scoped Conversation Management (`UI-01`), Versioned Artifact Workspace (`UI-04`),
//! and Owner-Confirmed Application Answer Library (`JOB-03`).

use cognitive_contracts::{
    sha256_hex, ContractError, GoalSummary, RetrievedContextItem, SubmitGoalRequest,
    ThreadHistoryMessage, ThreadMode, ThreadReplyCompletion, ThreadReplyContext,
    ThreadReplyMessage, TaskStatus,
};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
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

/// Goal kind for tasks created from a thread owner message (Phase 1 slice A).
/// Single source of truth lives in `cognitive-contracts` so the worker
/// crate can dispatch on it without depending on this crate.
pub use cognitive_contracts::THREAD_MESSAGE_GOAL_KIND;

/// Outcome of submitting a thread owner message as a durable cognitive task
/// (Phase 1 slice A): the persisted message plus the goal/task it created.
/// `replayed` is true when the idempotency key was already seen, in which case
/// the original message and task are returned and nothing new is persisted.
/// `mode` is the mode recorded for the task (the original mode on replay,
/// even if the replay asked for a different one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMessageTaskOutcome {
    pub message: ConversationMessageView,
    pub goal_id: String,
    pub task_id: String,
    pub task_status: TaskStatus,
    pub replayed: bool,
    pub mode: String,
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

    pub fn get_thread_message(
        &self,
        message_id: &str,
    ) -> Result<ConversationMessageView, ContractError> {
        self.conn
            .query_row(
                "SELECT message_id, thread_id, role, content, model_id, created_at_ms
                 FROM conversation_messages WHERE message_id = ?1",
                [message_id],
                |r| {
                    Ok(ConversationMessageView {
                        message_id: r.get(0)?,
                        thread_id: r.get(1)?,
                        role: r.get(2)?,
                        content: r.get(3)?,
                        model_id: r.get(4)?,
                        created_at_ms: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("message {message_id}")))
    }

    /// Submits a thread owner message as a durable cognitive goal/task (Phase 1
    /// slice A) reusing the existing executive machinery: the owner message,
    /// the queued goal/task (+ history + outbox), the idempotency record, and
    /// the `task_workspace_links` row tying the task back to its thread are all
    /// committed in ONE transaction. Replaying the same `idempotency_key` for
    /// the same thread returns the original persisted message and task without
    /// creating a duplicate. The task is left `queued`; this method never
    /// generates or fakes an assistant reply.
    ///
    /// Phase 1 slice B: `mode` is the request mode (`ask` / `research` /
    /// `work` / `automate` / `learn` / `auto`, parsed by
    /// `ThreadMode::parse`). Unknown modes are rejected. `automate` and
    /// `learn` can be stored here — the send endpoint handles them separately
    /// and the worker fails such tasks closed — so this store primitive
    /// stays usable if a future backend ever implements them.
    pub fn submit_thread_message_task(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        mode: &str,
        now_ms: i64,
    ) -> Result<ThreadMessageTaskOutcome, ContractError> {
        self.ensure_storage_writable()?;
        if content.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "thread message content must not be empty".into(),
            ));
        }
        if idempotency_key.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "idempotency_key must not be empty".into(),
            ));
        }
        let mode = ThreadMode::parse(mode)?;
        let thread = self.get_thread(thread_id)?;
        self.ensure_thread_send_tables()?;
        self.ensure_thread_message_mode_table()?;

        if let Some((message_id, goal_id, task_id)) = self
            .conn
            .query_row(
                "SELECT message_id, goal_id, task_id FROM thread_send_idempotency
                 WHERE thread_id = ?1 AND idempotency_key = ?2",
                params![thread_id, idempotency_key],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(storage)?
        {
            let message = self.get_thread_message(&message_id)?;
            let status: String = self
                .conn
                .query_row(
                    "SELECT status FROM tasks WHERE task_id = ?1",
                    params![task_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?
                .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
            let stored_mode = self
                .get_thread_message_mode(&task_id)?
                .unwrap_or_else(|| ThreadMode::Auto.as_str().to_string());
            return Ok(ThreadMessageTaskOutcome {
                message,
                goal_id,
                task_id,
                task_status: TaskStatus::parse(&status)?,
                replayed: true,
                mode: stored_mode,
            });
        }

        let message_id = self.next_id("msg", now_ms, &format!("{thread_id}:owner"));
        let req = SubmitGoalRequest {
            request_id: format!("thread-send:{thread_id}:{idempotency_key}"),
            owner: "owner".to_string(),
            scope: thread.scope.clone(),
            goal_kind: THREAD_MESSAGE_GOAL_KIND.to_string(),
            input_ref: format!("thread:{thread_id}:{message_id}"),
            input_bytes: content.as_bytes().to_vec(),
            priority: 50,
        };
        let goal_id = self.next_id("goal", now_ms, &req.request_id);
        let task_id = self.next_id("task", now_ms, &goal_id);
        let event_id = self.next_id("evt", now_ms, &task_id);
        let link_id = self.next_id("link", now_ms, &task_id);

        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        // Serialize a new task send with Automate before either path writes.
        let has_draft_send: bool = tx.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM automate_draft_sends
                 WHERE thread_id = ?1 AND scope = ?2 AND idempotency_key = ?3
             )",
            params![thread_id, thread.scope, idempotency_key],
            |r| r.get(0),
        ).map_err(storage)?;
        if has_draft_send {
            return Err(ContractError::ConflictingRequestId {
                request_id: idempotency_key.into(),
            });
        }
        tx.execute(
            "INSERT INTO conversation_messages (message_id, thread_id, role, content, model_id, created_at_ms)
             VALUES (?1, ?2, 'owner', ?3, NULL, ?4)",
            params![message_id, thread_id, content, now_ms],
        )
        .map_err(storage)?;
        Self::insert_queued_goal(&tx, &req, &goal_id, &task_id, &event_id, now_ms)?;
        tx.execute(
            "INSERT INTO thread_send_idempotency (thread_id, idempotency_key, message_id, goal_id, task_id, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![thread_id, idempotency_key, message_id, goal_id, task_id, now_ms],
        )
        .map_err(storage)?;
        tx.execute(
            "INSERT INTO thread_message_modes (task_id, mode, created_at_ms)
             VALUES (?1, ?2, ?3)",
            params![task_id, mode.as_str(), now_ms],
        )
        .map_err(storage)?;
        tx.execute(
            "INSERT INTO task_workspace_links (
                link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref, created_at_ms
             ) VALUES (?1, ?2, 'thread_source', ?3, 'conversation_thread', ?4, ?5, ?6)",
            params![link_id, task_id, thread.scope, thread_id, message_id, now_ms],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;

        Ok(ThreadMessageTaskOutcome {
            message: ConversationMessageView {
                message_id,
                thread_id: thread_id.into(),
                role: "owner".into(),
                content: content.into(),
                model_id: None,
                created_at_ms: now_ms,
            },
            goal_id,
            task_id,
            task_status: TaskStatus::Queued,
            replayed: false,
            mode: mode.as_str().to_string(),
        })
    }

    pub(crate) fn ensure_thread_send_tables(&self) -> Result<(), ContractError> {
        // Keep existing schema versions readable, as with thread_message_modes.
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS thread_send_idempotency (
                    thread_id TEXT NOT NULL,
                    idempotency_key TEXT NOT NULL,
                    message_id TEXT NOT NULL,
                    goal_id TEXT NOT NULL,
                    task_id TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL,
                    PRIMARY KEY (thread_id, idempotency_key)
                );
                 CREATE TABLE IF NOT EXISTS automate_draft_sends (
                    thread_id TEXT NOT NULL REFERENCES conversation_threads(thread_id) ON DELETE CASCADE,
                    scope TEXT NOT NULL,
                    idempotency_key TEXT NOT NULL,
                    message_id TEXT NOT NULL REFERENCES conversation_messages(message_id) ON DELETE CASCADE,
                    routine_id TEXT NOT NULL,
                    content_sha256 TEXT NOT NULL,
                    PRIMARY KEY (thread_id, scope, idempotency_key)
                );",
            )
            .map_err(storage)
    }

    fn ensure_thread_message_mode_table(&self) -> Result<(), ContractError> {
        // Lazily created so pre-existing databases gain the table without a
        // migration edit to the shared store bootstrap.
        self.conn
            .execute(
                "CREATE TABLE IF NOT EXISTS thread_message_modes (
                    task_id TEXT PRIMARY KEY,
                    mode TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL
                 )",
                [],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Returns the recorded request mode for a `thread_message` task, if any.
    /// Tasks created before modes existed (or by a caller that did not record
    /// one) report `None`; callers treat that as `auto`.
    pub fn get_thread_message_mode(
        &self,
        task_id: &str,
    ) -> Result<Option<String>, ContractError> {
        self.ensure_thread_message_mode_table()?;
        self.conn
            .query_row(
                "SELECT mode FROM thread_message_modes WHERE task_id = ?1",
                [task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)
    }

    /// Resolves everything the worker needs to answer a `thread_message`
    /// task (Phase 1 slice B): the originating thread (via the stored
    /// `thread_source` link row), the recorded mode (default `auto`), the
    /// thread history up to and including the source message (last 8), and
    /// retrieval over the owner's facts and prior conversations — FTS5
    /// `search_memory_scoped` plus `universal_search` — wired into the
    /// reply path here for the first time. Retrieval is scoped to the
    /// thread's scope, excludes `private_career`, and returns an empty list
    /// (never fabricated hits) when nothing matches.
    pub fn get_thread_reply_context(
        &self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<ThreadReplyContext, ContractError> {
        let (link, goal_id) = self.thread_source_link(task_id)?;
        let mode = self
            .get_thread_message_mode(task_id)?
            .and_then(|m| ThreadMode::parse(&m).ok())
            .unwrap_or(ThreadMode::Auto);
        let messages = self.get_thread_messages(&link.artifact_ref)?;
        let source_pos = messages
            .iter()
            .position(|m| m.message_id == link.provenance_ref)
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "source message {} not found in thread {}",
                    link.provenance_ref, link.artifact_ref
                ))
            })?;
        let history: Vec<ThreadHistoryMessage> = messages[..=source_pos]
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|m| ThreadHistoryMessage {
                role: m.role.clone(),
                content: m.content.clone(),
            })
            .collect();
        let query_text = messages[source_pos].content.clone();
        let retrieval =
            self.retrieve_thread_context(&link.scope, &link.artifact_ref, &query_text, now_ms)?;
        Ok(ThreadReplyContext {
            task_id: task_id.to_string(),
            goal_id,
            thread_id: link.artifact_ref,
            scope: link.scope,
            source_message_id: link.provenance_ref,
            mode,
            history,
            retrieval,
        })
    }

    /// Runs FTS5 memory search + universal search for a thread reply and
    /// labels every hit with honest provenance. `local memory` covers stored
    /// owner facts and prior threads/goals/inbox; `imported docs` covers
    /// workspace artifacts (owner-imported documents). Hits are de-duplicated
    /// by source ref and capped at 8.
    /// `thread_id` is the thread being replied to: its own title/body
    /// match is already the history, so it is never "retrieved context"
    /// for its own question.
    fn retrieve_thread_context(
        &self,
        scope: &str,
        thread_id: &str,
        query_text: &str,
        now_ms: i64,
    ) -> Result<Vec<RetrievedContextItem>, ContractError> {
        let terms = thread_reply_fts_terms(query_text);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let mut retrieval: Vec<RetrievedContextItem> = Vec::new();
        let mut seen_refs: Vec<String> = Vec::new();

        let fts_query = terms
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        for hit in self.search_memory_scoped(&fts_query, &[scope], false, now_ms, 5)? {
            seen_refs.push(hit.record_id.clone());
            retrieval.push(RetrievedContextItem {
                provenance: "local memory".to_string(),
                source_kind: hit.source_kind,
                source_ref: hit.record_id,
                snippet: truncate_snippet(&hit.statement, 500),
            });
        }

        if let Some(needle) = terms.first() {
            for hit in self.universal_search(&[scope], needle, 5)? {
                match hit.entity_kind.as_str() {
                    "memory" => {
                        if seen_refs.contains(&hit.entity_id) {
                            continue;
                        }
                        seen_refs.push(hit.entity_id.clone());
                        retrieval.push(RetrievedContextItem {
                            provenance: "local memory".to_string(),
                            source_kind: "memory".to_string(),
                            source_ref: hit.entity_id,
                            snippet: truncate_snippet(&hit.snippet, 500),
                        });
                    }
                    "artifact" => retrieval.push(RetrievedContextItem {
                        provenance: "imported docs".to_string(),
                        source_kind: "artifact".to_string(),
                        source_ref: hit.entity_id,
                        snippet: truncate_snippet(&hit.snippet, 500),
                    }),
                    "thread" => {
                        if hit.entity_id == thread_id {
                            continue;
                        }
                        retrieval.push(RetrievedContextItem {
                            provenance: "local memory".to_string(),
                            source_kind: hit.entity_kind,
                            source_ref: hit.entity_id,
                            snippet: truncate_snippet(&hit.snippet, 500),
                        });
                    }
                    "goal" | "inbox" => retrieval.push(RetrievedContextItem {
                        provenance: "local memory".to_string(),
                        source_kind: hit.entity_kind,
                        source_ref: hit.entity_id,
                        snippet: truncate_snippet(&hit.snippet, 500),
                    }),
                    _ => {}
                }
            }
        }
        retrieval.truncate(8);
        Ok(retrieval)
    }

    fn thread_source_link(
        &self,
        task_id: &str,
    ) -> Result<(crate::automation::TaskWorkspaceLinkView, String), ContractError> {
        let link = self
            .conn
            .query_row(
                "SELECT link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref
                 FROM task_workspace_links
                 WHERE task_id = ?1 AND role = 'thread_source'
                 ORDER BY created_at_ms ASC, link_id ASC LIMIT 1",
                [task_id],
                |r| {
                    Ok(crate::automation::TaskWorkspaceLinkView {
                        link_id: r.get(0)?,
                        task_id: r.get(1)?,
                        role: r.get(2)?,
                        scope: r.get(3)?,
                        artifact_kind: r.get(4)?,
                        artifact_ref: r.get(5)?,
                        provenance_ref: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| {
                ContractError::NotFound(format!("no thread_source link for task '{task_id}'"))
            })?;
        let goal_id: String = self
            .conn
            .query_row(
                "SELECT goal_id FROM tasks WHERE task_id = ?1",
                [task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        Ok((link, goal_id))
    }

    fn ensure_thread_reply_retrieval_table(&self) -> Result<(), ContractError> {
        // Lazily created so pre-existing databases gain the table without a
        // migration edit to the shared store bootstrap.
        self.conn
            .execute(
                "CREATE TABLE IF NOT EXISTS thread_reply_retrieval (
                    task_id TEXT NOT NULL,
                    reply_message_id TEXT NOT NULL,
                    provenance TEXT NOT NULL,
                    source_kind TEXT NOT NULL,
                    source_ref TEXT NOT NULL,
                    snippet TEXT NOT NULL,
                    retrieved_at_ms INTEGER NOT NULL,
                    PRIMARY KEY (task_id, provenance, source_kind, source_ref)
                 )",
                [],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Records what was retrieved for a thread reply, so the reply's
    /// provenance can be audited later.
    pub fn list_thread_reply_retrieval(
        &self,
        task_id: &str,
    ) -> Result<Vec<RetrievedContextItem>, ContractError> {
        self.ensure_thread_reply_retrieval_table()?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT provenance, source_kind, source_ref, snippet
                 FROM thread_reply_retrieval WHERE task_id = ?1
                 ORDER BY provenance ASC, source_kind ASC, source_ref ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([task_id], |r| {
                Ok(RetrievedContextItem {
                    provenance: r.get(0)?,
                    source_kind: r.get(1)?,
                    source_ref: r.get(2)?,
                    snippet: r.get(3)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Appends an assistant message to a task's thread and records the
    /// `thread_reply` link row, without changing the task state (Phase 1
    /// slice B). Used for the outcome note after a `thread_message` task
    /// that ran an existing executable contract and already completed
    /// through its own path.
    ///
    /// Phase 1 slice D: the append is refused when the task is in a
    /// terminal non-completed status (`cancelled`/`failed`/`blocked`/
    /// `unknown_outcome`) -- previously an append to a cancelled task's
    /// thread succeeded unconditionally. The status read and the inserts
    /// are one `Immediate` transaction, so a cancel racing the append
    /// cannot interleave (mirrors `complete_thread_reply`'s R3-01 guard).
    /// Appending to a `completed` task stays allowed: that is the outcome
    /// note's own path. Non-terminal tasks are unaffected.
    pub fn append_thread_reply_message(
        &mut self,
        task_id: &str,
        content: &str,
        backend_id: &str,
        now_ms: i64,
    ) -> Result<ThreadReplyMessage, ContractError> {
        self.ensure_storage_writable()?;
        if content.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "thread reply content must not be empty".into(),
            ));
        }
        let (link, _) = self.thread_source_link(task_id)?;
        let thread_id = link.artifact_ref.clone();
        let scope = link.scope.clone();
        let message_id = self.next_id("msg", now_ms, &format!("{thread_id}:assistant:{task_id}"));
        let link_id = self.next_id("link", now_ms, &format!("{task_id}:reply"));
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let status: String = tx
            .query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        if matches!(
            status.as_str(),
            "failed" | "blocked" | "cancelled" | "unknown_outcome"
        ) {
            return Err(ContractError::InvalidState(format!(
                "cannot append thread reply for task '{task_id}' in terminal status '{status}'"
            )));
        }
        tx.execute(
            "INSERT INTO conversation_messages (message_id, thread_id, role, content, model_id, created_at_ms)
             VALUES (?1, ?2, 'assistant', ?3, ?4, ?5)",
            params![message_id, thread_id, content, backend_id, now_ms],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE conversation_threads SET model_id = ?1, updated_at_ms = ?2 WHERE thread_id = ?3",
            params![backend_id, now_ms, thread_id],
        )
        .map_err(storage)?;
        tx.execute(
            "INSERT INTO task_workspace_links (
                link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref, created_at_ms
             ) VALUES (?1, ?2, 'thread_reply', ?3, 'conversation_thread', ?4, ?5, ?6)",
            params![link_id, task_id, scope, thread_id, message_id, now_ms],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(ThreadReplyMessage {
            message_id,
            thread_id,
            role: "assistant".to_string(),
            content: content.to_string(),
            model_id: Some(backend_id.to_string()),
            created_at_ms: now_ms,
        })
    }

    /// Persists a worker-generated assistant reply and completes the
    /// `thread_message` task in ONE transaction (Phase 1 slice B): append
    /// the assistant message (stamped with the chat backend id), record the
    /// retrieval provenance rows and the `thread_reply` link row, then move
    /// the task to `completed` with the thread ref + reply digest as the
    /// result and the goal to `completed`, with a `task_history` row.
    ///
    /// R3-01 (P0 reconciliation): this mirrors
    /// `complete_task_with_workbook`'s idempotent completion semantics
    /// instead of duplicating transition logic. The lease/status check,
    /// the idempotency lookup, and all inserts are one `Immediate`
    /// transaction: a task already completed with the identical reply
    /// (same text + backend) returns the persisted receipt and writes
    /// nothing; a different reply (or a different result category) on an
    /// already-completed task is a conflicting completion and is rejected,
    /// never merged; completing from a terminal non-completed status is
    /// rejected. The pre-transaction `verify_active_lease` call is gone --
    /// the check now happens inside the transaction, so a concurrent
    /// completion cannot interleave. It deliberately does NOT reuse
    /// `complete_task_with_workbook`, whose effects update and "Classified
    /// note" episodic-memory write would record false provenance for a
    /// chat reply (no artifact was classified here). The reply itself is
    /// the durable effect and lives in `conversation_messages`; no second
    /// memory record is written.
    ///
    /// Lost-ack safety: if a `thread_reply` link already exists for this
    /// task, the existing reply is reused and no second assistant message
    /// is appended. (When the task is still leased, the pre-existing reply
    /// wins even if the retry carries different text -- the persisted
    /// reply is the durable effect. Once the task is `completed`, the
    /// P0 rule above applies and a different reply is a conflict.)
    pub fn complete_thread_reply(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        completion: &ThreadReplyCompletion,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.ensure_storage_writable()?;
        if completion.reply_text.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "thread reply text must not be empty".into(),
            ));
        }
        let (link, goal_id) = self.thread_source_link(task_id)?;
        let thread_id = link.artifact_ref.clone();
        let scope = link.scope.clone();
        self.ensure_thread_reply_retrieval_table()?;
        // Candidate ids are minted before the transaction opens (`next_id`
        // needs `&mut self` and cannot run while the tx borrows the conn).
        let candidate_message_id =
            self.next_id("msg", now_ms, &format!("{thread_id}:assistant:{task_id}"));
        let candidate_link_id = self.next_id("link", now_ms, &format!("{task_id}:reply"));

        // Immediate transaction: the status/lease check, the idempotency
        // lookup, and all inserts below are one atomic unit. A concurrent
        // second completion blocks on the write lock (busy_timeout = 5 s),
        // then observes status='completed' and replays instead of
        // inserting duplicates.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;

        // In-transaction lease + status read (R3-01): replaces the
        // pre-transaction `verify_active_lease` call.
        let row: (
            String,
            i64,
            Option<i64>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = tx
            .query_row(
                "SELECT status, lease_generation, lease_deadline_ms,
                        result_category, result_artifact_ref, result_digest_sha256,
                        backend_id
                 FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;

        let (
            status,
            stored_generation,
            stored_deadline,
            stored_category,
            stored_ref,
            stored_digest,
            stored_backend,
        ) = row;

        if stored_generation != lease_generation {
            return Err(ContractError::StaleLeaseGeneration {
                got: lease_generation,
            });
        }
        if let Some(deadline) = stored_deadline {
            if now_ms > deadline {
                return Err(ContractError::LeaseExpired {
                    deadline_ms: deadline,
                    now_ms,
                });
            }
        }

        // Reuse an already-persisted reply instead of appending a second one.
        let existing: Option<String> = tx
            .query_row(
                "SELECT provenance_ref FROM task_workspace_links
                 WHERE task_id = ?1 AND role = 'thread_reply'
                 ORDER BY created_at_ms ASC, link_id ASC LIMIT 1",
                [task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?;
        let existing_content: Option<String> = match &existing {
            Some(message_id) => Some(
                tx.query_row(
                    "SELECT content FROM conversation_messages WHERE message_id = ?1",
                    [message_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?
                .ok_or_else(|| {
                    ContractError::NotFound(format!("reply message '{message_id}'"))
                })?,
            ),
            None => None,
        };

        // Idempotent replay: a task already completed with the identical
        // reply returns the persisted receipt and writes nothing. Any
        // difference in the persisted result is a conflicting completion
        // and is rejected, never merged or re-executed.
        if status == "completed" {
            let expected_digest = existing_content
                .as_deref()
                .map(|c| sha256_hex(c.as_bytes()));
            let identical = stored_category.as_deref() == Some("thread_reply")
                && existing.as_ref().map_or(false, |message_id| {
                    stored_ref.as_deref()
                        == Some(format!("thread:{thread_id}:{message_id}").as_str())
                })
                && existing_content.as_deref() == Some(completion.reply_text.as_str())
                && stored_digest.as_deref() == expected_digest.as_deref()
                && stored_backend.as_deref() == Some(completion.backend_id.as_str());
            if identical {
                drop(tx);
                return self.get_goal_summary(&goal_id);
            }
            return Err(ContractError::InvalidState(format!(
                "conflicting completion for already-completed task '{task_id}'"
            )));
        }
        if matches!(
            status.as_str(),
            "failed" | "blocked" | "cancelled" | "unknown_outcome"
        ) {
            return Err(ContractError::InvalidState(format!(
                "cannot complete task '{task_id}' in terminal status '{status}'"
            )));
        }
        let prev_status = status;

        let (reply_message_id, reply_content) = match (existing, existing_content) {
            (Some(message_id), Some(content)) => (message_id, content),
            (None, None) => {
                let message_id = candidate_message_id;
                tx.execute(
                    "INSERT INTO conversation_messages (message_id, thread_id, role, content, model_id, created_at_ms)
                     VALUES (?1, ?2, 'assistant', ?3, ?4, ?5)",
                    params![
                        message_id,
                        thread_id,
                        completion.reply_text,
                        completion.backend_id,
                        now_ms
                    ],
                )
                .map_err(storage)?;
                tx.execute(
                    "UPDATE conversation_threads SET model_id = ?1, updated_at_ms = ?2 WHERE thread_id = ?3",
                    params![completion.backend_id, now_ms, thread_id],
                )
                .map_err(storage)?;
                let link_id = candidate_link_id;
                tx.execute(
                    "INSERT INTO task_workspace_links (
                        link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref, created_at_ms
                     ) VALUES (?1, ?2, 'thread_reply', ?3, 'conversation_thread', ?4, ?5, ?6)",
                    params![link_id, task_id, scope, thread_id, message_id, now_ms],
                )
                .map_err(storage)?;
                (message_id, completion.reply_text.clone())
            }
            _ => {
                return Err(ContractError::Storage(
                    "thread_reply link without a reply message".into(),
                ))
            }
        };

        for item in &completion.retrieval {
            tx.execute(
                "INSERT OR IGNORE INTO thread_reply_retrieval
                 (task_id, reply_message_id, provenance, source_kind, source_ref, snippet, retrieved_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    task_id,
                    reply_message_id,
                    item.provenance,
                    item.source_kind,
                    item.source_ref,
                    item.snippet,
                    now_ms
                ],
            )
            .map_err(storage)?;
        }

        let result_ref = format!("thread:{thread_id}:{reply_message_id}");
        let result_digest = sha256_hex(reply_content.as_bytes());
        tx.execute(
            "UPDATE tasks
             SET status = 'completed',
                 status_reason = 'thread_reply_appended',
                 version = version + 1,
                 lease_deadline_ms = NULL,
                 result_category = 'thread_reply',
                 result_artifact_ref = ?1,
                 result_digest_sha256 = ?2,
                 backend_id = ?3,
                 updated_at_ms = ?4
             WHERE task_id = ?5 AND lease_generation = ?6",
            params![
                result_ref,
                result_digest,
                completion.backend_id,
                now_ms,
                task_id,
                lease_generation
            ],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE goals SET status = 'completed', updated_at_ms = ?1 WHERE goal_id = ?2",
            params![now_ms, goal_id],
        )
        .map_err(storage)?;
        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, 'completed', ?3, 'thread_reply_appended', ?4, ?5)",
            params![
                task_id,
                prev_status,
                lease_generation,
                format!("corr-done-{task_id}"),
                now_ms
            ],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;

        self.get_goal_summary(&goal_id)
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
                 ORDER BY created_at_ms ASC, rowid ASC",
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

/// Splits owner text into safe FTS5 search terms for thread-reply
/// retrieval (Phase 1 slice B): lowercased alphanumeric words of length
/// >= 2, de-duplicated, capped at 8. Terms are alphanumeric only, so quoting
/// them into an FTS5 `MATCH` query cannot inject query syntax.
pub(crate) fn thread_reply_fts_terms(content: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in content.split(|c: char| !c.is_alphanumeric()) {
        let term = raw.to_ascii_lowercase();
        if term.chars().count() >= 2 && !terms.contains(&term) {
            terms.push(term);
        }
        if terms.len() >= 8 {
            break;
        }
    }
    terms
}

fn truncate_snippet(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn open_store() -> (TempDir, DurableStore) {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let store = DurableStore::open(&db_path).expect("open store");
        (tmp, store)
    }

    #[test]
    fn thread_message_task_persists_message_and_queued_task() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();

        let out = store
            .submit_thread_message_task("thread-1", "hello, assistant", "key-1", "auto", 2_000)
            .unwrap();
        assert!(!out.replayed);
        assert_eq!(out.task_status, TaskStatus::Queued);
        assert_eq!(out.message.role, "owner");
        assert_eq!(out.message.content, "hello, assistant");

        // Persisted message row.
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].message_id, out.message.message_id);

        // Persisted goal + queued task rows.
        let summary = store.get_goal_summary(&out.goal_id).unwrap();
        assert_eq!(summary.task_id, out.task_id);
        assert_eq!(summary.task_status, TaskStatus::Queued);
        assert_eq!(summary.goal_status, "active");
        assert_eq!(summary.scope, "personal");

        // Task links back to its thread.
        let links = store
            .list_task_workspace_links(&out.task_id, &["personal"])
            .unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].role, "thread_source");
        assert_eq!(links[0].artifact_ref, "thread-1");
        assert_eq!(links[0].provenance_ref, out.message.message_id);
    }

    #[test]
    fn thread_message_task_idempotent_replay_creates_no_duplicate() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();

        let first = store
            .submit_thread_message_task("thread-1", "same content", "key-9", "auto", 2_000)
            .unwrap();
        let replay = store
            .submit_thread_message_task("thread-1", "same content", "key-9", "auto", 3_000)
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.message.message_id, first.message.message_id);
        assert_eq!(replay.goal_id, first.goal_id);
        assert_eq!(replay.task_id, first.task_id);
        assert_eq!(replay.task_status, TaskStatus::Queued);

        // Still exactly one message and one goal/task.
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 1);
        assert_eq!(
            store.get_goal_summary(&first.goal_id).unwrap().task_id,
            first.task_id
        );

        // A different key is a genuinely new send.
        let second = store
            .submit_thread_message_task("thread-1", "same content", "key-10", "auto", 4_000)
            .unwrap();
        assert!(!second.replayed);
        assert_ne!(second.task_id, first.task_id);
        assert_ne!(second.message.message_id, first.message.message_id);
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 2);
    }

    #[test]
    fn thread_message_task_rejects_empty_content_and_unknown_thread() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();

        assert!(store
            .submit_thread_message_task("thread-1", "   ", "key-1", "auto", 2_000)
            .is_err());
        assert!(matches!(
            store.submit_thread_message_task("missing-thread", "hi", "key-1", "auto", 2_000),
            Err(ContractError::NotFound(_))
        ));
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 0);
    }

    #[test]
    fn thread_message_mode_persisted_and_replay_returns_original_mode() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();

        let out = store
            .submit_thread_message_task("thread-1", "research this", "key-mode", "research", 2_000)
            .unwrap();
        assert_eq!(out.mode, "research");
        assert_eq!(
            store.get_thread_message_mode(&out.task_id).unwrap(),
            Some("research".to_string())
        );

        // Replay with a different mode still returns the original mode.
        let replay = store
            .submit_thread_message_task("thread-1", "research this", "key-mode", "ask", 3_000)
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.mode, "research");

        // Unknown mode is rejected and persists nothing.
        assert!(store
            .submit_thread_message_task("thread-1", "hi", "key-bad", "bogus", 4_000)
            .is_err());
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 1);
    }

    fn insert_dog_fact(store: &mut DurableStore) {
        use crate::MemoryEntryInput;
        store
            .insert_memory(
                &MemoryEntryInput {
                    record_id: "mem-dog-1".to_string(),
                    memory_class: "semantic".to_string(),
                    scope: "personal".to_string(),
                    sensitivity: "personal".to_string(),
                    source_kind: "owner_confirmed".to_string(),
                    source_ref: "owner-note".to_string(),
                    statement: "The owner's dog is named Biscuit.".to_string(),
                    confidence_bp: 10000,
                    valid_from_ms: 1_000,
                    expires_at_ms: None,
                },
                2_000,
            )
            .unwrap();
    }

    #[test]
    fn thread_reply_context_retrieves_local_memory_with_provenance() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        insert_dog_fact(&mut store);

        let out = store
            .submit_thread_message_task(
                "thread-1",
                "What is my dog called?",
                "key-ctx",
                "research",
                3_000,
            )
            .unwrap();
        let ctx = store.get_thread_reply_context(&out.task_id, 4_000).unwrap();
        assert_eq!(ctx.thread_id, "thread-1");
        assert_eq!(ctx.scope, "personal");
        assert_eq!(ctx.mode, ThreadMode::Research);
        assert_eq!(ctx.source_message_id, out.message.message_id);
        assert_eq!(ctx.history.len(), 1);
        assert_eq!(ctx.history[0].role, "owner");
        assert_eq!(ctx.history[0].content, "What is my dog called?");
        assert_eq!(ctx.retrieval.len(), 1);
        assert_eq!(ctx.retrieval[0].provenance, "local memory");
        assert_eq!(ctx.retrieval[0].source_kind, "owner_confirmed");
        assert_eq!(ctx.retrieval[0].source_ref, "mem-dog-1");
        assert!(ctx.retrieval[0].snippet.contains("Biscuit"));
    }

    #[test]
    fn thread_reply_context_reports_no_retrieval_when_nothing_matches() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task(
                "thread-1",
                "What is the capital of France?",
                "key-ctx-none",
                "ask",
                2_000,
            )
            .unwrap();
        let ctx = store.get_thread_reply_context(&out.task_id, 3_000).unwrap();
        assert!(ctx.retrieval.is_empty());
        assert_eq!(ctx.history.len(), 1);
    }

    #[test]
    fn complete_thread_reply_appends_message_records_provenance_and_completes() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        insert_dog_fact(&mut store);
        let out = store
            .submit_thread_message_task(
                "thread-1",
                "What is my dog called?",
                "key-done",
                "research",
                2_000,
            )
            .unwrap();
        let lease = store
            .claim_next_task("worker-1", 30_000, 3_000)
            .unwrap()
            .expect("claim");
        assert_eq!(lease.task_id, out.task_id);

        let ctx = store.get_thread_reply_context(&out.task_id, 3_100).unwrap();
        assert_eq!(ctx.retrieval.len(), 1);
        let summary = store
            .complete_thread_reply(
                &out.task_id,
                lease.lease_generation,
                &ThreadReplyCompletion {
                    reply_text: "Your dog is called Biscuit.".to_string(),
                    backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                    retrieval: ctx.retrieval.clone(),
                },
                4_000,
            )
            .unwrap();
        assert_eq!(summary.task_status, TaskStatus::Completed);
        assert_eq!(summary.goal_status, "completed");
        assert_eq!(summary.category.as_deref(), Some("thread_reply"));
        assert!(summary
            .result_artifact_ref
            .as_deref()
            .unwrap()
            .starts_with("thread:thread-1:"));
        assert_eq!(
            summary.result_digest_sha256.as_deref(),
            Some(sha256_hex("Your dog is called Biscuit.".as_bytes()).as_str())
        );
        assert_eq!(
            summary.backend_id.as_deref(),
            Some("test_fake:deterministic_fixture_v1")
        );

        // Persisted assistant reply in the thread.
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].role, "assistant");
        assert_eq!(messages[1].content, "Your dog is called Biscuit.");
        assert_eq!(
            messages[1].model_id.as_deref(),
            Some("test_fake:deterministic_fixture_v1")
        );

        // Retrieval provenance recorded alongside the reply.
        let recorded = store.list_thread_reply_retrieval(&out.task_id).unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].source_ref, "mem-dog-1");
        assert_eq!(recorded[0].provenance, "local memory");

        // Link row ties the task to the reply.
        let links = store
            .list_task_workspace_links(&out.task_id, &["personal"])
            .unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[1].role, "thread_reply");
        assert_eq!(links[1].artifact_ref, "thread-1");
        assert_eq!(links[1].provenance_ref, messages[1].message_id);
    }

    #[test]
    fn complete_thread_reply_reuses_existing_reply_on_lost_ack() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "hello again", "key-lost", "ask", 2_000)
            .unwrap();
        let lease = store
            .claim_next_task("worker-1", 30_000, 3_000)
            .unwrap()
            .expect("claim");

        // Simulate a prior completion whose acknowledgement was lost: the
        // reply + link row already exist, but the task is still leased.
        let reply_id = store.next_id("msg", 3_100, "lost-ack-reply");
        store
            .conn
            .execute(
                "INSERT INTO conversation_messages (message_id, thread_id, role, content, model_id, created_at_ms)
                 VALUES (?1, 'thread-1', 'assistant', 'first reply', 'test_fake:deterministic_fixture_v1', 3100)",
                [&reply_id],
            )
            .unwrap();
        let link_id = store.next_id("link", 3_100, "lost-ack-link");
        store
            .conn
            .execute(
                "INSERT INTO task_workspace_links
                 (link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref, created_at_ms)
                 VALUES (?1, ?2, 'thread_reply', 'personal', 'conversation_thread', 'thread-1', ?3, 3100)",
                rusqlite::params![link_id, out.task_id, reply_id],
            )
            .unwrap();

        let summary = store
            .complete_thread_reply(
                &out.task_id,
                lease.lease_generation,
                &ThreadReplyCompletion {
                    reply_text: "second reply that must not be appended".to_string(),
                    backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                    retrieval: vec![],
                },
                4_000,
            )
            .unwrap();
        assert_eq!(summary.task_status, TaskStatus::Completed);
        // Exactly one assistant message: the first reply, not a duplicate.
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].content, "first reply");
        assert_eq!(
            summary.result_digest_sha256.as_deref(),
            Some(sha256_hex("first reply".as_bytes()).as_str())
        );
    }

    #[test]
    fn complete_thread_reply_rejects_stale_generation_and_appends_nothing() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "hello", "key-stale", "ask", 2_000)
            .unwrap();
        let lease = store
            .claim_next_task("worker-1", 30_000, 3_000)
            .unwrap()
            .expect("claim");
        let err = store
            .complete_thread_reply(
                &out.task_id,
                lease.lease_generation + 5,
                &ThreadReplyCompletion {
                    reply_text: "must not persist".to_string(),
                    backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                    retrieval: vec![],
                },
                4_000,
            )
            .unwrap_err();
        assert!(
            matches!(err, ContractError::StaleLeaseGeneration { .. }),
            "{err}"
        );
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 1);
    }

    /// R3-01 (P0 reconciliation): an identical replay after completion
    /// returns the persisted receipt and writes nothing; a replay with a
    /// *different* reply is a conflicting completion and is rejected, with
    /// the persisted first reply untouched.
    #[test]
    fn complete_thread_reply_rejects_conflicting_replay_after_completion() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "hello", "key-conflict", "ask", 2_000)
            .unwrap();
        let lease = store
            .claim_next_task("worker-1", 30_000, 3_000)
            .unwrap()
            .expect("claim");
        let completion = ThreadReplyCompletion {
            reply_text: "first reply".to_string(),
            backend_id: "test_fake:deterministic_fixture_v1".to_string(),
            retrieval: vec![],
        };
        let summary = store
            .complete_thread_reply(&out.task_id, lease.lease_generation, &completion, 4_000)
            .unwrap();
        assert_eq!(summary.task_status, TaskStatus::Completed);

        // Identical replay returns the same receipt and writes nothing.
        let replay = store
            .complete_thread_reply(&out.task_id, lease.lease_generation, &completion, 4_100)
            .unwrap();
        assert_eq!(replay, summary);
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 2);

        // Conflicting replay: a different reply text is rejected.
        let err = store
            .complete_thread_reply(
                &out.task_id,
                lease.lease_generation,
                &ThreadReplyCompletion {
                    reply_text: "a different reply".to_string(),
                    backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                    retrieval: vec![],
                },
                4_200,
            )
            .unwrap_err();
        assert!(
            matches!(err, ContractError::InvalidState(_)),
            "unexpected error: {err}"
        );
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].content, "first reply");
    }

    /// R3-01: completing from a terminal non-completed status is rejected
    /// and appends nothing.
    #[test]
    fn complete_thread_reply_rejects_completion_from_terminal_status() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "hello", "key-terminal", "ask", 2_000)
            .unwrap();
        let lease = store
            .claim_next_task("worker-1", 30_000, 3_000)
            .unwrap()
            .expect("claim");
        store
            .transition_task_terminal_or_blocked(
                &out.task_id,
                lease.lease_generation,
                TaskStatus::Failed,
                "boom",
                None,
                3_500,
            )
            .unwrap();
        let err = store
            .complete_thread_reply(
                &out.task_id,
                lease.lease_generation,
                &ThreadReplyCompletion {
                    reply_text: "too late".to_string(),
                    backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                    retrieval: vec![],
                },
                4_000,
            )
            .unwrap_err();
        assert!(
            matches!(err, ContractError::InvalidState(_)),
            "unexpected error: {err}"
        );
        assert_eq!(store.get_thread_messages("thread-1").unwrap().len(), 1);
    }

    #[test]
    fn append_thread_reply_message_records_outcome_note() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "run the plan", "key-note", "auto", 2_000)
            .unwrap();
        let appended = store
            .append_thread_reply_message(
                &out.task_id,
                "Plan executed. Result artifact: xlsx-task-abc.",
                "goap_plan:abc123",
                3_000,
            )
            .unwrap();
        assert_eq!(appended.thread_id, "thread-1");
        assert_eq!(appended.role, "assistant");
        assert_eq!(
            appended.model_id.as_deref(),
            Some("goap_plan:abc123")
        );
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].message_id, appended.message_id);
        let links = store
            .list_task_workspace_links(&out.task_id, &["personal"])
            .unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[1].role, "thread_reply");
        // Task itself is untouched (still queued): this only appends.
        let summary = store.get_goal_summary(&out.goal_id).unwrap();
        assert_eq!(summary.task_status, TaskStatus::Queued);
    }

    #[test]
    fn append_thread_reply_message_rejects_cancelled_task_and_appends_nothing() {
        let (_tmp, mut store) = open_store();
        store
            .create_thread("thread-1", "personal", "Test thread", "model-x", 1_000)
            .unwrap();
        let out = store
            .submit_thread_message_task("thread-1", "run the plan", "key-note-cancel", "auto", 2_000)
            .unwrap();
        // Owner cancels while the task is still queued (the same terminal
        // state a leased task reaches when cancelled mid-generation).
        let cancelled = store
            .cancel_task(&out.task_id, "cancelled_by_owner", 2_500)
            .unwrap();
        assert!(!cancelled.already_terminal);
        assert_eq!(cancelled.task_status, TaskStatus::Cancelled);

        let err = store
            .append_thread_reply_message(
                &out.task_id,
                "This must never appear.",
                "goap_plan:abc123",
                3_000,
            )
            .expect_err("append to a cancelled task must be refused");
        assert!(matches!(err, ContractError::InvalidState(_)), "{err}");

        // Nothing appended: still only the owner message, no thread_reply link.
        let messages = store.get_thread_messages("thread-1").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, "owner");
        let links = store
            .list_task_workspace_links(&out.task_id, &["personal"])
            .unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].role, "thread_source");
        // The task itself stays cancelled.
        let summary = store.get_goal_summary(&out.goal_id).unwrap();
        assert_eq!(summary.task_status, TaskStatus::Cancelled);
    }
}
