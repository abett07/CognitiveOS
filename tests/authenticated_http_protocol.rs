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
