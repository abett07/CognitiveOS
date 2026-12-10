//! Phase 1 slice B worker tests (no inference, fixture backends only):
//! a claimed `thread_message` task produces a persisted assistant reply
//! and completes; inference-unavailable and unavailable modes fail honestly
//! with no assistant message; research replies carry provenance labels;
//! `auto` + an executable contract runs that contract and leaves an
//! outcome note in the thread.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cognitive_contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_contracts::{ContractError, ControllerHost, TaskStatus, ThreadReplyCompletion};
use cognitive_controller::ControllerService;
use cognitive_inference::{
    InferenceBackend, LabeledFixtureClassifierBackend, NoLlmInferenceBackend, TokenUsage,
};
use cognitive_memory::{DurableStore, MemoryEntryInput};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::TempDir;

fn open_controller() -> (TempDir, ControllerService) {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, false),
    )
    .expect("open controller");
    (tmp, svc)
}

/// The worker sandbox MUST be the same directory as the controller policy
/// sandbox (`open_controller` uses `tmp/sandbox`): the controller's
/// `authorize_action` validates the artifact target path against its own
/// policy sandbox, so a different worker root fails with SandboxViolation.
/// This mirrors production, where both are the same configured root.
/// H-01: the gated lease claim refuses unregistered workers, so tests
/// register their worker first (mirrors `tests/common/mod.rs` in the
/// workspace root; 24h TTL covers the logical clocks used here). The
/// registration mirrors the production CLI/worker-binary shape: a No-LLM
/// backend reports `model_ready == false` with the `inference.no_llm`
/// capability (M-12); any other backend registers healthy with
/// `inference.system2` (the default task requirement).
fn register_worker_for_backend(
    controller: &mut ControllerService,
    worker_id: &str,
    backend: &dyn cognitive_inference::InferenceBackend,
    now_ms: i64,
) {
    let is_no_llm = backend.backend_id() == "no_llm_mode";
    let mut capabilities = vec!["classify_note".to_string()];
    if is_no_llm {
        capabilities.push("inference.no_llm".to_string());
    } else {
        capabilities.push("inference.local_http".to_string());
        capabilities.push("inference.system2".to_string());
    }
    controller
        .register_worker_heartbeat(
            &WorkerRegistration {
                worker_id: worker_id.to_string(),
                protocol_version: ACTIVE_PROTOCOL_VERSION,
                capabilities,
                model_ready: !is_no_llm,
                suspended_reason: if is_no_llm {
                    Some("no_llm_mode_active".to_string())
                } else {
                    None
                },
                free_storage_bytes: 1024 * 1024 * 1024,
                sampled_at_ms: now_ms,
                heartbeat_ttl_ms: 86_400_000,
            },
            now_ms,
        )
        .unwrap_or_else(|e| panic!("register test worker '{worker_id}': {e}"));
}

fn sandbox_root(tmp: &TempDir) -> PathBuf {
    tmp.path().join("sandbox")
}

fn insert_dog_fact(controller: &mut ControllerService) {
    controller
        .store_mut()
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

fn make_thread(controller: &mut ControllerService) {
    make_thread_in(controller, "thread-1", "personal");
}

fn make_thread_in(controller: &mut ControllerService, thread_id: &str, scope: &str) {
    controller
        .store_mut()
        .create_thread(thread_id, scope, "Test thread", "model-x", 1_000)
        .unwrap();
}

/// Test-only backend (Phase 1 slice D) that simulates an owner cancel
/// landing while generation is in flight: the moment `complete_chat` is
/// entered it cancels the task through a second store handle on the same
/// WAL file (the pattern the controller journey test already uses), then
/// either answers like the fixture backend or fails generation, so the
/// worker's cooperative-cancellation path is exercised deterministically.
struct CancellingChatBackend {
    inner: LabeledFixtureClassifierBackend,
    store: Arc<Mutex<DurableStore>>,
    task_id: String,
    cancel_at_ms: i64,
    fail_generation: bool,
}

impl InferenceBackend for CancellingChatBackend {
    fn backend_id(&self) -> &str {
        self.inner.backend_id()
    }

    fn is_test_fake(&self) -> bool {
        true
    }

    fn health_check(&self) -> Result<(), ContractError> {
        self.inner.health_check()
    }

    fn complete_structured_note(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        self.inner.complete_structured_note(note_text, repair_hint)
    }

    fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        self.store
            .lock()
            .unwrap()
            .cancel_task(&self.task_id, "owner cancelled mid-generation", self.cancel_at_ms)
            .expect("cancel task in fixture");
        if self.fail_generation {
            return Err(ContractError::PolicyDenied {
                reason: "simulated generation failure after cancel".into(),
            });
        }
        self.inner.complete_chat(history)
    }
}

