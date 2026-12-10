use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use cognitive_cognition::NaiveBayesTextClassifier;
use cognitive_contracts::{sha256_hex, TaskStatus};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

#[test]
fn worker_process_refuses_unavailable_inference_and_verifies_classical_effect() {
    let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let db = root.path().join("controller.db");
    let artifacts = root.path().join("artifacts");
    let note = root.path().join("note.txt");
    let mut controller =
        ControllerService::open(&db, PolicyConfig::strict_local_slice(artifacts.clone(), false)).unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let run = |classifier: Option<&str>| {
        let mut worker = Command::new(env!("CARGO_BIN_EXE_cognitive-worker"));
        worker.args(["--no-llm", "--worker-id", "synthetic-worker"])
            .arg("--database").arg(&db)
            .arg("--sandbox-root").arg(&artifacts)
            .env_clear();
        if let Some(classifier) = classifier {
            worker.env("COGOS_CLASSICAL_CLASSIFIER_JSON", classifier);
        }
        worker.output().unwrap()
    };

    fs::write(&note, "Organize notes for the spring engineering sprint").unwrap();
    let refused = controller.submit_note_goal("refused", "owner", "notes.local", &note, now).unwrap();
    let output = run(None);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("no_llm_mode_active"), "{error}");
    assert!(!error.contains("TerminateLoopDetected"), "{error}");
    let status = controller.store().get_goal_summary(&refused.goal_id).unwrap();
    assert_eq!(status.task_status, TaskStatus::Failed);
    assert!(status.result_digest_sha256.is_none());
    assert!(status.status_reason.unwrap().contains("no_llm_mode_active"));
    assert!(fs::read_dir(&artifacts).unwrap().next().is_none());

    let classifier = NaiveBayesTextClassifier::train("process-fixture", 1, &[
        ("project", "rust sqlite release module build"),
        ("project", "rust sqlite release module migrate"),
        ("project", "rust sqlite release module benchmark"),
        ("reminder", "grocery milk apples reminder monday"),
        ("reminder", "grocery milk apples reminder tuesday"),
        ("reminder", "grocery milk apples reminder wednesday"),
    ], 0.78, 0.10).unwrap();
    fs::write(&note, "rust sqlite release module checkpoint").unwrap();
    let supported = controller.submit_note_goal("supported", "owner", "notes.local", &note, now + 1).unwrap();
    let output = run(Some(&serde_json::to_string(&classifier).unwrap()));
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    drop(controller);
    let controller =
        ControllerService::open(&db, PolicyConfig::strict_local_slice(artifacts, false)).unwrap();
    let status = controller.store().get_goal_summary(&supported.goal_id).unwrap();
    assert_eq!(status.task_status, TaskStatus::Completed);
    assert!(status.backend_id.unwrap().starts_with("classical_nb:"));
    let bytes = fs::read(status.result_artifact_ref.unwrap()).unwrap();
    assert_eq!(status.result_digest_sha256.unwrap(), sha256_hex(&bytes));
    let artifact: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(artifact["category"], "project");
}
