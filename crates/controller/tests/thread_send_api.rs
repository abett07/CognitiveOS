//! Phase 1 slice A journey test (HTTP level, no inference):
//! create conversation -> send via JSON -> task exists Queued ->
//! duplicate POST returns the same task -> cancel works.
//! Uses a throwaway SQLite DB and the real router + auth middleware.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

const TOKEN: &str = "test-bearer-token-0123456789abcdef";

fn test_router() -> (TempDir, Router, ApiServerState) {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, false),
    )
    .expect("open controller");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    (tmp, router, state)
}

async fn call(router: Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = router.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("read body");
    let value: Value =
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}));
    (status, value)
}

fn authed(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

#[tokio::test]
async fn thread_send_creates_queued_task_idempotent_replay_and_cancel() {
    let (_tmp, router, state) = test_router();

    // 1. Create the conversation.
    let (status, thread) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-journey", "scope": "personal", "title": "Journey", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create thread: {thread}");
    assert_eq!(thread["thread_id"], "thread-journey");

    // 2. Send via JSON with an idempotency key.
    let (status, sent) = call(
        router.clone(),
        Request::builder()
            .method("POST")
            .uri("/v1/threads/thread-journey/send")
            .header("authorization", format!("Bearer {TOKEN}"))
            .header("content-type", "application/json")
            .header("Idempotency-Key", "journey-key-1")
            .body(Body::from(
                json!({"content": "please handle this", "now_ms": 2_000}).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "thread send: {sent}");
    assert_eq!(sent["task_status"], "queued");
    assert_eq!(sent["replayed"], false);
    assert_eq!(sent["idempotency_key"], "journey-key-1");
    assert!(sent["note"].as_str().unwrap().contains("queued"));
    assert!(sent["note"].as_str().unwrap().contains("no assistant reply"));
    let task_id = sent["task_id"].as_str().expect("task_id").to_string();
    let goal_id = sent["goal_id"].as_str().expect("goal_id").to_string();
    let message_id = sent["message"]["message_id"]
        .as_str()
        .expect("message_id")
        .to_string();

    // 3. Task exists in the durable store, queued; message persisted.
    let summary = state
        .controller
        .lock()
        .expect("controller mutex")
        .query_goal(&goal_id)
        .expect("query goal");
    assert_eq!(summary.task_id, task_id);
    assert_eq!(summary.task_status, cognitive_contracts::TaskStatus::Queued);
    assert_eq!(summary.goal_status, "active");
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-journey/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list messages: {messages}");
    assert_eq!(messages.as_array().unwrap().len(), 1);
    assert_eq!(messages[0]["message_id"], message_id);
    assert_eq!(messages[0]["role"], "owner");
    assert_eq!(messages[0]["content"], "please handle this");

    // 4. Duplicate POST with the same key returns the original task/message.
    let (status, replay) = call(
        router.clone(),
        Request::builder()
            .method("POST")
            .uri("/v1/threads/thread-journey/send")
            .header("authorization", format!("Bearer {TOKEN}"))
            .header("content-type", "application/json")
            .header("Idempotency-Key", "journey-key-1")
            .body(Body::from(
                json!({"content": "please handle this", "now_ms": 3_000}).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "replay: {replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["task_id"], task_id);
    assert_eq!(replay["goal_id"], goal_id);
    assert_eq!(replay["message"]["message_id"], message_id);
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-journey/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(messages.as_array().unwrap().len(), 1, "no duplicate message");

    // 5. Same content, new key -> genuinely new task.
    let (status, second) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-journey/send",
            json!({"content": "please handle this", "idempotency_key": "journey-key-2", "now_ms": 4_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "second send: {second}");
    assert_eq!(second["replayed"], false);
    assert_ne!(second["task_id"], task_id);

    // 6. Cancel the first task; verify persisted cancellation.
    let (status, cancelled) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/cancel"),
            json!({"reason": "no longer needed"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel: {cancelled}");
    assert_eq!(cancelled["task_status"], "cancelled");
    assert_eq!(cancelled["previous_status"], "queued");
    assert_eq!(cancelled["already_terminal"], false);
    let summary = state
        .controller
        .lock()
        .expect("controller mutex")
        .query_goal(&goal_id)
        .expect("query goal");
    assert_eq!(summary.task_status, cognitive_contracts::TaskStatus::Cancelled);
    assert_eq!(summary.goal_status, "cancelled");

    // 7. Cancelling again is a safe no-op (200, already_terminal).
    let (status, again) = call(
        router.clone(),
        authed("POST", &format!("/v1/tasks/{task_id}/cancel"), json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-cancel: {again}");
    assert_eq!(again["already_terminal"], true);
    assert_eq!(again["task_status"], "cancelled");

    // 8. Cancelling an unknown task is 404.
    let (status, _) = call(
        router.clone(),
        authed("POST", "/v1/tasks/task-nope/cancel", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // 9. Unauthenticated send is rejected by the same auth as other /v1 routes.
    let (status, _) = call(
        router.clone(),
        Request::builder()
            .method("POST")
            .uri("/v1/threads/thread-journey/send")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"content": "intruder", "idempotency_key": "nope"}).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn thread_send_without_key_still_works_and_empty_content_rejected() {
    let (_tmp, router, _state) = test_router();
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-nokey", "scope": "personal", "title": "NoKey", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // No idempotency key supplied: accepted, server generates one.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-nokey/send",
            json!({"content": "no key here"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "send without key: {sent}");
    assert_eq!(sent["task_status"], "queued");
    assert!(sent["idempotency_key"]
        .as_str()
        .unwrap()
        .starts_with("auto-thread-nokey-"));

    // Empty content is rejected (422), nothing persisted.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-nokey/send",
            json!({"content": "   ", "idempotency_key": "empty-1"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Unknown thread is 404.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-missing/send",
            json!({"content": "hi", "idempotency_key": "x"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn thread_send_mode_mapping_rejects_unavailable_modes() {
    let (_tmp, router, _state) = test_router();
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-modes", "scope": "personal", "title": "Modes", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // research is accepted and echoed back.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-modes/send",
            json!({"content": "dig into this", "idempotency_key": "mode-research", "mode": "research", "now_ms": 2_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "research send: {sent}");
    assert_eq!(sent["mode"], "research");
    assert_eq!(sent["task_status"], "queued");

    // No mode supplied: defaults to auto.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-modes/send",
            json!({"content": "default mode", "idempotency_key": "mode-default", "now_ms": 3_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "default-mode send: {sent}");
    assert_eq!(sent["mode"], "auto");

    // automate / learn / bogus are rejected with an honest reason and
    // create no message and no task.
    for mode in ["automate", "learn", "bogus"] {
        let (status, err) = call(
            router.clone(),
            authed(
                "POST",
                "/v1/threads/thread-modes/send",
                json!({"content": "do it", "idempotency_key": format!("mode-{mode}"), "mode": mode, "now_ms": 4_000}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "mode {mode}: {err}");
        let err_text = err["error"].to_string();
        if mode == "bogus" {
            assert!(err_text.contains("unknown thread mode"), "{err_text}");
        } else {
            assert!(err_text.contains("not available"), "{err_text}");
        }
    }
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-modes/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list messages: {messages}");
    assert_eq!(
        messages.as_array().unwrap().len(),
        2,
        "only the two accepted sends persisted"
    );
}

#[tokio::test]
async fn thread_send_journey_worker_claims_and_persists_assistant_reply() {
    use cognitive_inference::LabeledFixtureClassifierBackend;
    use cognitive_memory::MemoryEntryInput;
    use cognitive_worker::{WorkerConfig, WorkerRuntime};

    let (_tmp, router, state) = test_router();
    // The router owns its controller behind a trait object, so the worker
    // step runs through a second service on the same throwaway DB file
    // (SQLite WAL allows the extra connection; the test is sequential).
    let db_path = _tmp.path().join("controller.db");
    let mut worker_ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(_tmp.path().join("worker-sandbox"), false),
    )
    .expect("open worker controller");

    // Seed one owner fact so the reply path has retrieval to cite.
    worker_ctl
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
            1_500,
        )
        .expect("insert memory");

    // 1. Create the conversation.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-e2e", "scope": "personal", "title": "E2E", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 2. Send via JSON, research mode.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-e2e/send",
            json!({"content": "What is my dog called?", "idempotency_key": "e2e-key-1", "mode": "research", "now_ms": 2_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "thread send: {sent}");
    assert_eq!(sent["task_status"], "queued");
    assert_eq!(sent["mode"], "research");
    let task_id = sent["task_id"].as_str().expect("task_id").to_string();
    let goal_id = sent["goal_id"].as_str().expect("goal_id").to_string();

    // 3. A worker claims the task and generates the reply (fixture backend).
    let backend =
        LabeledFixtureClassifierBackend::with_scripted_chat_responses(["Your dog is Biscuit."]);
    let sandbox = _tmp.path().join("worker-sandbox");
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-e2e", sandbox), &backend);
    let summary = worker
        .process_next_task(&mut worker_ctl, 3_000)
        .expect("worker runs")
        .expect("task claimed");
    assert_eq!(summary.task_id, task_id);
    assert_eq!(summary.task_status, cognitive_contracts::TaskStatus::Completed);
    assert_eq!(summary.goal_status, "completed");
    drop(worker_ctl);

    // 4. The assistant reply is persisted in the thread, with provenance.
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-e2e/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list messages: {messages}");
    let messages = messages.as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "owner");
    assert_eq!(messages[0]["content"], "What is my dog called?");
    assert_eq!(messages[1]["role"], "assistant");
    assert!(messages[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("Your dog is Biscuit."));
    assert!(messages[1]["content"]
        .as_str()
        .unwrap()
        .contains("[local memory] mem-dog-1"));

    // 5. The store confirms completion with the thread ref as the result.
    let ctl = state.controller.lock().expect("controller mutex");
    let summary = ctl.query_goal(&goal_id).expect("query goal");
    assert_eq!(summary.task_status, cognitive_contracts::TaskStatus::Completed);
    assert!(summary
        .result_artifact_ref
        .as_deref()
        .unwrap()
        .starts_with("thread:thread-e2e:"));
}