#[test]
fn worker_claims_thread_message_and_persists_research_reply_with_provenance() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);
    insert_dog_fact(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "What is my dog called?",
            "key-research",
            "research",
            3_000,
        )
        .unwrap();
    assert_eq!(out.mode, "research");

    let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses([
        "Your dog is called Biscuit.",
    ]);
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let summary = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_id, out.task_id);
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert_eq!(summary.goal_status, "completed");
    assert_eq!(summary.category.as_deref(), Some("thread_reply"));
    assert!(summary
        .result_artifact_ref
        .as_deref()
        .unwrap()
        .starts_with("thread:thread-1:"));

    // Persisted assistant reply, with the research provenance footer.
    let messages = controller
        .store()
        .get_thread_messages("thread-1")
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].role, "assistant");
    assert!(messages[1].content.starts_with("Your dog is called Biscuit."));
    assert!(
        messages[1].content.contains("Sources:"),
        "research reply must cite sources: {}",
        messages[1].content
    );
    assert!(
        messages[1].content.contains("[local memory] mem-dog-1"),
        "research footer must name the retrieved record: {}",
        messages[1].content
    );
    assert_eq!(
        messages[1].model_id.as_deref(),
        Some("test_fake:deterministic_fixture_v1")
    );

    // Retrieval provenance recorded alongside the reply.
    let recorded = controller
        .store()
        .list_thread_reply_retrieval(&out.task_id)
        .unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].source_ref, "mem-dog-1");
    assert_eq!(recorded[0].provenance, "local memory");
}

#[test]
fn worker_ask_reply_without_retrieval_has_no_sources_footer() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "What is the capital of France?",
            "key-ask",
            "ask",
            3_000,
        )
        .unwrap();
    let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Paris."]);
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let summary = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_status, TaskStatus::Completed);

    let messages = controller
        .store()
        .get_thread_messages("thread-1")
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Paris.");
    assert!(
        !messages[1].content.contains("Sources:"),
        "ask replies do not carry a sources footer"
    );
    assert!(controller
        .store()
        .list_thread_reply_retrieval(&out.task_id)
        .unwrap()
        .is_empty());
}

#[test]
fn worker_no_llm_fails_thread_message_with_recorded_reason_and_no_reply() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task("thread-1", "hello?", "key-nollm", "ask", 3_000)
        .unwrap();
    let backend = NoLlmInferenceBackend;
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let err = worker
        .process_next_task(&mut controller, 4_000)
        .expect_err("no-llm worker must fail");
    assert!(err.to_string().contains("no_llm_mode_active"), "{err}");

    // Task failed with the honest reason; no assistant message was faked.
    let summary = controller.store().get_goal_summary(&out.goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Failed);
    assert_eq!(summary.goal_status, "failed");
    assert!(summary
        .status_reason
        .as_deref()
        .unwrap()
        .contains("no_llm_mode_active"));
    let messages = controller
        .store()
        .get_thread_messages("thread-1")
        .unwrap();
    assert_eq!(messages.len(), 1, "no assistant reply may be fabricated");
    assert_eq!(messages[0].role, "owner");
}

