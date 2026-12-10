//! Phase 4 authenticated HTTP controller ↔ worker protocol acceptance tests (§10, §15).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use cognitive_os::api::{
    build_authenticated_router, validate_bind_security, ApiServerState, RemoteControllerClient,
};
use cognitive_os::contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_os::contracts::{ContractError, SubmitGoalRequest, TaskStatus};
use cognitive_os::controller::ControllerService;
use cognitive_os::inference::LabeledFixtureClassifierBackend;
use cognitive_os::policy::PolicyConfig;
use cognitive_os::worker::{WorkerConfig, WorkerRuntime};
use tempfile::TempDir;

const TEST_TOKEN: &str = "cogos-test-capability-token-0123456789abcdef";

#[test]
fn bind_security_rejects_short_tokens_and_unapproved_non_loopback() {
    let loopback: SocketAddr = "127.0.0.1:8787".parse().unwrap();
    let lan_or_tailnet: SocketAddr = "100.64.0.10:8787".parse().unwrap();

    // Short token rejected even on loopback
    assert!(matches!(
        validate_bind_security(loopback, "too-short", false),
        Err(ContractError::PolicyDenied { .. })
    ));

    // Non-loopback rejected unless allow_private_network = true
    assert!(matches!(
        validate_bind_security(lan_or_tailnet, TEST_TOKEN, false),
        Err(ContractError::PolicyDenied { .. })
    ));

    // Loopback with >=24B token allowed
    validate_bind_security(loopback, TEST_TOKEN, false).unwrap();

    // Private network with >=24B token AND explicit opt-in allowed
    validate_bind_security(lan_or_tailnet, TEST_TOKEN, true).unwrap();
}

