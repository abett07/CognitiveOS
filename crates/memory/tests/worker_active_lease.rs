//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]

use std::collections::BTreeSet;
use std::path::PathBuf;

use cognitive_cognition::GoalBudget;
use cognitive_contracts::{
    sha256_hex, ActionType, ContractError, IssuedApproval, NoteCategory, ProposedAction,
    SubmitGoalRequest, TaskStatus, ThreadReplyCompletion, VerifiedEffectEvidence, WriteArtifactArgs,
    ACTION_SCHEMA_VERSION,
};
use cognitive_memory::DurableStore;
use rusqlite::{params, Connection, OpenFlags};

const DEADLINE: i64 = 2_000;

struct Fixture {
    _temp: tempfile::TempDir,
    path: PathBuf,
    proposal: ProposedAction,
    approval: IssuedApproval,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let path = temp.path().join("active-lease.db");
        let mut store = DurableStore::open(&path).unwrap();
        store
            .submit_goal(
                &SubmitGoalRequest {
                    request_id: "active-lease".into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: "note:active-lease".into(),
                    input_bytes: b"Project notes".to_vec(),
                    priority: 50,
                },
                1_000,
            )
            .unwrap();
        let lease = store
            .claim_next_task("worker", DEADLINE - 1_100, 1_100)
            .unwrap()
            .unwrap();
        let proposal = ProposedAction {
            task_id: lease.task_id.clone(),
            attempt_id: lease.attempt_id,
            lease_generation: lease.lease_generation,
            scope: lease.scope,
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: lease.goal_id,
                task_id: lease.task_id,
                source_ref: lease.input_ref,
                source_sha256: lease.input_sha256,
                category: NoteCategory::Project,
                backend_id: "test_fake:lease_fixture".into(),
                is_test_fake: true,
            },
            target_path: temp.path().join("classification.json").display().to_string(),
        };
        let approval = store.record_issued_approval(&proposal, 10_000, 1_200).unwrap();
        store
            .set_goal_budget(&proposal.args.goal_id, &GoalBudget::default_note_budget(), 1_200)
            .unwrap();
        Self { _temp: temp, path, proposal, approval }
    }

    fn snapshot(&self) -> String {
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        db.query_row(
            "SELECT json_array(
                t.status, t.status_reason, t.version, t.lease_generation, t.lease_deadline_ms,
                t.active_attempt_id, t.last_checkpoint, t.updated_at_ms, t.result_category,
                t.result_artifact_ref, t.result_digest_sha256, t.backend_id,
                g.status, g.updated_at_ms,
                a.deadline_ms, a.heartbeat_at_ms, a.last_checkpoint, a.outcome,
                approval.consumed_effects, e.approval_id, e.state, e.artifact_ref,
                e.artifact_sha256, e.observation_note, e.updated_at_ms,
                (SELECT COUNT(*) FROM task_history),
                (SELECT COUNT(*) FROM approvals),
                (SELECT COUNT(*) FROM effects),
                (SELECT COUNT(*) FROM memory_records),
                (SELECT COUNT(*) FROM workspace_artifacts),
                (SELECT json_array(steps_used, prompt_tokens_used, completion_tokens_used,
                                   wall_ms_used, exhausted_reason, updated_at_ms)
                 FROM goal_budgets WHERE goal_id = t.goal_id))
             FROM tasks t JOIN goals g USING (goal_id)
             JOIN task_attempts a USING (task_id)
             JOIN effects e USING (task_id)
             JOIN approvals approval ON approval.approval_id = e.approval_id
             WHERE t.task_id = ?1",
            [&self.proposal.task_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn evidence(&self, approval: &IssuedApproval) -> VerifiedEffectEvidence {
        VerifiedEffectEvidence {
            approval_id: approval.approval_id.clone(),
            effect_key: approval.effect_key.clone(),
            action_digest_sha256: approval.action_digest_sha256.clone(),
            artifact_path: approval.target_ref.clone(),
            artifact_sha256: sha256_hex(b"verified classification fixture"),
            category: NoteCategory::Project,
            backend_id: self.proposal.args.backend_id.clone(),
            adopted_from_prior_attempt: false,
            verifier_version: "fixture-v1".into(),
        }
    }

    fn assert_worker_mutations_denied(&self, now_ms: i64, expected: ContractError) {
        let before = self.snapshot();
        let mut store = DurableStore::open(&self.path).unwrap();
        let task = &self.proposal.task_id;
        let generation = self.proposal.lease_generation;
        let evidence = self.evidence(&self.approval);

        assert_eq!(
            store.record_goal_budget_consumption(task, generation, 100, 10, 10, 10, now_ms)
                .unwrap_err(),
            expected
        );
        assert_eq!(
            store.heartbeat(task, &self.proposal.attempt_id, generation, "late", 100, now_ms)
                .unwrap_err(),
            expected
        );
        assert_eq!(
            store.record_issued_approval(&self.proposal, 10_000, now_ms).unwrap_err(),
            expected
        );
        let expected_dispatch = match &expected {
            ContractError::InvalidState(reason) => ContractError::ApprovalInvalid {
                approval_id: self.approval.approval_id.clone(),
                reason: reason.clone(),
            },
            other => other.clone(),
        };
        assert_eq!(
            store.revalidate_and_consume_approval(
                task,
                generation,
                &self.approval.approval_id,
                &self.approval.action_digest_sha256,
                &allowed_actions(),
                now_ms,
            )
            .unwrap_err(),
            expected_dispatch
        );
        assert_eq!(
            store.transition_task_terminal_or_blocked(
                task, generation, TaskStatus::UnknownOutcome, "late report",
                Some(&evidence.effect_key), now_ms,
            )
            .unwrap_err(),
            expected
        );
        assert_eq!(
            store.complete_task_verified(task, generation, &evidence, now_ms).unwrap_err(),
            expected
        );

        drop(store);
        assert_eq!(self.snapshot(), before);
    }

    fn inactive_status(&self, status: &str) -> ContractError {
        ContractError::InvalidState(format!(
            "task '{}' has no active lease in status '{status}'",
            self.proposal.task_id
        ))
    }
}

fn allowed_actions() -> BTreeSet<String> {
    BTreeSet::from([ActionType::WriteClassificationArtifact.as_str().to_owned()])
}

#[test]
fn cancellation_survives_late_worker_mutations_after_reopen() {
    let fixture = Fixture::new();
    let mut store = DurableStore::open(&fixture.path).unwrap();
    let outcome = store.cancel_task(&fixture.proposal.task_id, "owner cancelled", 1_300).unwrap();
    assert_eq!(outcome.task_status, TaskStatus::Cancelled);
    drop(store);
    fixture.assert_worker_mutations_denied(1_400, fixture.inactive_status("cancelled"));
}

#[test]
fn terminal_and_other_inactive_states_do_not_gain_authority_from_a_live_deadline() {
    for status in ["queued", "retry_wait", "blocked", "failed", "unknown_outcome"] {
        let fixture = Fixture::new();
        let db = Connection::open(&fixture.path).unwrap();
        db.execute(
            "UPDATE tasks SET status = ?1 WHERE task_id = ?2",
            params![status, fixture.proposal.task_id],
        )
        .unwrap();
        drop(db);
        fixture.assert_worker_mutations_denied(1_400, fixture.inactive_status(status));
    }
}

#[test]
fn executing_without_a_deadline_cannot_mutate() {
    let fixture = Fixture::new();
    let db = Connection::open(&fixture.path).unwrap();
    db.execute("UPDATE tasks SET lease_deadline_ms = NULL", []).unwrap();
    drop(db);
    fixture.assert_worker_mutations_denied(
        1_400,
        ContractError::InvalidState(format!("task '{}' has no lease deadline", fixture.proposal.task_id)),
    );
}

#[test]
fn one_millisecond_past_deadline_cannot_mutate() {
    let fixture = Fixture::new();
    fixture.assert_worker_mutations_denied(
        DEADLINE + 1,
        ContractError::LeaseExpired { deadline_ms: DEADLINE, now_ms: DEADLINE + 1 },
    );
}

#[test]
fn matching_nonpositive_generations_cannot_mutate() {
    for generation in [0, -1] {
        let mut fixture = Fixture::new();
        let db = Connection::open(&fixture.path).unwrap();
        db.execute("UPDATE tasks SET lease_generation = ?1", [generation]).unwrap();
        db.execute("UPDATE task_attempts SET lease_generation = ?1", [generation]).unwrap();
        drop(db);
        fixture.proposal.lease_generation = generation;
        fixture.assert_worker_mutations_denied(1_400, ContractError::StaleLeaseGeneration { got: generation });
    }
}

#[test]
fn live_approval_wait_accepts_heartbeat_and_issuance_at_the_deadline() {
    let fixture = Fixture::new();
    let mut store = DurableStore::open(&fixture.path).unwrap();
    let proposal = &fixture.proposal;
    store.create_pending_review_approval(proposal, 10_000, 1_300).unwrap();
    let before = fixture.snapshot();
    assert!(matches!(
        store.revalidate_and_consume_approval(
            &proposal.task_id, proposal.lease_generation, &fixture.approval.approval_id,
            &fixture.approval.action_digest_sha256, &allowed_actions(), DEADLINE,
        ),
        Err(ContractError::InvalidState(_))
    ));
    assert_eq!(fixture.snapshot(), before);
    let usage = store
        .record_goal_budget_consumption(&proposal.task_id, proposal.lease_generation, 1, 0, 0, 0, DEADLINE)
        .unwrap()
        .unwrap();
    assert_eq!(usage.steps_used, 1);
    assert_eq!(
        store.heartbeat(
            &proposal.task_id, &proposal.attempt_id, proposal.lease_generation,
            "at deadline", 100, DEADLINE,
        ).unwrap(),
        DEADLINE + 100
    );
    let approval = store.record_issued_approval(proposal, 10_000, DEADLINE + 100).unwrap();
    store.revalidate_and_consume_approval(
        &proposal.task_id, proposal.lease_generation, &approval.approval_id,
        &approval.action_digest_sha256, &allowed_actions(), DEADLINE + 100,
    ).unwrap();
    let evidence = fixture.evidence(&approval);
    let completed = store.complete_task_verified(
        &proposal.task_id, proposal.lease_generation, &evidence, DEADLINE + 100,
    ).unwrap();
    assert_eq!(completed.task_status, TaskStatus::Completed);
    drop(store);

    let before = fixture.snapshot();
    let mut store = DurableStore::open(&fixture.path).unwrap();
    let replay = store.complete_task_verified(
        &proposal.task_id, proposal.lease_generation, &evidence, DEADLINE + 101,
    ).unwrap();
    assert_eq!(replay.result_digest_sha256, completed.result_digest_sha256);
    assert_eq!(
        store.heartbeat(
            &proposal.task_id, &proposal.attempt_id, proposal.lease_generation,
            "after completion", 100, DEADLINE + 101,
        ).unwrap_err(),
        fixture.inactive_status("completed"),
    );
    drop(store);
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn mismatched_attempt_does_not_extend_the_task_and_terminal_report_accepts_deadline() {
    let fixture = Fixture::new();
    let before = fixture.snapshot();
    let mut store = DurableStore::open(&fixture.path).unwrap();
    let task = &fixture.proposal.task_id;
    let generation = fixture.proposal.lease_generation;
    assert!(matches!(
        store.heartbeat(task, "not-the-active-attempt", generation, "invalid", 100, DEADLINE),
        Err(ContractError::InvalidState(_))
    ));
    drop(store);
    assert_eq!(fixture.snapshot(), before);

    let mut store = DurableStore::open(&fixture.path).unwrap();
    store.transition_task_terminal_or_blocked(task, generation, TaskStatus::Failed, "failed", None, DEADLINE).unwrap();
    drop(store);
    let store = DurableStore::open(&fixture.path).unwrap();
    assert_eq!(store.get_goal_summary(&fixture.proposal.args.goal_id).unwrap().task_status, TaskStatus::Failed);
}

#[test]
fn thread_completion_requires_a_deadline_and_replays_after_reopen() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("thread.db");
    let mut store = DurableStore::open(&path).unwrap();
    store.create_thread("thread", "personal", "Test thread", "model", 1_000).unwrap();
    let task = store.submit_thread_message_task("thread", "hello", "key", "ask", 1_010).unwrap();
    let lease = store.claim_next_task("worker", DEADLINE - 1_100, 1_100).unwrap().unwrap();
    let completion = ThreadReplyCompletion {
        reply_text: "Hello.".into(),
        backend_id: "test_fake:lease_fixture".into(),
        retrieval: vec![],
    };
    drop(store);

    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE tasks SET lease_deadline_ms = NULL", []).unwrap();
    let mut store = DurableStore::open(&path).unwrap();
    assert!(matches!(
        store.complete_thread_reply(&task.task_id, lease.lease_generation, &completion, DEADLINE),
        Err(ContractError::InvalidState(_))
    ));
    drop(store);
    let mut store = DurableStore::open(&path).unwrap();
    assert_eq!(store.get_thread_messages("thread").unwrap().len(), 1);
    db.execute("UPDATE tasks SET lease_deadline_ms = ?1", [DEADLINE]).unwrap();
    drop(db);
    store.complete_thread_reply(&task.task_id, lease.lease_generation, &completion, DEADLINE).unwrap();
    drop(store);

    let mut store = DurableStore::open(&path).unwrap();
    let replay = store.complete_thread_reply(&task.task_id, lease.lease_generation, &completion, DEADLINE + 1).unwrap();
    assert_eq!(replay.task_status, TaskStatus::Completed);
    assert_eq!(store.get_thread_messages("thread").unwrap().len(), 2);
}