#[test]
fn worker_rejects_automate_and_learn_modes_with_honest_reason() {
    for mode in ["automate", "learn"] {
        let (tmp, mut controller) = open_controller();
        make_thread(&mut controller);
        let out = controller
            .submit_thread_message_task("thread-1", "do a thing", "key-mode", mode, 3_000)
            .unwrap();
        let backend = LabeledFixtureClassifierBackend::new_deterministic();
        register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
        let worker = WorkerRuntime::new(
            WorkerConfig::new("worker-1", sandbox_root(&tmp)),
            &backend,
        );
        let err = worker
            .process_next_task(&mut controller, 4_000)
            .expect_err("unavailable mode must fail");
        assert!(err.to_string().contains(mode), "{err}");
        assert!(err.to_string().contains("not available"), "{err}");

        let summary = controller.store().get_goal_summary(&out.goal_id).unwrap();
        assert_eq!(summary.task_status, TaskStatus::Failed);
        assert!(summary
            .status_reason
            .as_deref()
            .unwrap()
            .contains("not available"));
        assert_eq!(
            controller
                .store()
                .get_thread_messages("thread-1")
                .unwrap()
                .len(),
            1,
            "no assistant reply for mode {mode}"
        );
    }
}

#[test]
fn worker_auto_with_goap_contract_runs_contract_and_leaves_outcome_note() {
    // The classification action is only authorized in `notes.local`
    // (existing policy), so the contract-positive case uses such a thread.
    let (tmp, mut controller) = open_controller();
    make_thread_in(&mut controller, "thread-1", "notes.local");

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "goap:backup_and_verify",
            "key-goap",
            "auto",
            3_000,
        )
        .unwrap();
    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let summary = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_id, out.task_id);
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert!(summary.backend_id.as_deref().unwrap().starts_with("goap_plan:"));

    // The thread got an outcome note (not a model reply) naming the contract.
    let messages = controller
        .store()
        .get_thread_messages("thread-1")
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].role, "assistant");
    assert!(
        messages[1].content.contains("Ran the 'goap' contract"),
        "outcome note must name the contract: {}",
        messages[1].content
    );
    assert!(messages[1].content.contains("Task completed"));
}

#[test]
fn worker_auto_with_goap_contract_in_unauthorized_scope_blocks_honestly() {
    // A `personal`-scope thread cannot run the classification contract:
    // the existing policy authorizes that action only in `notes.local`.
    // The task ends blocked with the policy reason and no reply is faked.
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "goap:backup_and_verify",
            "key-goap-scope",
            "auto",
            3_000,
        )
        .unwrap();
    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let err = worker
        .process_next_task(&mut controller, 4_000)
        .expect_err("unauthorized scope must fail");
    assert!(err.to_string().contains("not authorized"), "{err}");
    let summary = controller.store().get_goal_summary(&out.goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Blocked);
    assert!(summary
        .status_reason
        .as_deref()
        .unwrap()
        .contains("not authorized"));
    assert_eq!(
        controller
            .store()
            .get_thread_messages("thread-1")
            .unwrap()
            .len(),
        1,
        "no assistant message for a blocked contract run"
    );
}

#[test]
fn worker_auto_without_contract_match_answers_like_ask() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task("thread-1", "just chat", "key-auto", "auto", 3_000)
        .unwrap();
    let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Hello back."]);
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root(&tmp)),
        &backend,
    );
    let summary = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_status, TaskStatus::Completed);
    let messages = controller
        .store()
        .get_thread_messages("thread-1")
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello back.");
    assert_eq!(
        controller
            .store()
            .get_goal_summary(&out.goal_id)
            .unwrap()
            .task_status,
        TaskStatus::Completed
    );
}

#[test]
fn worker_cancelled_mid_generation_produces_no_reply_and_stays_cancelled() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "What is the capital of France?",
            "key-cancel-mid",
            "ask",
            3_000,
        )
        .unwrap();

    let cancel_store = Arc::new(Mutex::new(
        DurableStore::open(&tmp.path().join("controller.db")).expect("open second store handle"),
    ));
    let backend = CancellingChatBackend {
        inner: LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Paris."]),
        store: Arc::clone(&cancel_store),
        task_id: out.task_id.clone(),
        cancel_at_ms: 4_500,
        fail_generation: false,
    };
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox_root(&tmp)), &backend);

    // The worker stops quietly: no summary is produced for a cancelled task.
    let ran = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker stops cleanly on cancel");
    assert!(ran.is_none(), "cancelled task must not produce a completion summary");

    // Persisted outcome: task + goal stay `cancelled`, and no assistant
    // message was appended to the thread.
    let summary = controller.store().get_goal_summary(&out.goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Cancelled);
    assert_eq!(summary.goal_status, "cancelled");
    let messages = controller.store().get_thread_messages("thread-1").unwrap();
    assert_eq!(
        messages.len(),
        1,
        "only the owner message may exist after a mid-flight cancel"
    );
    assert_eq!(messages[0].role, "owner");
    assert!(controller
        .store()
        .list_thread_reply_retrieval(&out.task_id)
        .unwrap()
        .is_empty());
}

