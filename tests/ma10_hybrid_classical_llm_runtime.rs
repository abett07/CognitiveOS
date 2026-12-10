//! Executable MA10 Runtime Integration Test:
//! Verifies that `WorkerRuntime::process_next_task` with `with_classical_classifier(...)`:
//! 1. Executes high-confidence notes via Level 3 Classical Naive Bayes (`0` LLM calls,
//!    exact `classical_nb:<name>:v<ver>:<digest12>` provenance stamped into `GoalSummary.backend_id`).
//! 2. Automatically escalates uncertain/abstained notes to the Level 4 LLM backend.

mod common;
use std::sync::atomic::{AtomicUsize, Ordering};

use cognitive_cognition::NaiveBayesTextClassifier;
use cognitive_contracts::ContractError;
use cognitive_controller::ControllerService;
use cognitive_inference::InferenceBackend;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

struct CountingLlm {
    calls: AtomicUsize,
}

impl InferenceBackend for CountingLlm {
    fn backend_id(&self) -> &str {
        "llm:4b"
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
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(r#"{"category":"other"}"#.into())
    }
}

#[test]
fn ma10_worker_runtime_classical_fast_path_and_llm_escalation() {
    let train_data = vec![
        ("project", "refactor rust sqlite wal checkpoint scheduler"),
        ("project", "benchmark vulkan memory usage on rtx 4050"),
        ("project", "write unit tests for backup verification"),
        ("reminder", "buy milk eggs and spinach before 7pm"),
        ("reminder", "pay electricity and water utility bills friday"),
        ("reminder", "call dentist office to confirm appointment"),
        ("other", "quiet rainy afternoon watching sparrows outside"),
        ("other", "finished reading a biography of ada lovelace"),
        ("other", "warm sourdough bread fresh out of the oven"),
    ];
    let clf = NaiveBayesTextClassifier::train("note_nb", 1, &train_data, 0.50, 0.10).unwrap();

    let dir = tempdir().unwrap();
    let db_path = dir.path().join("ma10.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).unwrap();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();

    let llm = CountingLlm {
        calls: AtomicUsize::new(0),
    };
    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "w-ma10", 1_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("w-ma10", sandbox_root), &llm)
        .with_classical_classifier(Some(clf));

    // 1. Confident note -> Level 3 Classical Naive Bayes (`0` LLM calls!).
    let n1 = notes_dir.join("confident.txt");
    std::fs::write(&n1, "refactor rust sqlite wal backup tests").unwrap();
    ctl.submit_note_goal("req-ma10-1", "owner", "notes.local", &n1, 1_000)
        .unwrap();
    let s1 = worker.process_next_task(&mut ctl, 1_010).unwrap().unwrap();
    assert_eq!(s1.goal_status, "completed");
    assert_eq!(s1.category.as_deref(), Some("project"));
    assert!(
        s1.backend_id
            .as_deref()
            .unwrap_or("")
            .starts_with("classical_nb:note_nb:v1:"),
        "expected classical_nb trace, got {:?}",
        s1.backend_id
    );
    assert_eq!(llm.calls.load(Ordering::SeqCst), 0);

    // 2. Uncertain/unfamiliar note -> escalates automatically to Level 4 LLM (`1` LLM call).
    let n2 = notes_dir.join("uncertain.txt");
    std::fs::write(&n2, "contemplating abstract philosophy under moonlight").unwrap();
    ctl.submit_note_goal("req-ma10-2", "owner", "notes.local", &n2, 2_000)
        .unwrap();
    let s2 = worker.process_next_task(&mut ctl, 2_010).unwrap().unwrap();
    assert_eq!(s2.goal_status, "completed");
    assert_eq!(s2.backend_id.as_deref(), Some("llm:4b"));
    assert_eq!(llm.calls.load(Ordering::SeqCst), 1);
}
