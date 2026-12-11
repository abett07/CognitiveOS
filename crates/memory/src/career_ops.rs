//! Career records reuse scoped memory, derivation edges and retained deletion tombstones.
use cognitive_career::{
    ApplicationSnapshot, ApplicationSnapshotSummary, CandidateProfile, CandidateProfileSummary,
    InterviewBrief, MockApplicationView,
};
use cognitive_contracts::ops::{CaptureInboxRequest, CommitmentRecord, ConfirmCommitmentRequest};
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

use crate::DurableStore;

const SCOPE: &str = "career.private";

impl DurableStore {
    /// Lists imported candidate profile summaries without exposing demographic or sensitive fields.
    pub fn list_candidate_profiles(&self) -> Result<Vec<CandidateProfileSummary>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT record_id, statement, created_at_ms
                 FROM memory_records
                 WHERE scope = ?1 AND source_ref = 'candidate_profile' AND superseded_by_id IS NULL
                 ORDER BY created_at_ms DESC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![SCOPE], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(storage)?;
        let mut out = Vec::new();
        for row in rows {
            let (profile_id, raw, created_at_ms) = row.map_err(storage)?;
            let profile: CandidateProfile = serde_json::from_str(&raw)
                .map_err(|e| ContractError::Serialization(e.to_string()))?;
            let full_name = profile
                .facts
                .iter()
                .find(|f| f.key == "full_name" && f.source_kind == "owner_confirmed")
                .map(|f| f.value.clone());
            let experience_count = profile
                .experience
                .iter()
                .filter(|e| e.source_kind == "owner_confirmed")
                .count();
            out.push(CandidateProfileSummary {
                profile_id,
                full_name,
                experience_count,
                created_at_ms,
            });
        }
        Ok(out)
    }

    pub fn list_application_snapshots(
        &self,
    ) -> Result<Vec<ApplicationSnapshotSummary>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT statement
                 FROM memory_records
                 WHERE scope = ?1 AND source_ref = 'application_snapshot' AND superseded_by_id IS NULL
                 ORDER BY created_at_ms DESC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![SCOPE], |r| r.get::<_, String>(0))
            .map_err(storage)?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(storage)?;
            let snap: ApplicationSnapshot = serde_json::from_str(&raw)
                .map_err(|e| ContractError::Serialization(e.to_string()))?;
            out.push(ApplicationSnapshotSummary {
                snapshot_id: snap.snapshot_id,
                ats_platform: snap.job.ats_platform,
                ats_job_id: snap.job.ats_job_id,
                company: snap.job.company,
                title: snap.job.title,
                resume_sha256: snap.resume.content_sha256,
                submission_state: snap.submission_state,
            });
        }
        Ok(out)
    }

    /// §16.4: Records an interview or follow-up date linked to a saved application snapshot
    /// through the exact same Inbox capture + commitment confirmation workflow.
    pub fn record_interview_followup(
        &mut self,
        snapshot_id: &str,
        custom_title: Option<&str>,
        due_local_date: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let date = crate::inbox_today::validate_due_local_date(due_local_date)?;
        crate::inbox_today::resolve_due_local_date(date, timezone)?;
        let snapshot = self.application_snapshot(snapshot_id)?;
        let title = custom_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "Interview follow-up: {} at {}",
                    snapshot.job.title, snapshot.job.company
                )
            });

        let request_id = format!("interview-followup:{snapshot_id}:{due_local_date}");
        let confirm_request_id = format!("confirm-interview-followup:{snapshot_id}:{due_local_date}");
        let inbox = self.capture_inbox_item(
            &CaptureInboxRequest {
                request_id,
                raw_text: format!("{title} on {due_local_date}"),
                source: format!("interview_brief:{snapshot_id}"),
                scope: "career.inbox".to_string(),
                url_ref: Some(snapshot.job.source_url.clone()),
                owner_timezone: timezone.to_string(),
            },
            now_ms,
        )?;
        let commitment = self.confirm_inbox_commitment(
            &ConfirmCommitmentRequest {
                confirm_request_id,
                inbox_id: inbox.inbox_id.clone(),
                title,
                due_local_date: Some(due_local_date.to_string()),
                due_at_ms: None,
                is_all_day: true,
                timezone: timezone.to_string(),
            },
            now_ms,
        )?;
        // Link the commitment record in derivation metadata so deleting the snapshot/profile
        // tracks derived career references cleanly.
        self.link_derivation(snapshot_id, "memory_record", &inbox.inbox_id, now_ms)?;
        Ok(commitment)
    }
    /// Trusted owner entry point only. Web pages and inference cannot confirm a profile.
    pub fn save_candidate_profile(&mut self, profile: &CandidateProfile, now_ms: i64) -> Result<String, ContractError> {
        let mut keys = std::collections::BTreeSet::new();
        for f in &profile.facts {
            if f.key.trim().is_empty() || f.source_ref.trim().is_empty() || !keys.insert(&f.key) {
                return Err(ContractError::InvalidState("profile facts require unique keys and provenance".into()));
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for e in &profile.experience {
            if e.item_id.trim().is_empty() || !ids.insert(&e.item_id) {
                return Err(ContractError::InvalidState("experience requires unique source IDs".into()));
            }
        }
        let raw = serde_json::to_string(profile).map_err(|e| ContractError::Serialization(e.to_string()))?;
        let id = format!("profile-{}", sha256_hex(raw.as_bytes()));
        self.save_career_record(&id, "candidate_profile", profile, None, now_ms)?;
        Ok(id)
    }

    pub fn candidate_profile(&self, id: &str) -> Result<CandidateProfile, ContractError> {
        self.career_record(id, "candidate_profile")
    }

    pub fn save_application_snapshot(&mut self, profile_id: &str, snapshot: &ApplicationSnapshot, now_ms: i64) -> Result<(), ContractError> {
        let profile = self.candidate_profile(profile_id)?;
        let expected = ApplicationSnapshot::freeze(&snapshot.job, &profile, &snapshot.resume)?;
        if expected != *snapshot {
            return Err(ContractError::InvalidState("snapshot does not match verified sources".into()));
        }
        self.save_career_record(&snapshot.snapshot_id, "application_snapshot", snapshot, Some(profile_id), now_ms)
    }

    pub fn application_snapshot(&self, id: &str) -> Result<ApplicationSnapshot, ContractError> {
        self.career_record(id, "application_snapshot")
    }

    pub fn save_interview_brief(&mut self, brief: &InterviewBrief, now_ms: i64) -> Result<(), ContractError> {
        let snapshot = self.application_snapshot(&brief.snapshot_id)?;
        if cognitive_career::prepare_interview_brief(&snapshot) != *brief {
            return Err(ContractError::InvalidState("brief does not match retained application".into()));
        }
        self.save_career_record(&brief.brief_id, "interview_brief", brief, Some(&brief.snapshot_id), now_ms)
    }

    pub fn interview_brief(&self, id: &str) -> Result<InterviewBrief, ContractError> {
        self.career_record(id, "interview_brief")
    }

    fn career_record<T: DeserializeOwned>(&self, id: &str, kind: &str) -> Result<T, ContractError> {
        let raw: String = self.conn.query_row(
            "SELECT statement FROM memory_records WHERE record_id = ?1 AND scope = ?2 AND source_ref = ?3",
            params![id, SCOPE, kind], |r| r.get(0),
        ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound(format!("career {kind}: {id}")))?;
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    /// Record, search index and source edge commit together. Identical retries are idempotent;
    /// a deleted source cannot be recreated by replaying an old request.
    fn save_career_record<T: Serialize>(&mut self, id: &str, kind: &str, value: &T, parent: Option<&str>, now_ms: i64) -> Result<(), ContractError> {
        if let Some(reason) = self.global_pause_reason()? {
            return Err(ContractError::GlobalPauseActive { reason });
        }
        let raw = serde_json::to_string(value).map_err(|e| ContractError::Serialization(e.to_string()))?;
        let tx = self.conn.transaction().map_err(storage)?;
        let deleted: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM deletion_tombstones WHERE record_id = ?1)", [id], |r| r.get(0)).map_err(storage)?;
        if deleted { return Err(ContractError::InvalidState("career source was deleted".into())); }
        if let Some(parent) = parent {
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM memory_records WHERE record_id = ?1 AND scope = ?2)", params![parent, SCOPE], |r| r.get(0)).map_err(storage)?;
            if !exists { return Err(ContractError::NotFound("career source".into())); }
        }
        let existing: Option<(String, String)> = tx.query_row("SELECT statement, source_ref FROM memory_records WHERE record_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(storage)?;
        if let Some((content, stored_kind)) = existing {
            if content != raw || stored_kind != kind { return Err(ContractError::InvalidState("immutable career record conflict".into())); }
        } else {
            tx.execute("INSERT INTO memory_records (record_id, memory_class, scope, sensitivity, source_kind, source_ref, statement, confidence_bp, valid_from_ms, created_at_ms) VALUES (?1, 'archival', ?2, 'private_career', 'tool_verified', ?3, ?4, 10000, ?5, ?5)", params![id, SCOPE, kind, raw, now_ms]).map_err(storage)?;
            tx.execute("INSERT INTO memory_fts (record_id, statement) VALUES (?1, ?2)", params![id, raw]).map_err(storage)?;
        }
        if let Some(parent) = parent {
            tx.execute("INSERT OR IGNORE INTO memory_derivations (parent_record_id, derived_kind, derived_ref, created_at_ms) VALUES (?1, 'memory_record', ?2, ?3)", params![parent, id, now_ms]).map_err(storage)?;
        }
        tx.commit().map_err(storage)
    }
}

fn storage(e: rusqlite::Error) -> ContractError { ContractError::Storage(e.to_string()) }

mod mock {
    use std::collections::BTreeMap;

    use cognitive_career::mock_ats::{Draft, MockApplication, Receipt, State};
    use cognitive_contracts::ops::{ReviewCategory, ReviewQueueItem};
    use rusqlite::{Transaction, TransactionBehavior};
    use serde::Deserialize;

    use super::*;

    const KIND: &str = "mock_ats_application";

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Record {
        profile_id: String,
        application: MockApplication,
    }

    pub enum MockDecision<'a> {
        Revise(&'a BTreeMap<String, String>),
        Approve(&'a str),
        Submit { lose_receipt: bool },
        Reconcile,
    }

    impl DurableStore {
        pub fn start_mock_application(
            &mut self,
            profile_id: &str,
            snapshot_id: &str,
            now_ms: i64,
        ) -> Result<Draft, ContractError> {
            let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(storage)?;
            check_pause(&tx)?;
            let application = prepare(&tx, profile_id, snapshot_id, &BTreeMap::new(), now_ms)?;
            let id = &application.draft.id;
            if let Some(existing) = load(&tx, id)? {
                if existing.profile_id == profile_id
                    && existing.application.draft.snapshot_id == snapshot_id
                {
                    return Ok(existing.application.draft);
                }
                return Err(invalid("a mock application already exists for this ATS job"));
            }
            let deleted: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM deletion_tombstones WHERE record_id = ?1)",
                [id], |r| r.get(0),
            ).map_err(storage)?;
            if deleted {
                return Err(invalid("this mock application was deleted"));
            }
            let record = Record { profile_id: profile_id.into(), application };
            let id = &record.application.draft.id;
            // Field values and receipts stay out of the FTS index.
            tx.execute(
                "INSERT INTO memory_records (record_id, memory_class, scope, sensitivity,
                    source_kind, source_ref, statement, confidence_bp, valid_from_ms, created_at_ms)
                 VALUES (?1, 'archival', ?2, 'private_career', 'tool_verified', ?3, ?4, 10000, ?5, ?5)",
                params![id, SCOPE, KIND, encode(&record)?, now_ms],
            ).map_err(storage)?;
            for parent in [profile_id, snapshot_id] {
                tx.execute(
                    "INSERT INTO memory_derivations (parent_record_id, derived_kind, derived_ref, created_at_ms)
                     VALUES (?1, 'memory_record', ?2, ?3)",
                    params![parent, id, now_ms],
                ).map_err(storage)?;
            }
            tx.commit().map_err(storage)?;
            Ok(record.application.draft)
        }

        pub fn list_mock_applications(&self) -> Result<Vec<MockApplicationView>, ContractError> {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT statement FROM memory_records WHERE scope = ?1 AND source_ref = ?2
                     ORDER BY created_at_ms DESC",
                )
                .map_err(storage)?;
            let rows = stmt
                .query_map(params![SCOPE, KIND], |row| row.get::<_, String>(0))
                .map_err(storage)?;
            let mut out = Vec::new();
            for row in rows {
                let record: Record = decode(&row.map_err(storage)?)?;
                let (draft, receipt) = observed(record);
                out.push(MockApplicationView { draft, receipt });
            }
            Ok(out)
        }

        pub fn inspect_mock_application(
            &self,
            id: &str,
        ) -> Result<(Draft, Option<Receipt>), ContractError> {
            let record = load(&self.conn, id)?.ok_or_else(|| missing(id))?;
            Ok(observed(record))
        }

        pub fn decide_mock_application(
            &mut self,
            id: &str,
            version: i64,
            decision: MockDecision<'_>,
            now_ms: i64,
        ) -> Result<(Draft, Option<Receipt>), ContractError> {
            let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(storage)?;
            check_pause(&tx)?;
            let mut record = load(&tx, id)?.ok_or_else(|| missing(id))?;
            let draft = &record.application.draft;
            if draft.version != version {
                return Err(invalid("mock review version changed; inspect the current draft"));
            }
            match decision {
                MockDecision::Revise(answers) => {
                    if matches!(draft.state, State::UnknownOutcome | State::SubmittedConfirmed) {
                        return Err(invalid("a submission attempt already exists"));
                    }
                    record.application = prepare(
                        &tx, &record.profile_id, &draft.snapshot_id, answers, now_ms,
                    )?;
                }
                MockDecision::Approve(digest) => record.application.approve(digest, now_ms)?,
                MockDecision::Submit { lose_receipt } => record.application.submit(lose_receipt, now_ms)?,
                MockDecision::Reconcile => record.application.reconcile()?,
            }
            record.application.draft.version = version + 1;
            record.application.draft.updated_at_ms = now_ms;
            tx.execute(
                "UPDATE memory_records SET statement = ?1
                 WHERE record_id = ?2 AND scope = ?3 AND source_ref = ?4",
                params![encode(&record)?, id, SCOPE, KIND],
            ).map_err(storage)?;
            tx.commit().map_err(storage)?;
            Ok(observed(record))
        }

        pub(crate) fn mock_review_items(&self, now_ms: i64) -> Result<Vec<ReviewQueueItem>, ContractError> {
            let mut stmt = self.conn.prepare(
                "SELECT statement FROM memory_records WHERE scope = ?1 AND source_ref = ?2
                 ORDER BY record_id",
            ).map_err(storage)?;
            let rows = stmt.query_map(params![SCOPE, KIND], |row| row.get::<_, String>(0))
                .map_err(storage)?;
            let mut items = Vec::new();
            for row in rows {
                let record: Record = decode(&row.map_err(storage)?)?;
                let awaiting_approval = record.application.awaiting_approval(now_ms);
                let draft = record.application.draft;
                let (category, summary, valid_choices) = match draft.state {
                    State::NeedsAnswers => (
                        ReviewCategory::MockAts,
                        draft.steps.iter().flat_map(|s| s.issues.values().cloned())
                            .collect::<Vec<_>>().join("; "),
                        vec!["inspect_missing_fields".to_string()],
                    ),
                    _ if awaiting_approval => (
                        ReviewCategory::MockAts,
                        format!("Preview ready for owner approval (sha256={})", draft.preview_sha256),
                        vec!["approve_mock_preview".to_string()],
                    ),
                    State::UnknownOutcome => (
                        ReviewCategory::UncertainOutcome,
                        "Simulated receipt missing. Reconcile from the local owner CLI or dashboard.".into(),
                        vec!["reconcile_mock_receipt".to_string()],
                    ),
                    _ => continue,
                };
                let summary = format!("{summary} Inspect with cogctl career-mock inspect {}.", draft.id);
                items.push(ReviewQueueItem {
                    review_id: draft.id,
                    category,
                    version: draft.version,
                    triggering_goal_id: None,
                    source_ref: draft.snapshot_id,
                    summary,
                    observed_at_ms: draft.updated_at_ms,
                    destination: Some(format!("Local {} fixture / {}", draft.platform, draft.job_id)),
                    valid_choices,
                    action_digest_sha256: None,
                });
            }
            Ok(items)
        }
    }

    fn prepare(
        tx: &Transaction<'_>,
        profile_id: &str,
        snapshot_id: &str,
        answers: &BTreeMap<String, String>,
        now_ms: i64,
    ) -> Result<MockApplication, ContractError> {
        let linked: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM memory_derivations
             WHERE parent_record_id = ?1 AND derived_kind = 'memory_record' AND derived_ref = ?2)",
            params![profile_id, snapshot_id], |r| r.get(0),
        ).map_err(storage)?;
        if !linked {
            return Err(invalid("snapshot does not derive from the selected profile"));
        }
        let profile = decode(&get(tx, profile_id, "candidate_profile")?
            .ok_or_else(|| missing(profile_id))?)?;
        let snapshot = decode(&get(tx, snapshot_id, "application_snapshot")?
            .ok_or_else(|| missing(snapshot_id))?)?;
        MockApplication::prepare(&snapshot, &profile, answers, now_ms)
    }

    fn check_pause(tx: &Transaction<'_>) -> Result<(), ContractError> {
        let paused = tx.query_row(
            "SELECT COALESCE(pause_reason, 'operator_requested_pause') FROM system_control
             WHERE singleton_id = 1 AND global_pause <> 0",
            [], |r| r.get::<_, String>(0),
        ).optional().map_err(storage)?;
        match paused {
            Some(reason) => Err(ContractError::GlobalPauseActive { reason }),
            None => Ok(()),
        }
    }

    fn observed(record: Record) -> (Draft, Option<Receipt>) {
        let receipt = record.application.receipt().cloned();
        (record.application.draft, receipt)
    }

    fn load(conn: &rusqlite::Connection, id: &str) -> Result<Option<Record>, ContractError> {
        get(conn, id, KIND)?.as_deref().map(decode).transpose()
    }

    fn get(conn: &rusqlite::Connection, id: &str, kind: &str) -> Result<Option<String>, ContractError> {
        conn.query_row(
            "SELECT statement FROM memory_records WHERE record_id = ?1 AND scope = ?2 AND source_ref = ?3",
            params![id, SCOPE, kind], |r| r.get(0),
        ).optional().map_err(storage)
    }

    fn encode(value: &Record) -> Result<String, ContractError> {
        serde_json::to_string(value).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    fn decode<T: DeserializeOwned>(value: &str) -> Result<T, ContractError> {
        serde_json::from_str(value).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    fn invalid(reason: &str) -> ContractError {
        ContractError::InvalidState(reason.into())
    }

    fn missing(id: &str) -> ContractError {
        ContractError::NotFound(format!("career record {id}"))
    }
}

pub use mock::MockDecision;
