//! Batch B1 Integration Tests:
//! 1. Active learned prompt + learned skill (`evolution_e3`) + active ASDA skill sync
//!    over authenticated `GET /v1/worker/capabilities` with exact SHA-256 digests.
//! 2. Ordinary `WorkerRuntime::process_next_task` dispatch for ASDA offline skills
//!    (`asda:table_to_xlsx\n...`) with `NoLlmInferenceBackend` (`0` LLM calls), plus
//!    durable suspension when no active skill exists.
//! 3. Ordinary `WorkerRuntime::process_next_task` dispatch for deterministic GOAP/symbolic
//!    plans (`goap:backup_and_verify`) with `NoLlmInferenceBackend` (`0` LLM calls).

mod common;
use cognitive_api::workspace_api::WorkerCapabilitiesResponse;
use cognitive_api::{build_authenticated_router, ApiServerState, ExtendedWorkspaceHost};
use cognitive_cognition::skill_acquisition::{
    CandidateAssessment, SkillAcquisitionRegistry, SkillLifecycleState, UntrustedContentScan,
};
use cognitive_contracts::sha256_hex;
use cognitive_controller::ControllerService;
use cognitive_inference::NoLlmInferenceBackend;
use cognitive_memory::evolution_e3::{CandidateEvalInput, CandidateInput};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tokio::net::TcpListener;

const TEST_BEARER_TOKEN: &str = "batch-b1-runtime-dispatch-sync-secret-32b";

fn make_table_to_xlsx_candidate(payload: &[u8]) -> CandidateAssessment {
    CandidateAssessment {
        candidate_id: "cand-table-to-xlsx-b1".to_string(),
        capability_name: "table_to_xlsx_extractor".to_string(),
        version: "1.0.0".to_string(),
        origin: "declarative_rust_skill".to_string(),
        source_url: "https://docs.rs/cognitive-skill/table_to_xlsx/1.0.0".to_string(),
        requires_llm_at_runtime: false,
        arm64_compatible: true,
        x86_64_compatible: true,
        license: "Apache-2.0".to_string(),
        declared_permissions: vec!["fs.sandbox.write".to_string()],
        untrusted_scan: UntrustedContentScan::default(),
        independent_eval_passed: false,
        artifact_digest_sha256: sha256_hex(payload),
        artifact_content_json: None,
        state: SkillLifecycleState::Researched,
        rejection_reason: None,
    }
}

fn build_active_asda_registry(payload: &[u8]) -> SkillAcquisitionRegistry {
    let expected_digest = sha256_hex(payload);
    let mut registry = SkillAcquisitionRegistry::new();
    let cand_id = registry
        .quarantine_candidate(make_table_to_xlsx_candidate(payload))
        .expect("quarantine candidate");
    registry
        .record_independent_verification(
            &cand_id,
            true,
            "DEF-004 held-out XLSX verification passed",
        )
        .expect("verify candidate");
    registry
        .authorize_and_activate(&cand_id, &expected_digest, false)
        .expect("activate candidate");
    registry
}

