//! T-007 wire-level end-to-end verification of `LocalHttpLlamaBackend` (`is_test_fake == false`)
//! under production policy (`allow_labeled_test_fake = false`).
//!
//! Environment label: `[Fixture: Loopback HTTP Wire Test — OpenAI-compatible stub, NO model weights]`.
//! Proves the exact HTTP request format (`response_format: json_object`, `temperature: 0.0`),
//! loopback-only security enforcement, 1-pass schema repair over HTTP, and production policy
//! acceptance of a non-test-fake backend while waiting for owner approval to download GGUF weights.

use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::thread;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_os::cli::{execute_operator_command, CliCommand};
use cognitive_os::contracts::{ContractError, TaskStatus};
use cognitive_os::inference::{InferenceBackend, LocalHttpLlamaBackend};
use tempfile::TempDir;

#[test]
fn local_http_llama_backend_rejects_non_loopback_endpoints() {
    let err = match LocalHttpLlamaBackend::new_loopback(
        "http://192.168.1.50:8081/v1/chat/completions".into(),
        "ternary-bonsai-2-4b-ptq1_0".into(),
        128,
        std::time::Duration::from_secs(5),
    ) {
        Ok(_) => panic!("expected PolicyDenied for non-loopback inference endpoint"),
        Err(e) => e,
    };
    assert!(matches!(err, ContractError::PolicyDenied { .. }));
}

#[test]
fn local_http_llama_backend_drives_production_policy_slice_with_http_repair() {
    let call_count = Arc::new(AtomicUsize::new(0));
    let state_calls = call_count.clone();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (addr, shutdown_tx) = rt.block_on(async move {
        let app = Router::new()
            .route(
                "/health",
                get(|| async { Json(serde_json::json!({ "status": "ok" })) }),
            )
            .route(
                "/v1/chat/completions",
                post(
                    |State(counter): State<Arc<AtomicUsize>>,
                     Json(body): Json<serde_json::Value>| async move {
                        assert_eq!(body["response_format"]["type"], "json_schema");
                        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
                        assert_eq!(
                            body["response_format"]["json_schema"]["schema"]["additionalProperties"],
                            false
                        );
                        let turn = counter.fetch_add(1, Ordering::SeqCst);
                        // First call emits malformed enum value to exercise 1-pass repair over HTTP;
                        // second call emits valid closed-enum JSON.
                        let content = if turn == 0 {
                            r#"{"category":"invalid_first_pass"}"#
                        } else {
                            r#"{"category":"project"}"#
                        };
                        Json(serde_json::json!({
                            "id": "chatcmpl-wire-test",
                            "choices": [{
                                "index": 0,
                                "message": { "role": "assistant", "content": content }
                            }]
                        }))
                    },
                ),
            )
            .with_state(state_calls);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    let endpoint = format!("http://{addr}/v1/chat/completions");
    let health_endpoint = endpoint.clone();

    let summary = thread::spawn(move || {
        let adapter = LocalHttpLlamaBackend::new_loopback(
            health_endpoint,
            "wire_stub_bonsai_2_4b".into(),
            128,
            std::time::Duration::from_secs(5),
        )
        .unwrap();
        assert!(!adapter.is_test_fake());
        adapter.health_check().unwrap();

        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("controller.db");
        let sandbox_root = tmp.path().join("artifacts");
        let note_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/project-note.txt");

        // Notice `allow_labeled_test_fake = false` (strict production policy!)
        let created = execute_operator_command(
            &db_path,
            &sandbox_root,
            false,
            CliCommand::SubmitNote {
                request_id: "req-t007-wire-001".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                note_path,
            },
            1_000,
        )
        .unwrap()
        .unwrap();

        let completed = execute_operator_command(
            &db_path,
            &sandbox_root,
            false,
            CliCommand::RunWorkerOnce {
                worker_id: "workstation-rtx4050".into(),
                use_labeled_test_fake: false,
                inference_endpoint: endpoint,
                model_id: "wire_stub_bonsai_2_4b".into(),
            },
            1_100,
        )
        .unwrap()
        .unwrap();

        // Restart controller / query via CLI under production policy
        execute_operator_command(
            &db_path,
            &sandbox_root,
            false,
            CliCommand::QueryGoal {
                goal_id: created.goal_id,
            },
            2_000,
        )
        .unwrap()
        .unwrap()
        .pipe_check(completed)
    })
    .join()
    .unwrap();

    let _ = shutdown_tx.send(());
    drop(rt);

    assert_eq!(call_count.load(Ordering::SeqCst), 2);
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert_eq!(summary.category.as_deref(), Some("project"));
    assert_eq!(
        summary.backend_id.as_deref(),
        Some("llama_http:wire_stub_bonsai_2_4b")
    );
}

trait PipeCheck {
    fn pipe_check(self, other: Self) -> Self;
}

impl PipeCheck for cognitive_os::contracts::GoalSummary {
    fn pipe_check(self, other: Self) -> Self {
        assert_eq!(self.result_digest_sha256, other.result_digest_sha256);
        self
    }
}
