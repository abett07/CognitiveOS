//! CLOSE-01 & CLOSE-02 Integration Test:
//! Real Daemon Capability Wiring & Controller API Capability Sync (`GET /v1/worker/capabilities`).
//!
//! Verifies:
//! 1. `GET /v1/worker/capabilities` fails closed with `401 Unauthorized` without a bearer token.
//! 2. With a valid bearer token, `GET /v1/worker/capabilities` returns `200 OK` with
//!    `schema_version: 18`, `asda_registry_revision: 1`, `active_asda_skills`, and
//!    `asda_checkpoint_json` from the controller's authoritative SQLite store.
//! 3. A worker deserializes `SkillAcquisitionRegistry::from_checkpoint_json` purely from the
//!    HTTP response (zero direct SQLite access), builds `WorkerRuntime` with
//!    `.with_metacognitive_control(...)` + `.with_asda_registry(...)` + `NoLlmInferenceBackend`,
//!    and executes `table_to_xlsx_extractor:1.0.0` end-to-end with `0` LLM calls.
//! 4. `detect_capability_gap` populated from the synced active skills sees the active skill
//!    and prevents redundant research.
//! 5. Revoking the skill on the controller advances `asda_registry_revision` to `2` on
//!    `GET /v1/worker/capabilities`, and a refreshed worker immediately denies execution.
//! 6. Toggling controller `global_pause` is reflected in `global_paused: true` on
//!    `GET /v1/worker/capabilities`.

use std::collections::BTreeSet;