#[tokio::test]
async fn test1_worker_capabilities_returns_active_prompts_skills_and_asda_with_exact_digests() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("controller_b1_caps.sqlite3");
    let sandbox_root = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("create sandbox");

    let now_ms = 1_772_000_000_000_i64;
    let policy = PolicyConfig::strict_local_slice(sandbox_root, false);
    let mut controller = ControllerService::open(&db_path, policy).expect("open controller");

    // Unpause evolution so owner-approved promotions can activate.
    controller
        .set_evolution_pause(false, Some("batch_b1_test_enable"), now_ms)
        .expect("unpause evolution");

    // 1. Register, evaluate, and promote a learned prompt candidate (`evolution_e3`).
    let prompt_json = serde_json::json!({
        "system_prompt": "Classify workstation notes strictly into project, reminder, or other."
    })
    .to_string();
    let prompt_cand = controller
        .register_evolution_candidate(
            &CandidateInput {
                parent_digest: "baseline-prompt-v0".to_string(),
                kind: "prompt".to_string(),
                scope: "default".to_string(),
                name: "note_classifier_prompt".to_string(),
                version: 1,
                content_json: prompt_json.clone(),
                allowed_tools: vec!["classify_note".to_string()],
            },
            now_ms + 10,
        )
        .expect("register prompt candidate");
    let prompt_eval = controller
        .evaluate_evolution_candidate(
            &prompt_cand.candidate_id,
            &CandidateEvalInput {
                baseline_digest_sha256: "baseline-prompt-v0".to_string(),
                suite_version: "suite-v1".to_string(),
                dev_passed: 10,
                dev_total: 10,
                held_out_passed: 10,
                held_out_total: 10,
                min_pass_rate_pct: 90,
            },
            now_ms + 20,
        )
        .expect("evaluate prompt candidate");
    assert_eq!(prompt_eval.verdict, "pass");
    controller
        .promote_evolution_candidate(
            &prompt_cand.candidate_id,
            &prompt_cand.artifact_digest_sha256,
            &prompt_eval.eval_id,
            now_ms + 60_000,
            "owner",
            now_ms + 30,
        )
        .expect("promote prompt candidate");

    // 2. Register, evaluate, and promote a learned deterministic skill (`evolution_e3`).
    let skill_json = serde_json::json!({
        "match_keyword": "quarterly_okr",
        "output_category": "project",
        "max_loop_iterations": 1
    })
    .to_string();
    let skill_cand = controller
        .register_evolution_candidate(
            &CandidateInput {
                parent_digest: "baseline-skill-v0".to_string(),
                kind: "skill".to_string(),
                scope: "default".to_string(),
                name: "okr_note_skill".to_string(),
                version: 1,
                content_json: skill_json.clone(),
                allowed_tools: vec!["classify_note".to_string()],
            },
            now_ms + 40,
        )
        .expect("register skill candidate");
    let skill_eval = controller
        .evaluate_evolution_candidate(
            &skill_cand.candidate_id,
            &CandidateEvalInput {
                baseline_digest_sha256: "baseline-skill-v0".to_string(),
                suite_version: "suite-v1".to_string(),
                dev_passed: 10,
                dev_total: 10,
                held_out_passed: 10,
                held_out_total: 10,
                min_pass_rate_pct: 90,
            },
            now_ms + 50,
        )
        .expect("evaluate skill candidate");
    assert_eq!(skill_eval.verdict, "pass");
    controller
        .promote_evolution_candidate(
            &skill_cand.candidate_id,
            &skill_cand.artifact_digest_sha256,
            &skill_eval.eval_id,
            now_ms + 60_000,
            "owner",
            now_ms + 60,
        )
        .expect("promote skill candidate");

    // 3. Persist an active ASDA skill on the controller store.
    let asda_payload = b"deterministic-table-to-xlsx-b1-payload";
    let asda_digest = sha256_hex(asda_payload);
    let asda_reg = build_active_asda_registry(asda_payload);
    controller
        .store()
        .save_asda_registry(&asda_reg, now_ms + 70)
        .expect("persist active asda registry");

    // 4. Serve authenticated router and query GET /v1/worker/capabilities.
    let state = ApiServerState::new(controller, TEST_BEARER_TOKEN.to_string());
    let app = build_authenticated_router(state);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let caps: WorkerCapabilitiesResponse = reqwest::Client::new()
        .get(format!("http://{addr}/v1/worker/capabilities"))
        .bearer_auth(TEST_BEARER_TOKEN)
        .send()
        .await
        .expect("GET /v1/worker/capabilities")
        .json()
        .await
        .expect("decode WorkerCapabilitiesResponse");

    // Verify active_prompts
    assert_eq!(caps.active_prompts.len(), 1);
    assert_eq!(caps.active_prompts[0].scope, "default");
    assert_eq!(caps.active_prompts[0].name, "note_classifier_prompt");
    assert_eq!(caps.active_prompts[0].version, 1);
    assert_eq!(
        caps.active_prompts[0].digest_sha256,
        sha256_hex(prompt_json.as_bytes())
    );
    assert_eq!(
        caps.active_prompts[0].prompt_body,
        "Classify workstation notes strictly into project, reminder, or other."
    );

    // Verify active_skills
    assert_eq!(caps.active_skills.len(), 1);
    assert_eq!(caps.active_skills[0].scope, "default");
    assert_eq!(caps.active_skills[0].name, "okr_note_skill");
    assert_eq!(caps.active_skills[0].version, 1);
    assert_eq!(
        caps.active_skills[0].digest_sha256,
        sha256_hex(skill_json.as_bytes())
    );
    assert_eq!(caps.active_skills[0].skill_body_json, skill_json);

    // Verify active_asda_skills
    assert_eq!(caps.active_asda_skills.len(), 1);
    assert_eq!(
        caps.active_asda_skills[0].capability_name,
        "table_to_xlsx_extractor"
    );
    assert_eq!(caps.active_asda_skills[0].artifact_digest_sha256, asda_digest);

    server_handle.abort();
}