#[test]
fn authenticated_http_rpc_rejects_unauthenticated_and_executes_remote_worker_slice() {
    let tmp = TempDir::new().expect("tempdir");
    let controller_db = tmp.path().join("pi-controller/controller.db");
    // Simulate disjoint controller and worker filesystem roots (two-node topology).
    let worker_sandbox = tmp.path().join("workstation-worker/artifacts");
    std::fs::create_dir_all(&worker_sandbox).unwrap();

    let note_bytes = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/project-note.txt"),
    )
    .unwrap();

    let ctl = ControllerService::open(
        &controller_db,
        PolicyConfig::strict_local_slice(worker_sandbox.clone(), true),
    )
    .unwrap();

    // Start real Tokio + Axum authenticated HTTP server on ephemeral loopback port
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (addr, shutdown_tx) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router =
            build_authenticated_router(ApiServerState::new(ctl, TEST_TOKEN.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    let base_url = format!("http://{addr}");

    // Run blocking HTTP client & worker on a separate OS thread so reqwest::blocking does not
    // nest inside the Tokio runtime context.
    let worker_sandbox_clone = worker_sandbox.clone();
    let base_url_clone = base_url.clone();
    let (goal_id, verified_digest) = thread::spawn(move || {
        // 1. Anonymous HTTP call must receive 401 Unauthorized
        let raw_client = reqwest::blocking::Client::new();
        let anon_resp = raw_client
            .get(format!("{base_url_clone}/v1/health"))
            .send()
            .unwrap();
        assert_eq!(anon_resp.status().as_u16(), 401);

        // 2. Wrong bearer token must receive 401 Unauthorized
        let bad_client = RemoteControllerClient::new(
            &base_url_clone,
            "wrong-capability-token-0123456789abcdef0000",
            Duration::from_secs(5),
        )
        .unwrap();
        let bad_err = bad_client.query_goal("goal-nonexistent").unwrap_err();
        assert!(matches!(bad_err, ContractError::Unauthorized(_)));

        // 3. Authenticated operator submits goal with inline payload (no shared filesystem needed)
        let mut client =
            RemoteControllerClient::new(&base_url_clone, TEST_TOKEN, Duration::from_secs(5))
                .unwrap();
        let submitted = client
            .submit_goal(
                SubmitGoalRequest {
                    request_id: "req-http-two-node-001".into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: "remote:project-note.txt".into(),
                    input_bytes: note_bytes,
                    priority: 50,
                },
                100_000,
            )
            .unwrap();
        assert_eq!(submitted.task_status, TaskStatus::Queued);

        // H-01: the remote worker registers over HTTP before claiming; the gated claim
        // refuses unregistered workers.
        client
            .register_worker(
                WorkerRegistration {
                    worker_id: "workstation-http-worker".into(),
                    protocol_version: ACTIVE_PROTOCOL_VERSION,
                    capabilities: vec![
                        "classify_note".into(),
                        "inference.local_http".into(),
                        "inference.system2".into(),
                    ],
                    model_ready: true,
                    suspended_reason: None,
                    free_storage_bytes: 1024 * 1024 * 1024,
                    sampled_at_ms: 100_000,
                    heartbeat_ttl_ms: 86_400_000,
                },
                100_000,
            )
            .unwrap();

        // 4. Remote worker claims task over HTTP, runs local inference, gets deterministic approval,
        //    revalidates, writes & verifies local artifact, and completes task over HTTP.
        let backend = LabeledFixtureClassifierBackend::new_deterministic();
        let worker = WorkerRuntime::new(
            WorkerConfig::new("workstation-http-worker", worker_sandbox_clone),
            &backend,
        );
        let done = worker
            .process_next_task(&mut client, 100_100)
            .unwrap()
            .unwrap();

        assert_eq!(done.task_status, TaskStatus::Completed);
        assert_eq!(done.category.as_deref(), Some("project"));
        let digest = done.result_digest_sha256.expect("digest");
        (submitted.goal_id, digest)
    })
    .join()
    .unwrap();

    // Shut down HTTP controller and reopen SQLite DB directly to confirm durable persistence
    let _ = shutdown_tx.send(());
    drop(rt);

    let reopened = ControllerService::open(
        &controller_db,
        PolicyConfig::strict_local_slice(worker_sandbox, true),
    )
    .unwrap();
    let summary = reopened.query_goal(&goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert_eq!(
        summary.result_digest_sha256.as_deref(),
        Some(verified_digest.as_str())
    );
}

/// Phase 1 slice C: a remote worker serves a `thread_message` task end to
/// end over authenticated HTTP -- register + gated claim, thread-reply
/// context fetch, fixture chat reply, thread-reply completion -- and the
/// assistant reply is durably persisted in the thread.
#[test]
fn authenticated_http_rpc_executes_remote_thread_message_worker() {
    use cognitive_os::memory::MemoryEntryInput;

    let tmp = TempDir::new().expect("tempdir");
    let controller_db = tmp.path().join("pi-controller/controller.db");
    // Simulate disjoint controller and worker filesystem roots (two-node topology).
    let worker_sandbox = tmp.path().join("workstation-worker/artifacts");
    std::fs::create_dir_all(&worker_sandbox).unwrap();

    let mut ctl = ControllerService::open(
        &controller_db,
        PolicyConfig::strict_local_slice(worker_sandbox.clone(), true),
    )
    .unwrap();
    // Seed one owner fact so the reply path has retrieval to cite.
    ctl.store_mut()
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
            1_500,
        )
        .unwrap();
    drop(ctl);

    // Start real Tokio + Axum authenticated HTTP server on ephemeral loopback port
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let ctl = ControllerService::open(
        &controller_db,
        PolicyConfig::strict_local_slice(worker_sandbox.clone(), true),
    )
    .unwrap();
    let (addr, shutdown_tx) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router =
            build_authenticated_router(ApiServerState::new(ctl, TEST_TOKEN.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    let base_url = format!("http://{addr}");

    // Run blocking HTTP client & worker on a separate OS thread so reqwest::blocking does not
    // nest inside the Tokio runtime context.
    let worker_sandbox_clone = worker_sandbox.clone();
    let base_url_clone = base_url.clone();
    let (goal_id, task_id) = thread::spawn(move || {
        let raw_client = reqwest::blocking::Client::new();
        let bearer = |req: reqwest::blocking::RequestBuilder| {
            req.bearer_auth(TEST_TOKEN)
        };

        // 1. Create the conversation over HTTP.
        let created = bearer(raw_client.post(format!("{base_url_clone}/v1/threads")))
            .json(&serde_json::json!({
                "thread_id": "thread-remote-e2e",
                "scope": "personal",
                "title": "Remote E2E",
                "model_id": "model-x",
                "now_ms": 1_000,
            }))
            .send()
            .unwrap();
        assert!(created.status().is_success(), "create thread: {}", created.status());

        // 2. Send via JSON, research mode.
        let sent = bearer(
            raw_client.post(format!(
                "{base_url_clone}/v1/threads/thread-remote-e2e/send"
            )),
        )
        .json(&serde_json::json!({
            "content": "What is my dog called?",
            "idempotency_key": "remote-e2e-key-1",
            "mode": "research",
            "now_ms": 2_000,
        }))
        .send()
        .unwrap();
        assert!(sent.status().is_success(), "thread send: {}", sent.status());
        let sent: serde_json::Value = sent.json().unwrap();
        assert_eq!(sent["task_status"], "queued");
        assert_eq!(sent["mode"], "research");
        let goal_id = sent["goal_id"].as_str().unwrap().to_string();
        let task_id = sent["task_id"].as_str().unwrap().to_string();

        // 3. Remote worker registers over HTTP before claiming (H-01).
        let mut client =
            RemoteControllerClient::new(&base_url_clone, TEST_TOKEN, Duration::from_secs(5))
                .unwrap();
        client
            .register_worker(
                WorkerRegistration {
                    worker_id: "workstation-http-thread-worker".into(),
                    protocol_version: ACTIVE_PROTOCOL_VERSION,
                    capabilities: vec![
                        "classify_note".into(),
                        "inference.local_http".into(),
                        "inference.system2".into(),
                    ],
                    model_ready: true,
                    suspended_reason: None,
                    free_storage_bytes: 1024 * 1024 * 1024,
                    sampled_at_ms: 100_000,
                    heartbeat_ttl_ms: 86_400_000,
                },
                100_000,
            )
            .unwrap();

        // 4. Remote worker claims the thread_message task over HTTP, fetches
        // context, generates the reply, and completes over HTTP.
        let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses([
            "Your dog is Biscuit.",
        ]);
        let worker = WorkerRuntime::new(
            WorkerConfig::new("workstation-http-thread-worker", worker_sandbox_clone),
            &backend,
        );
        let done = worker
            .process_next_task(&mut client, 100_100)
            .unwrap()
            .unwrap();
        assert_eq!(done.task_id, task_id);
        assert_eq!(done.task_status, TaskStatus::Completed);
        assert_eq!(done.goal_status, "completed");
        assert_eq!(done.category.as_deref(), Some("thread_reply"));
        (goal_id, task_id)
    })
    .join()
    .unwrap();

    // Shut down HTTP controller and reopen SQLite DB directly to confirm durable persistence
    let _ = shutdown_tx.send(());
    drop(rt);

    let reopened = ControllerService::open(
        &controller_db,
        PolicyConfig::strict_local_slice(worker_sandbox, true),
    )
    .unwrap();
    let summary = reopened.query_goal(&goal_id).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert!(summary
        .result_artifact_ref
        .as_deref()
        .unwrap()
        .starts_with("thread:thread-remote-e2e:"));
    let messages = reopened
        .store()
        .get_thread_messages("thread-remote-e2e")
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, "owner");
    assert_eq!(messages[1].role, "assistant");
    assert!(messages[1].content.starts_with("Your dog is Biscuit."));
    assert!(messages[1].content.contains("[local memory] mem-dog-1"));
    let _ = task_id;
}