use cognitive_api::workspace_api::WorkerCapabilitiesResponse;
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_cognition::metacognition::{CognitiveBudget, CognitiveSelfModel};
use cognitive_cognition::skill_acquisition::{
    detect_capability_gap, CandidateAssessment, CapabilityInventory, SkillAcquisitionRegistry,
    SkillLifecycleState, UntrustedContentScan,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_controller::ControllerService;
use cognitive_inference::{InferenceBackend, NoLlmInferenceBackend};
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tokio::net::TcpListener;

const TEST_BEARER_TOKEN: &str = "close01-close02-test-bearer-secret-32b";

fn make_table_to_xlsx_candidate(payload: &[u8]) -> CandidateAssessment {
    CandidateAssessment {
        candidate_id: "cand-table-to-xlsx-v1".to_string(),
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

#[tokio::test]
async fn close01_close02_controller_capability_sync_no_llm_execution_and_revocation() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("controller_v16.sqlite3");
    let sandbox_root = tmp.path().join("worker_sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("create sandbox root");

    let now_ms = 1_771_000_000_000_i64;
    let payload = b"deterministic-table-to-xlsx-skill-v1.0.0";
    let expected_digest = sha256_hex(payload);

    // 1. Seed controller-authoritative SQLite v16 store with an active ASDA skill.
    let policy = PolicyConfig::strict_local_slice(sandbox_root.clone(), false);
    let controller = ControllerService::open(&db_path, policy).expect("open controller v16");
    {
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
        controller
            .store()
            .save_asda_registry(&registry, now_ms)
            .expect("persist active asda registry at revision 1");
    }

    // 2. Start in-process authenticated Axum router on an ephemeral loopback port.
    let state = ApiServerState::new(controller, TEST_BEARER_TOKEN.to_string());
    let app = build_authenticated_router(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral loopback port");
    let addr = listener.local_addr().expect("local addr");
    let base_url = format!("http://{addr}");

    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let http = reqwest::Client::new();
    let caps_url = format!("{base_url}/v1/worker/capabilities");

    // 3. Unauthenticated request MUST fail closed with 401 Unauthorized.
    let unauth_resp = http
        .get(&caps_url)
        .send()
        .await
        .expect("send unauthenticated capabilities request");
    assert_eq!(unauth_resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 4. Authenticated request MUST return 200 OK with v16 schema, revision 1, and checkpoint JSON.
    let auth_resp = http
        .get(&caps_url)
        .bearer_auth(TEST_BEARER_TOKEN)
        .send()
        .await
        .expect("send authenticated capabilities request");
    assert_eq!(auth_resp.status(), reqwest::StatusCode::OK);

    let caps: WorkerCapabilitiesResponse = auth_resp
        .json()
        .await
        .expect("decode WorkerCapabilitiesResponse");
    assert_eq!(caps.schema_version, 18);
    assert!(!caps.global_paused);
    assert!(caps.evolution_paused);
    assert_eq!(caps.asda_registry_revision, 1);
    assert_eq!(caps.active_asda_skills.len(), 1);
    assert_eq!(
        caps.active_asda_skills[0].capability_name,
        "table_to_xlsx_extractor"
    );
    assert_eq!(caps.active_asda_skills[0].version, "1.0.0");
    assert!(!caps.asda_checkpoint_json.is_empty());

    // 5. Worker deserializes SkillAcquisitionRegistry purely from HTTP checkpoint JSON
    //    (zero direct SQLite access!) and constructs WorkerRuntime with metacognitive control,
    //    ASDA registry, and NoLlmInferenceBackend.
    let synced_registry =
        SkillAcquisitionRegistry::from_checkpoint_json(&caps.asda_checkpoint_json)
            .expect("deserialize asda registry from controller HTTP checkpoint");
    let backend = NoLlmInferenceBackend;
    let mut self_model = CognitiveSelfModel::new(
        env!("CARGO_PKG_VERSION"),
        backend.backend_id(),
        caps.asda_registry_revision,
    );
    self_model.global_pause_active = caps.global_paused;
    for skill in &caps.active_asda_skills {
        self_model
            .authorized_tools
            .insert(skill.capability_name.clone());
    }

    let worker = WorkerRuntime::new(
        WorkerConfig::new("workstation-close01-test", sandbox_root.clone()),
        &backend,
    )
    .with_metacognitive_control(self_model, CognitiveBudget::default())
    .with_asda_registry(synced_registry);

    let mut granted_perms = BTreeSet::new();
    granted_perms.insert("fs.sandbox.write".to_string());

    let input_table = "| Metric | Q1 | Q2 |\n| --- | --- | --- |\n| Revenue | 1200 | 1450 |\n| Margin | 42 | 46 |\n";
    let outcome = worker
        .execute_acquired_offline_skill(
            "table_to_xlsx_extractor",
            "task-close01-001",
            input_table,
            &granted_perms,
        )
        .expect("execute synced ASDA skill offline in no_llm mode");
    assert_eq!(outcome.capability_name, "table_to_xlsx_extractor");
    assert_eq!(outcome.version, "1.0.0");
    assert_eq!(outcome.llm_calls, 0);
    assert!(outcome.verified_cells >= 6);
    assert!(
        outcome
            .backend_id
            .starts_with("asda_skill:table_to_xlsx_extractor:1.0.0:")
    );

    // 6. Verify detect_capability_gap sees the synced active skill and prevents redundant research.
    let mut inventory = CapabilityInventory::default();
    inventory.granted_permissions = granted_perms.clone();
    for skill in &caps.active_asda_skills {
        inventory.active_skills.insert(skill.capability_name.clone());
    }
    let gap = detect_capability_gap(
        "task-close01-002",
        "finance-scope",
        "table_to_xlsx_extractor",
        Some("fs.sandbox.write"),
        &inventory,
        caps.global_paused,
        now_ms + 1_000,
    );
    assert_eq!(
        gap.already_satisfied_by.as_deref(),
        Some("active_skills:table_to_xlsx_extractor")
    );
    assert!(!gap.eligible_for_research);

    // 7. Revoke the skill on the controller SQLite store and verify /v1/worker/capabilities
    //    advances to revision 2 so a refreshed worker immediately denies execution.
    {
        let admin_store = DurableStore::open(&db_path).expect("open controller store for revoke");
        let (rev, mut reg) = admin_store
            .load_asda_registry_with_revision()
            .expect("load registry for revoke");
        assert_eq!(rev, 1);
        reg.revoke_skill("table_to_xlsx_extractor", "owner_security_revocation")
            .expect("revoke active skill");
        let new_rev = admin_store
            .save_asda_registry_cas(rev, &reg, now_ms + 2_000)
            .expect("persist revoked registry");
        assert_eq!(new_rev, 2);
    }

    let refreshed_resp = http
        .get(&caps_url)
        .bearer_auth(TEST_BEARER_TOKEN)
        .send()
        .await
        .expect("fetch refreshed capabilities after revoke");
    assert_eq!(refreshed_resp.status(), reqwest::StatusCode::OK);
    let refreshed_caps: WorkerCapabilitiesResponse = refreshed_resp
        .json()
        .await
        .expect("decode refreshed capabilities");
    assert_eq!(refreshed_caps.schema_version, 18);
    assert_eq!(refreshed_caps.asda_registry_revision, 2);
    assert!(refreshed_caps.active_asda_skills.is_empty());

    let refreshed_registry =
        SkillAcquisitionRegistry::from_checkpoint_json(&refreshed_caps.asda_checkpoint_json)
            .expect("deserialize revoked registry from HTTP checkpoint");
    let refreshed_worker = WorkerRuntime::new(
        WorkerConfig::new("workstation-close01-test", sandbox_root),
        &backend,
    )
    .with_metacognitive_control(
        CognitiveSelfModel::new(
            env!("CARGO_PKG_VERSION"),
            backend.backend_id(),
            refreshed_caps.asda_registry_revision,
        ),
        CognitiveBudget::default(),
    )
    .with_asda_registry(refreshed_registry);

    let err = refreshed_worker
        .execute_acquired_offline_skill(
            "table_to_xlsx_extractor",
            "task-close01-003",
            input_table,
            &granted_perms,
        )
        .expect_err("revoked skill must immediately fail closed");
    assert!(matches!(err, ContractError::PolicyDenied { .. }));
    assert!(err.to_string().contains("asda_skill_not_active"));

    // 8. Verify global_pause is propagated through /v1/worker/capabilities.
    {
        let mut ctl = state.controller.lock().expect("controller lock");
        ctl.set_global_pause(true, Some("operator_maintenance"), now_ms + 3_000)
            .expect("enable global pause");
    }
    let paused_caps: WorkerCapabilitiesResponse = http
        .get(&caps_url)
        .bearer_auth(TEST_BEARER_TOKEN)
        .send()
        .await
        .expect("fetch paused capabilities")
        .json()
        .await
        .expect("decode paused capabilities");
    assert!(paused_caps.global_paused);

    server_handle.abort();
}