#[test]
fn test2_ordinary_process_next_task_dispatches_asda_offline_and_detects_gap_when_missing() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("controller_b1_asda.sqlite3");
    let sandbox_root = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("create sandbox");

    let now_ms = 1_772_100_000_000_i64;
    let policy = PolicyConfig::strict_local_slice(sandbox_root.clone(), false);
    let mut controller = ControllerService::open(&db_path, policy).expect("open controller");

    // H-01: No-LLM workers register before claiming; the gated claim refuses unregistered workers.
    common::register_test_no_llm_worker(&mut controller, "worker-b1-asda", now_ms);
    common::register_test_no_llm_worker(&mut controller, "worker-b1-no-asda", now_ms);

    let input_path = tmp.path().join("table_task.txt");
    std::fs::write(
        &input_path,
        "asda:table_to_xlsx\n| Col | Val |\n|---|---|\n| a | 1 |",
    )
    .expect("write asda task input");

    // 1. With active ASDA registry synced onto WorkerRuntime + NoLlmInferenceBackend -> completes with 0 LLM calls.
    controller
        .submit_note_goal("req-asda-ok-1", "owner", "notes.local", &input_path, now_ms)
        .expect("submit asda task 1");

    let synced_registry = build_active_asda_registry(b"deterministic-table-to-xlsx-b1-payload");
    let no_llm = NoLlmInferenceBackend;
    let worker_with_asda = WorkerRuntime::new(
        WorkerConfig::new("worker-b1-asda", sandbox_root.clone()),
        &no_llm,
    )
    .with_asda_registry(synced_registry);

    let summary = worker_with_asda
        .process_next_task(&mut controller, now_ms + 100)
        .expect("process asda task with active skill")
        .expect("task summary");

    assert_eq!(summary.goal_status, "completed");
    let backend_id = summary.backend_id.as_deref().unwrap_or("");
    assert!(
        backend_id.starts_with("asda_skill:table_to_xlsx_extractor:"),
        "expected backend_id starting with asda_skill:table_to_xlsx_extractor:, got '{backend_id}'"
    );

    // 2. Same task WITHOUT an active ASDA skill -> triggers detect_capability_gap fail-closed error.
    controller
        .submit_note_goal(
            "req-asda-gap-2",
            "owner",
            "notes.local",
            &input_path,
            now_ms + 500,
        )
        .expect("submit asda task 2");

    let worker_without_asda = WorkerRuntime::new(
        WorkerConfig::new("worker-b1-no-asda", sandbox_root),
        &no_llm,
    )
    .with_asda_registry(SkillAcquisitionRegistry::default());

    let suspended = worker_without_asda
        .process_next_task(&mut controller, now_ms + 600)
        .expect("publish a durable acquisition request")
        .expect("suspended task summary");
    assert_eq!(suspended.goal_status, "suspended");
    drop(controller);
    let mut reopened = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(tmp.path().join("sandbox"), false),
    ).unwrap();
    assert_eq!(reopened.query_goal(&suspended.goal_id).unwrap().goal_status, "suspended");
    let gaps = reopened.store().list_capability_gaps_durable(Some("notes.local")).unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].originating_task_id, suspended.task_id);
    common::register_test_worker(&mut reopened, "other-worker", now_ms);
    assert!(reopened.claim_next_task("other-worker", 5_000, now_ms + 15_000).unwrap().is_none());
    use cognitive_memory::asda_store::TableAcquisitionDecision;
    let key = &gaps[0].gap_id;
    let resume_at = now_ms + 16_000;
    let digest = sha256_hex(cognitive_contracts::TABLE_SKILL_RECIPE.as_bytes());
    reopened.store_mut().resolve_table_acquisition(key,
        TableAcquisitionDecision::PrepareVerifiedBuiltin, resume_at).unwrap();
    reopened.store_mut().resolve_table_acquisition(key,
        TableAcquisitionDecision::Approve(&digest), resume_at + 1).unwrap();
    let registry = reopened.store().load_asda_registry().unwrap();
    let stale_worker = WorkerRuntime::new(
        WorkerConfig::new("stale-capability-cache", tmp.path().join("sandbox")), &no_llm,
    ).with_asda_registry(registry);
    // H-01: the stale-cache worker registers (No-LLM) before claiming.
    common::register_test_no_llm_worker(&mut reopened, "stale-capability-cache", resume_at);
    let denied = stale_worker.process_next_task_with_pre_dispatch_hook(
        &mut reopened, resume_at + 2, |controller, _, _| {
            let (revision, mut registry) = controller.store().load_asda_registry_with_revision().unwrap();
            registry.revoke_skill(cognitive_contracts::TABLE_SKILL_NAME, "revoke before dispatch").unwrap();
            controller.store().save_asda_registry_cas(revision, &registry, resume_at + 6).unwrap();
        },
    );
    assert!(matches!(denied, Err(cognitive_contracts::ContractError::ApprovalInvalid { .. })));
    assert!(reopened.query_goal(&suspended.goal_id).unwrap().result_artifact_ref.is_none());


}

