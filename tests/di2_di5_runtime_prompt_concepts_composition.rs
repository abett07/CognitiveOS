//! Executable DI2 + DI5 Integration Suite:
//! - Active owner-promoted prompt (`ActiveLearnedPrompt`) consumed by `WorkerRuntime::process_next_task`
//!   and stamped with exact version + digest into `GoalSummary.backend_id` (`DI-T05`).
//! - Concept persistence in SQLite `wm_observations` starting as `hypothesis`, requiring
//!   independent eval pass to promote, and cascading on source deletion (`DI2`, `DI-T07`, `DI-T17`).
//! - Real durable 2-step sandboxed composed execution (`execute_durable_composed_note_pipeline`)
//!   with real FS I/O, durable controller leases, and idempotent restart recovery (`DI5`, `DI-T13/T14`).

mod common;

use cognitive_cognition::{extract_concept_from_experiences, ExperiencePatternInput};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_controller::ControllerService;
use cognitive_inference::InferenceBackend;
use cognitive_memory::evolution_e3::CandidateInput;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{ActiveLearnedPrompt, WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

struct StubBackend;
impl InferenceBackend for StubBackend {
    fn backend_id(&self) -> &str {
        "llama_http:ternary-bonsai-2-4b"
    }
    fn is_test_fake(&self) -> bool {
        true
    }
    fn health_check(&self) -> Result<(), ContractError> {
        Ok(())
    }
    fn complete_structured_note(
        &self,
        _note_text: &str,
        _repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        Ok(r#"{"category":"project"}"#.into())
    }
}

#[test]
fn di2_di5_runtime_active_prompt_concept_persistence_and_durable_composition() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("di2_di5.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).unwrap();

    // 1. Register & parse an owner-approved active prompt candidate.
    let active_prompt: ActiveLearnedPrompt;
    {
        let mut store = DurableStore::open(&db_path).unwrap();
        let prompt_json = serde_json::json!({
            "origin": "model_generated_4b",
            "system_prompt": "Classify into project, reminder, other, or abstain."
        })
        .to_string();
        let cand = store
            .register_evolution_candidate(
                &CandidateInput {
                    parent_digest: sha256_hex(b"terse-baseline"),
                    kind: "prompt".into(),
                    scope: "notes.local".into(),
                    name: "model_gen_classifier".into(),
                    version: 1,
                    content_json: prompt_json.clone(),
                    allowed_tools: vec![],
                },
                1_000,
            )
            .unwrap();
        active_prompt = ActiveLearnedPrompt::from_candidate_json(
            &cand.name,
            cand.version,
            &cand.artifact_digest_sha256,
            &prompt_json,
        )
        .unwrap();

        // 2. DI2 Concept persistence: stays `hypothesis`, denies unverified promotion,
        //    promotes on independent pass, and cascades on source deletion.
        let concept = extract_concept_from_experiences(
            "notes.local",
            &[
                ExperiencePatternInput {
                    episode_id: "ep-a".into(),
                    scope: "notes.local".into(),
                    task_category: "note_pipeline".into(),
                    step_sequence: vec!["normalize".into(), "classify".into()],
                    prerequisites: vec!["utf8_valid".into()],
                    verified_success: true,
                },
                ExperiencePatternInput {
                    episode_id: "ep-b".into(),
                    scope: "notes.local".into(),
                    task_category: "note_pipeline".into(),
                    step_sequence: vec!["normalize".into(), "classify".into()],
                    prerequisites: vec!["utf8_valid".into()],
                    verified_success: true,
                },
            ],
        )
        .expect("concept");
        let obs = store
            .persist_discovered_concept(
                "notes.local",
                &concept.concept_id,
                &serde_json::to_string(&concept).unwrap(),
                "source:ep-a",
                1_100,
            )
            .unwrap();
        assert_eq!(obs.evidence_state, "hypothesis");
        assert!(store.promote_validated_concept(&obs.obs_id, false).is_err());
        assert!(store.promote_validated_concept(&obs.obs_id, true).unwrap());

        // Source deletion invalidates persisted concept (DI-T17).
        let (deleted_obs, _) = store
            .invalidate_world_records_by_source("source:ep-a", 1_200)
            .unwrap();
        assert_eq!(deleted_obs, 1);
    }

    // 3. DI5 Durable 2-step composed pipeline + active prompt provenance + idempotent retry.
    let raw_note = notes_dir.join("messy.txt");
    std::fs::write(&raw_note, "   Refactor   the\n\tSQLite   checkpoint   worker  ").unwrap();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    // H-01: the gated lease claim requires a registered worker; the composed
    // pipeline claims as "w-di5", so register it first (24h TTL covers the
    // test logical clock at now_ms 2_000).
    common::register_test_worker(&mut ctl, "w-di5", 2_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("w-di5", sandbox_root), &StubBackend)
        .with_active_prompt(Some(active_prompt.clone()));

    let run1 = worker
        .execute_durable_composed_note_pipeline(
            &mut ctl,
            "req-composed-1",
            "owner",
            "notes.local",
            &raw_note,
            2_000,
        )
        .unwrap();
    assert!(!run1.replayed_idempotently);
    assert_eq!(run1.goal_summary.goal_status, "completed");
    assert!(
        run1.goal_summary
            .backend_id
            .as_deref()
            .unwrap_or("")
            .contains(&active_prompt.trace_tag()),
        "expected active prompt trace tag in GoalSummary.backend_id, got {:?}",
        run1.goal_summary.backend_id
    );
    assert!(std::path::Path::new(&run1.normalized_input_path).exists());

    // Replay same request_id after simulated restart -> idempotent, zero duplicate effects!
    let run2 = worker
        .execute_durable_composed_note_pipeline(
            &mut ctl,
            "req-composed-1",
            "owner",
            "notes.local",
            &raw_note,
            2_100,
        )
        .unwrap();
    assert!(run2.replayed_idempotently);
    assert_eq!(run2.goal_summary.goal_id, run1.goal_summary.goal_id);
    assert_eq!(
        run2.goal_summary.result_digest_sha256,
        run1.goal_summary.result_digest_sha256
    );
}
