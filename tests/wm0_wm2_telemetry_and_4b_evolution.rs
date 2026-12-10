//! WM0–WM2 Acceptance Tests:
//! - Hardened `WM2` Trusted Telemetry Binding (`DEF-010`, `§4`): proves that even with a
//!   GENUINELY COMPLETED `task_id`, forged `model_id`, cross-scope `scope`, stale
//!   `lease_generation`, wrong `worker_id`, forged `artifact_digest_sha256`, negative counters,
//!   and duplicate verified submissions are ALL rejected fail-closed with `PolicyDenied`.

mod common;
use cognitive_contracts::ContractError;
use cognitive_controller::ControllerService;
use cognitive_inference::InferenceBackend;
use cognitive_memory::metacognition_store::TrustedTelemetryBinding;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

struct FixedBackend;
impl InferenceBackend for FixedBackend {
    fn backend_id(&self) -> &str {
        "real-bound:4b"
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
fn wm2_forged_telemetry_on_genuinely_completed_task_is_rejected() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("wm2_bound.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).unwrap();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    let note = notes_dir.join("spec.txt");
    std::fs::write(&note, "Refactor SQLite WAL checkpoint scheduler").unwrap();
    ctl.submit_note_goal("req-wm2-1", "owner", "notes.local", &note, 1_000)
        .unwrap();

    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-wm2", 1_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-wm2", sandbox_root), &FixedBackend);
    let summary = worker.process_next_task(&mut ctl, 1_010).unwrap().unwrap();
    assert_eq!(summary.goal_status, "completed");

    let valid_digest = summary.result_digest_sha256.clone().unwrap();
    let valid_binding = TrustedTelemetryBinding {
        task_id: summary.task_id.clone(),
        scope: "notes.local".into(),
        lease_generation: summary.lease_generation,
        worker_id: "worker-wm2".into(),
        model_id: "real-bound:4b".into(),
        artifact_digest_sha256: valid_digest.clone(),
        task_category: "note_classification".into(),
        strategy: "lightweight_direct".into(),
        predicted_confidence: 0.90,
        verified_correct: true,
        tokens_used: 55,
        latency_ms: 210,
    };

    let mut store = DurableStore::open(&db_path).unwrap();

    // 1. Cross-scope forgery on completed task -> DENIED.
    let mut bad = valid_binding.clone();
    bad.scope = "career".into();
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_000)
        .unwrap_err()
        .to_string()
        .contains("cross_scope_denied"));

    // 2. Manipulated model_id on completed task -> DENIED.
    let mut bad = valid_binding.clone();
    bad.model_id = "forged-gpt-99b".into();
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_001)
        .unwrap_err()
        .to_string()
        .contains("model_id_mismatch"));

    // 3. Stale lease_generation on completed task -> DENIED.
    let mut bad = valid_binding.clone();
    bad.lease_generation = summary.lease_generation + 99;
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_002)
        .unwrap_err()
        .to_string()
        .contains("stale_lease_denied"));

    // 4. Wrong worker_id -> DENIED.
    let mut bad = valid_binding.clone();
    bad.worker_id = "rogue-worker".into();
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_003)
        .unwrap_err()
        .to_string()
        .contains("worker_mismatch"));

    // 5. Forged artifact digest -> DENIED.
    let mut bad = valid_binding.clone();
    bad.artifact_digest_sha256 = "00000000000000000000000000000000".into();
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_004)
        .unwrap_err()
        .to_string()
        .contains("artifact_digest_mismatch"));

    // 6. Fabricated negative token counter -> DENIED.
    let mut bad = valid_binding.clone();
    bad.tokens_used = -10;
    assert!(store
        .record_verified_telemetry_bound(&bad, 2_005)
        .unwrap_err()
        .to_string()
        .contains("negative_resource_counters_denied"));

    // 7. Exact genuinely bound telemetry -> ACCEPTED.
    let ok = store
        .record_verified_telemetry_bound(&valid_binding, 2_010)
        .expect("exact bound telemetry must succeed");
    assert_eq!(ok.task_id, summary.task_id);
    assert_eq!(ok.model_id, "real-bound:4b");

    // 8. Duplicate bound submission for the same completed task -> DENIED.
    assert!(store
        .record_verified_telemetry_bound(&valid_binding, 2_020)
        .unwrap_err()
        .to_string()
        .contains("duplicate_bound_telemetry_denied"));
}