#[test]
fn test3_ordinary_process_next_task_dispatches_goap_backup_and_verify_with_zero_llm_calls() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("controller_b1_goap.sqlite3");
    let sandbox_root = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("create sandbox");

    let now_ms = 1_772_200_000_000_i64;
    let policy = PolicyConfig::strict_local_slice(sandbox_root.clone(), false);
    let mut controller = ControllerService::open(&db_path, policy).expect("open controller");

    // H-01: No-LLM worker registers before claiming.
    common::register_test_no_llm_worker(&mut controller, "worker-b1-goap", now_ms);

    let input_path = tmp.path().join("goap_task.txt");
    std::fs::write(&input_path, "goap:backup_and_verify").expect("write goap task input");

    controller
        .submit_note_goal("req-goap-1", "owner", "notes.local", &input_path, now_ms)
        .expect("submit goap task");

    let no_llm = NoLlmInferenceBackend;
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-b1-goap", sandbox_root),
        &no_llm,
    );

    let summary = worker
        .process_next_task(&mut controller, now_ms + 100)
        .expect("process goap task")
        .expect("task summary");

    assert_eq!(summary.goal_status, "completed");
    let backend_id = summary.backend_id.as_deref().unwrap_or("");
    assert!(
        backend_id.starts_with("goap_plan:"),
        "expected backend_id starting with goap_plan:, got '{backend_id}'"
    );
}

#[test]
fn acquisition_rejects_expired_revoked_and_paused_attempts_without_creating_a_gap() {
    use cognitive_contracts::ControllerEndpoint;

    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "asda:table_to_xlsx\nItem,Count\nBook,2").unwrap();
    let mut controller = ControllerService::open(
        &dir.path().join("controller.db"),
        PolicyConfig::strict_local_slice(dir.path().join("artifacts"), false),
    ).unwrap();
    controller.submit_note_goal("table-gap", "owner", "notes.local", &path, 100).unwrap();
    let report = |controller: &mut ControllerService, lease: &cognitive_contracts::LeasedTask, at|
        controller.defer_table_skill(&lease.task_id, &lease.attempt_id, lease.lease_generation, at);
    // H-01: workers register before claiming.
    common::register_test_worker(&mut controller, "expired", 100);
    common::register_test_worker(&mut controller, "revoked", 100);
    let expired = controller.claim_next_task("expired", 10, 101).unwrap().unwrap();
    assert!(report(&mut controller, &expired, expired.deadline_ms + 1).is_err());
    let live_at = expired.deadline_ms + 2;
    let live = controller.claim_next_task("revoked", 60_000, live_at).unwrap().unwrap();
    controller.set_global_pause(true, Some("test"), live_at + 1).unwrap();
    assert!(report(&mut controller, &live, live_at + 2).is_err());
    controller.set_global_pause(false, None, live_at + 3).unwrap();
    controller.store_mut().revoke_worker("revoked", "test", live_at + 4).unwrap();
    assert!(report(&mut controller, &live, live_at + 5).is_err());
    assert!(controller.store().list_capability_gaps_durable(None).unwrap().is_empty());
}