#[test]
fn worker_cancelled_mid_generation_that_then_fails_stays_cancelled_not_failed() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "What is the capital of France?",
            "key-cancel-mid-fail",
            "ask",
            3_000,
        )
        .unwrap();

    let cancel_store = Arc::new(Mutex::new(
        DurableStore::open(&tmp.path().join("controller.db")).expect("open second store handle"),
    ));
    let backend = CancellingChatBackend {
        inner: LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Paris."]),
        store: Arc::clone(&cancel_store),
        task_id: out.task_id.clone(),
        cancel_at_ms: 4_500,
        fail_generation: true,
    };
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox_root(&tmp)), &backend);

    // A generation failure after the cancel must not flip the task to
    // `failed`: the cancel is the terminal state.
    let ran = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker stops cleanly on cancel");
    assert!(ran.is_none(), "cancelled task must not produce a completion summary");

    let summary = controller.store().get_goal_summary(&out.goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Cancelled);
    assert_eq!(summary.goal_status, "cancelled");
    let messages = controller.store().get_thread_messages("thread-1").unwrap();
    assert_eq!(messages.len(), 1, "no assistant message may be appended");
    assert_eq!(messages[0].role, "owner");
}

#[test]
fn completed_thread_reply_records_metacognitive_telemetry_in_thread_reply_category() {
    let (tmp, mut controller) = open_controller();
    make_thread(&mut controller);

    let out = controller
        .submit_thread_message_task(
            "thread-1",
            "What is the capital of France?",
            "key-telemetry",
            "ask",
            3_000,
        )
        .unwrap();
    let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Paris."]);
    register_worker_for_backend(&mut controller, "worker-1", &backend, 3_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox_root(&tmp)), &backend);
    let summary = worker
        .process_next_task(&mut controller, 4_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_status, TaskStatus::Completed);

    // Exactly one telemetry record for this task, in the thread-reply
    // category -- never copied from the note-classification path.
    let records = controller
        .store()
        .list_metacognitive_records(Some("personal"), 50)
        .unwrap();
    let ours: Vec<_> = records.iter().filter(|r| r.task_id == out.task_id).collect();
    assert_eq!(
        ours.len(),
        1,
        "one telemetry record per completed thread reply: {records:?}"
    );
    assert_eq!(ours[0].task_category, "thread_reply");
    assert!(ours[0].verified_correct);
    assert_eq!(ours[0].model_id, "test_fake:deterministic_fixture_v1");

    // An identical lost-ack replay completes from the persisted receipt and
    // must not duplicate the telemetry record (the bound recorder rejects
    // the duplicate; the controller ignores that rejection).
    let generation = controller
        .store()
        .get_goal_summary(&out.goal_id)
        .unwrap()
        .lease_generation;
    let replayed = controller
        .complete_thread_reply(
            &out.task_id,
            generation,
            &ThreadReplyCompletion {
                reply_text: "Paris.".to_string(),
                backend_id: "test_fake:deterministic_fixture_v1".to_string(),
                retrieval: vec![],
            },
            5_000,
        )
        .expect("identical replay returns the persisted receipt");
    assert_eq!(replayed.task_status, TaskStatus::Completed);
    let records = controller
        .store()
        .list_metacognitive_records(Some("personal"), 50)
        .unwrap();
    let ours: Vec<_> = records.iter().filter(|r| r.task_id == out.task_id).collect();
    assert_eq!(ours.len(), 1, "replay must not duplicate telemetry: {records:?}");
}
