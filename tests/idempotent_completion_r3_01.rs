//! R3-01: lost-acknowledgement double completion (RQ-03).
//!
//! Re-POSTing an identical completion through the controller must return the
//! persisted receipt and write no duplicate memory / FTS / history /
//! experience / outbox rows; a conflicting completion must be rejected.
//! Runs against a disposable DB only — never production services.

mod common;

use cognitive_os::contracts::{
    ActionType, ContractError, NoteCategory, ProposedAction, SubmitGoalRequest,
    VerifiedEffectEvidence, WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use tempfile::TempDir;

fn goal_req(id: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: id.into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: format!("fixtures/{id}.txt"),
        input_bytes: format!("Synthetic runtime payload for {id}").into_bytes(),
        priority: 50,
    }
}

fn memory_hit_count(ctl: &ControllerService) -> usize {
    ctl.store()
        .search_memory_scoped("Classified note", &["notes.local"], false, 2_450, 10)
        .unwrap()
        .len()
}

fn episode_count(ctl: &ControllerService) -> usize {
    ctl.store().list_experience_episodes(None, 50).unwrap().len()
}

#[test]
fn controller_complete_verified_replay_is_idempotent_and_conflicts_rejected() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), true),
    )
    .expect("open ctl");

    // Opt in to evolution so the post-commit episode capture runs: the replay
    // must not duplicate the episode either (dedupe on source_event_key).
    ctl.store_mut()
        .set_evolution_pause(false, Some("owner_opt_in_r3_01"), 2_000)
        .unwrap();

    let g1 = ctl
        .submit_goal_request(&goal_req("req-r3-01-replay"), 2_100)
        .unwrap();
    // H-01: the gated lease claim requires a registered worker; register
    // worker-1 first (24h TTL covers the test logical clock).
    common::register_test_worker(&mut ctl, "worker-1", 2_200);
    let l1 = ctl.claim_next_task("worker-1", 30_000, 2_200).unwrap().unwrap();
    let art_path = sandbox.join(&l1.task_id).join("classification.json");
    std::fs::create_dir_all(art_path.parent().unwrap()).unwrap();
    std::fs::write(&art_path, r#"{"category":"project"}"#).unwrap();
    let proposal = ProposedAction {
        task_id: l1.task_id.clone(),
        attempt_id: l1.attempt_id.clone(),
        lease_generation: l1.lease_generation,
        scope: "notes.local".into(),
        action_type: ActionType::WriteClassificationArtifact,
        schema_version: ACTION_SCHEMA_VERSION,
        args: WriteArtifactArgs {
            goal_id: g1.goal_id.clone(),
            task_id: l1.task_id.clone(),
            source_ref: "fixtures/req-r3-01-replay.txt".into(),
            source_sha256: g1.input_sha256.clone(),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            is_test_fake: true,
        },
        target_path: art_path.to_string_lossy().into_owned(),
    };
    let approval = ctl.authorize_action(&proposal, 2_300).unwrap();
    let digest = proposal.action_digest_sha256().unwrap();
    ctl.revalidate_before_dispatch(
        &l1.task_id,
        l1.lease_generation,
        &approval.approval_id,
        &digest,
        2_350,
    )
    .unwrap();
    let evidence = VerifiedEffectEvidence {
        effect_key: format!("eff-{}", l1.task_id),
        approval_id: approval.approval_id.clone(),
        action_digest_sha256: digest.clone(),
        artifact_path: art_path.to_string_lossy().into_owned(),
        artifact_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .into(),
        category: NoteCategory::Project,
        backend_id: "test_fake:v1".into(),
        adopted_from_prior_attempt: false,
        verifier_version: "v1".into(),
    };

    let first = ctl
        .complete_verified(&l1.task_id, l1.lease_generation, &evidence, 2_400)
        .expect("first completion");
    assert_eq!(first.goal_status, "completed");

    assert_eq!(
        memory_hit_count(&ctl),
        1,
        "one episodic memory row after first completion"
    );
    assert_eq!(episode_count(&ctl), 1, "one experience episode after first completion");

    // (a) Identical replay through the controller: same receipt, no new rows.
    let replay = ctl
        .complete_verified(&l1.task_id, l1.lease_generation, &evidence, 2_500)
        .expect("identical replay must succeed");
    assert_eq!(replay, first, "replay must return the persisted receipt");
    assert_eq!(memory_hit_count(&ctl), 1, "replay must not duplicate memory rows");
    assert_eq!(episode_count(&ctl), 1, "replay must not duplicate experience episodes");

    // (b) Conflicting replay: different artifact digest is rejected, no new rows.
    let mut conflicting = evidence.clone();
    conflicting.artifact_sha256 =
        "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".into();
    let err = ctl
        .complete_verified(&l1.task_id, l1.lease_generation, &conflicting, 2_600)
        .expect_err("conflicting replay must be rejected");
    assert!(
        matches!(err, ContractError::InvalidState(_)),
        "unexpected error: {err}"
    );
    assert_eq!(memory_hit_count(&ctl), 1, "conflict must not duplicate memory rows");
    assert_eq!(episode_count(&ctl), 1, "conflict must not duplicate experience episodes");
    assert_eq!(
        ctl.query_goal(&g1.goal_id).unwrap(),
        first,
        "stored receipt must be unchanged by the conflict"
    );
}
