//! Phase 1 slice A journey test (HTTP level, no inference):
//! create conversation -> send via JSON -> task exists Queued ->
//! duplicate POST returns the same task -> cancel works.
//! Uses a throwaway SQLite DB and the real router + auth middleware.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_contracts::ControllerHost;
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

/// H-01: the gated lease claim refuses unregistered workers, so the
/// journey test registers its worker first (mirrors `tests/common/mod.rs`
/// in the workspace root; 24h TTL covers the logical clocks used here).
fn register_test_worker(ctl: &mut ControllerService, worker_id: &str, now_ms: i64) {
    ctl.register_worker_heartbeat(
        &WorkerRegistration {
            worker_id: worker_id.to_string(),
            protocol_version: ACTIVE_PROTOCOL_VERSION,
            capabilities: vec![
                "classify_note".to_string(),
                "inference.local_http".to_string(),
                "inference.system2".to_string(),
            ],
            model_ready: true,
            suspended_reason: None,
            free_storage_bytes: 1024 * 1024 * 1024,
            sampled_at_ms: now_ms,
            heartbeat_ttl_ms: 86_400_000,
        },
        now_ms,
    )
    .unwrap_or_else(|e| panic!("register test worker '{worker_id}': {e}"));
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

    // learn / bogus are rejected with an honest reason and create no
    // message and no task.
    for mode in ["learn", "bogus"] {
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

    // Phase 3 slice A: automate creates a routine DRAFT only -- the owner
    // message is persisted, no task is submitted, nothing is scheduled.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-modes/send",
            json!({"content": "brief me every weekday", "idempotency_key": "mode-automate", "mode": "automate", "now_ms": 5_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "automate send: {sent}");
    assert_eq!(sent["mode"], "automate");
    assert_eq!(sent["task_status"], "blocked");
    assert_eq!(sent["task_id"], "");
    assert_eq!(sent["goal_id"], "");
    assert!(sent["routine_draft_id"].is_string(), "automate send: {sent}");
    assert!(
        sent["note"].as_str().unwrap().contains("routine draft"),
        "automate send: {sent}"
    );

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
        3,
        "the two accepted sends plus the automate message persisted"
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
    register_test_worker(&mut worker_ctl, "worker-e2e", 2_000);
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

/// Phase 1 slice C: the remote-worker thread-reply routes serve context,
/// completion, and append over HTTP through the same store path (and the
/// same R3-01 idempotent semantics) as the in-process worker. No live
/// server: oneshot router calls. The claim goes through the gated H-01
/// path (register first), and the completion uses controller time.
#[tokio::test]
async fn thread_reply_http_routes_serve_context_complete_and_append() {
    let (_tmp, router, _state) = test_router();

    // 1. Create the conversation.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-remote", "scope": "personal", "title": "Remote", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 2. Send a message (ask mode) -> queued thread_message task.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-remote/send",
            json!({"content": "hello?", "idempotency_key": "remote-key-1", "mode": "ask", "now_ms": 2_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "thread send: {sent}");
    let task_id = sent["task_id"].as_str().expect("task_id").to_string();

    // 3. Register the worker, then claim through the gated H-01 path.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/workers/register",
            json!({"registration": {"worker_id": "worker-remote", "protocol_version": 1, "capabilities": ["classify_note", "inference.local_http", "inference.system2"], "model_ready": true, "suspended_reason": null, "free_storage_bytes": 1073741824, "sampled_at_ms": 2_500, "heartbeat_ttl_ms": 86400000}, "now_ms": 2_500}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "worker register");
    let (status, claimed) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/leases/claim",
            json!({"worker_id": "worker-remote", "lease_duration_ms": 30_000, "now_ms": 3_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "lease claim: {claimed}");
    assert_eq!(claimed["task_id"], task_id);
    let generation = claimed["lease_generation"].as_i64().expect("generation");

    // 4. GET context serves the thread history (owner message present).
    let (status, ctx) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri(format!("/v1/tasks/{task_id}/thread-reply-context"))
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reply context: {ctx}");
    assert_eq!(ctx["thread_id"], "thread-remote");
    assert_eq!(ctx["task_id"], task_id);
    let history = ctx["history"].as_array().expect("history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["role"], "owner");
    assert_eq!(history[0]["content"], "hello?");

    // 5. POST complete-thread-reply persists the reply + completes the task.
    let completion =
        json!({"reply_text": "Hello back.", "backend_id": "test_fake:remote", "retrieval": []});
    let (status, done) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/complete-thread-reply"),
            json!({"lease_generation": generation, "completion": completion}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "complete thread reply: {done}");
    assert_eq!(done["task_status"], "completed");
    assert_eq!(done["category"], "thread_reply");

    // 6. The assistant reply is persisted in the thread.
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-remote/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list messages: {messages}");
    assert_eq!(messages.as_array().unwrap().len(), 2);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"], "Hello back.");

    // 7. Identical replay returns the same receipt (200); a conflicting
    // replay is rejected (422) and the persisted reply is untouched.
    let (status, replay) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/complete-thread-reply"),
            json!({"lease_generation": generation, "completion": completion}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "identical replay: {replay}");
    assert_eq!(replay["task_status"], "completed");
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/complete-thread-reply"),
            json!({"lease_generation": generation, "completion": {"reply_text": "a different reply", "backend_id": "test_fake:remote", "retrieval": []}}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "conflicting replay");

    // 8. POST append-thread-reply adds an outcome note without changing
    // task state.
    let (status, appended) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/append-thread-reply"),
            json!({"content": "Ran the contract.", "backend_id": "goap_plan:abc"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "append thread reply: {appended}");
    assert_eq!(appended["role"], "assistant");
    assert_eq!(appended["content"], "Ran the contract.");
    let (status, messages) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/threads/thread-remote/messages")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list messages after append: {messages}");
    assert_eq!(messages.as_array().unwrap().len(), 3);
}

async fn get_cancelled(router: Router, task_id: &str) -> (StatusCode, Value) {
    call(
        router,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/tasks/{task_id}/cancelled"))
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await
}

/// Phase 1 slice D: `GET /v1/tasks/{id}/cancelled` reports the
/// cooperative-cancellation probe remote workers use before appending a
/// reply -- `false` while the task is queued/leased, `true` after an
/// owner cancel, 404 for an unknown task.
#[tokio::test]
async fn task_cancelled_route_reports_cancel_state() {
    let (_tmp, router, _state) = test_router();

    // Create the conversation and send a message -> queued task.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads",
            json!({"thread_id": "thread-cancel-probe", "scope": "personal", "title": "Cancel probe", "model_id": "model-x", "now_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thread-cancel-probe/send",
            json!({"content": "hello?", "idempotency_key": "cancel-probe-key-1", "mode": "ask", "now_ms": 2_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "thread send: {sent}");
    let task_id = sent["task_id"].as_str().expect("task_id").to_string();

    // Queued (not cancelled) -> false.
    let (status, probe) = get_cancelled(router.clone(), &task_id).await;
    assert_eq!(status, StatusCode::OK, "cancelled probe: {probe}");
    assert_eq!(probe["task_id"], task_id);
    assert_eq!(probe["cancelled"], false);

    // Owner cancel -> true.
    let (status, cancelled) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/tasks/{task_id}/cancel"),
            json!({"reason": "cancelled_by_owner"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel task: {cancelled}");
    assert_eq!(cancelled["task_status"], "cancelled");
    let (status, probe) = get_cancelled(router.clone(), &task_id).await;
    assert_eq!(status, StatusCode::OK, "cancelled probe after cancel: {probe}");
    assert_eq!(probe["cancelled"], true);

    // Unknown task -> 404.
    let (status, _) = get_cancelled(router.clone(), "task-does-not-exist").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
