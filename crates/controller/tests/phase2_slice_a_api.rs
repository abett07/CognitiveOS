//! Phase 2 slice A journey tests (HTTP level, no inference):
//! POST/GET /v1/tasks, GET /v1/commitments + snooze/reschedule/cancel,
//! GET /v1/approvals + approve/reject/defer. Uses a throwaway SQLite DB
//! and the real router + auth middleware; asserted outcomes are re-read
//! through the list endpoints (persisted state), not just status codes.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_contracts::{
    ActionType, NoteCategory, ProposedAction, SubmitGoalRequest, WriteArtifactArgs,
    ACTION_SCHEMA_VERSION,
};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use tower::ServiceExt;

const TOKEN: &str = "test-bearer-token-0123456789abcdef";

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn test_router() -> (TempDir, Router, ApiServerState) {
    let tmp = TempDir::new().expect("tempdir");
    let (router, state) = reopen_router(&tmp);
    (tmp, router, state)
}

fn reopen_router(tmp: &TempDir) -> (Router, ApiServerState) {
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, false),
    )
    .expect("open controller");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    (router, state)
}

/// Router with one pending-review approval already seeded in the store
/// (issued at `issued_at_ms` with `ttl_ms`). Returns the approval id, its
/// action digest, and its task id.
fn test_router_with_pending_approval(
    ttl_ms: i64,
    issued_at_ms: i64,
) -> (TempDir, Router, ApiServerState, String, String, String) {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let mut svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, false),
    )
    .expect("open controller");
    let summary = svc
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "req-seed-approval".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/seed-approval.txt".into(),
                input_bytes: b"seed approval note".to_vec(),
                priority: 50,
            },
            issued_at_ms,
        )
        .expect("seed goal");
    let proposal = ProposedAction {
        task_id: summary.task_id.clone(),
        attempt_id: "att-seed-1".into(),
        lease_generation: 0,
        scope: "notes.local".into(),
        action_type: ActionType::WriteClassificationArtifact,
        schema_version: ACTION_SCHEMA_VERSION,
        args: WriteArtifactArgs {
            goal_id: summary.goal_id.clone(),
            task_id: summary.task_id.clone(),
            source_ref: "fixtures/seed-approval.txt".into(),
            source_sha256: summary.input_sha256.clone(),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            is_test_fake: true,
        },
        target_path: format!("/tmp/seed/{}/classification.json", summary.task_id),
    };
    let digest = proposal.action_digest_sha256().unwrap();
    let approval_id = svc
        .store_mut()
        .create_pending_review_approval(&proposal, ttl_ms, issued_at_ms)
        .expect("seed approval");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    (tmp, router, state, approval_id, digest, summary.task_id)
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

fn authed_empty(method: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Body::empty())
        .expect("request")
}

#[tokio::test]
async fn tasks_create_and_list_roundtrip() {
    let (_tmp, router, state) = test_router();

    // Unauthenticated list is rejected by the same auth as other /v1 routes.
    let (status, _) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/tasks")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Create an owner task through the executive: queued, with title.
    let (status, created) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/tasks",
            json!({"request_id": "req-task-a", "title": "Classify the Q4 note", "input_text": "Q4 planning note body"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create task: {created}");
    assert_eq!(created["status"], "queued");
    assert_eq!(created["title"], "Classify the Q4 note");
    assert_eq!(created["task_kind"], "classify_note");
    assert_eq!(created["last_event"]["to_status"], "queued");
    assert_eq!(created["required_approval_id"], Value::Null);
    let task_id = created["task_id"].as_str().expect("task_id").to_string();
    let goal_id = created["goal_id"].as_str().expect("goal_id").to_string();

    // Idempotent replay: the same request_id returns the same task.
    let (status, replay) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/tasks",
            json!({"request_id": "req-task-a", "title": "Classify the Q4 note", "input_text": "Q4 planning note body"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "replay: {replay}");
    assert_eq!(replay["task_id"], task_id);

    // A goal_kind the executive cannot run is rejected, not queued to stall.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/tasks",
            json!({"request_id": "req-task-b", "title": "x", "goal_kind": "thread_message", "input_text": "hi"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // List returns it; status filter and pagination narrow it.
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/tasks")).await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["task_id"], task_id);
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/tasks?status=queued")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/tasks?status=completed"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());
    let (status, _) = call(router.clone(), authed_empty("GET", "/v1/tasks?status=bogus")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/tasks?limit=1&offset=1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());

    // Persisted: the store still shows the task queued under its goal.
    let summary = state
        .controller
        .lock()
        .expect("controller mutex")
        .query_goal(&goal_id)
        .expect("query goal");
    assert_eq!(summary.task_id, task_id);
    assert_eq!(summary.task_status, cognitive_contracts::TaskStatus::Queued);
}

#[tokio::test]
async fn commitments_list_snooze_reschedule_cancel_roundtrip() {
    let (_tmp, router, _state) = test_router();

    // Capture + confirm over HTTP to get a real upcoming commitment.
    let (status, item) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/inbox",
            json!({"request": {"request_id": "inb-cmt-a", "raw_text": "Call the dentist next week", "source": "test", "scope": "personal", "url_ref": null, "owner_timezone": "America/Chicago"}, "now_ms": 1_772_300_000_000_i64}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "capture: {item}");
    let inbox_id = item["inbox_id"].as_str().expect("inbox_id").to_string();
    let (status, cmt) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/inbox/confirm",
            json!({"request": {"confirm_request_id": "confirm-cmt-a", "inbox_id": inbox_id, "title": "Call the dentist", "due_local_date": "2026-12-20", "due_at_ms": null, "is_all_day": true, "timezone": "America/Chicago"}, "now_ms": 1_772_300_001_000_i64}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {cmt}");
    assert_eq!(cmt["status"], "upcoming");
    let commitment_id = cmt["commitment_id"].as_str().expect("commitment_id").to_string();
    let due_before = cmt["due_at_ms"].as_i64().expect("due_at_ms");
    let version_before = cmt["version"].as_i64().expect("version");

    // List shows it as upcoming.
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/commitments?status=upcoming"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["commitment_id"], commitment_id);

    // Snooze by 2h: the new deadline is server now + 2h (server time only).
    let before = now_ms();
    let (status, snoozed) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/commitments/{commitment_id}/snooze"),
            json!({"snooze_ms": 7_200_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "snooze: {snoozed}");
    let new_due = snoozed["due_at_ms"].as_i64().expect("due_at_ms");
    assert!(
        new_due >= before + 7_200_000 && new_due <= now_ms() + 7_200_000,
        "due {new_due} is not server-now + 2h"
    );
    assert_ne!(new_due, due_before);
    assert_eq!(snoozed["version"], version_before + 1);

    // Snooze validation: zero duration rejected, unknown id 404.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/commitments/{commitment_id}/snooze"),
            json!({"snooze_ms": 0}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/commitments/cmt-nope/snooze",
            json!({"snooze_ms": 60_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Reschedule by date; a past explicit instant is rejected.
    let (status, resched) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/commitments/{commitment_id}/reschedule"),
            json!({"due_local_date": "2030-01-15"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reschedule: {resched}");
    assert_eq!(resched["due_local_date"], "2030-01-15");
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/commitments/{commitment_id}/reschedule"),
            json!({"due_at_ms": 1_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Cancel: `cancelled` becomes reachable and the list reflects it.
    let (status, cancelled) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/commitments/{commitment_id}/cancel")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel: {cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/commitments?status=cancelled"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["commitment_id"], commitment_id);
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/commitments?status=upcoming"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());

    // Snoozing a cancelled commitment is 422.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/commitments/{commitment_id}/snooze"),
            json!({"snooze_ms": 60_000}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Unauthenticated list is rejected.
    let (status, _) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/commitments")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn impossible_commitment_dates_leave_inbox_and_due_state_intact_after_reopen() {
    let (tmp, router, state) = test_router();
    let captured_at = 1_950_000_000_000_i64;
    let (status, inbox) = call(
        router.clone(),
        authed("POST", "/v1/inbox", json!({
            "request": {
                "request_id": "calendar-capture", "raw_text": "Renew lab permit",
                "source": "test", "scope": "calendar.personal", "owner_timezone": "America/Chicago"
            },
            "now_ms": captured_at
        })),
    ).await;
    assert_eq!(status, StatusCode::OK);
    let confirm = |date: &str, instant| json!({
        "request": {
            "confirm_request_id": "calendar-confirm", "inbox_id": inbox["inbox_id"],
            "title": "Renew lab permit", "due_local_date": date, "due_at_ms": instant,
            "is_all_day": true, "timezone": "America/Chicago"
        },
        "now_ms": captured_at + 1
    });
    for date in ["2031-02-29", "2100-02-29", "2032-09-31", "2032-01-00", "2032-13-01", "2032-02-29-extra"] {
        let (status, error) = call(router.clone(), authed("POST", "/v1/inbox/confirm", confirm(date, None::<i64>))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{date}: {error}");
        assert!(error.to_string().contains("YYYY-MM-DD"));
    }
    drop(router);
    drop(state);
    let (router, state) = reopen_router(&tmp);
    let (_, items) = call(router.clone(), authed_empty("GET", "/v1/inbox")).await;
    assert_eq!(items, json!([inbox]));
    let (_, commitments) = call(router.clone(), authed_empty("GET", "/v1/commitments")).await;
    assert_eq!(commitments, json!([]));

    let valid = confirm("2032-02-29", None);
    let (status, commitment) = call(router.clone(), authed("POST", "/v1/inbox/confirm", valid.clone())).await;
    assert_eq!(status, StatusCode::OK, "{commitment}");
    assert_eq!(commitment["due_local_date"], "2032-02-29");
    assert_eq!(commitment["due_at_ms"], 1_961_679_600_000_i64);
    assert_eq!(commitment["scope"], "calendar.personal");
    let id = commitment["commitment_id"].as_str().unwrap();
    let reschedule = format!("/v1/commitments/{id}/reschedule");
    for explicit_instant in [None, Some(4_000_000_000_000_i64)] {
        let (status, _) = call(router.clone(), authed("POST", &reschedule, json!({
            "due_local_date": "2032-11-31", "due_at_ms": explicit_instant
        }))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, _) = call(router.clone(), authed("POST", "/v1/inbox/confirm",
        confirm("2032-02-30", Some(1_961_679_600_000_i64)))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    drop(router);
    drop(state);

    let (router, _) = reopen_router(&tmp);
    let (status, replay) = call(router.clone(), authed("POST", "/v1/inbox/confirm", valid)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay, commitment);
    let (_, items) = call(router.clone(), authed_empty("GET", "/v1/inbox")).await;
    assert_eq!(items[0]["linked_commitment_id"], id);
    let (_, commitments) = call(router, authed_empty("GET", "/v1/commitments")).await;
    assert_eq!(commitments, json!([commitment]));
}

#[tokio::test]
async fn capability_review_cancellation_matches_direct_route_after_reopen() {
    let (tmp, router, state) = test_router();
    let submit = |key: &str, scope: &str| authed("POST", "/v1/goals", json!({
        "request": {
            "request_id": key, "owner": "owner", "scope": scope, "goal_kind": "classify_note",
            "input_ref": "note:lab", "input_bytes": [76, 97, 98], "priority": 50
        },
        "now_ms": 1_000
    }));
    let (status, review_goal) = call(router.clone(), submit("goal-review-cancel", "notes.local")).await;
    assert_eq!(status, StatusCode::OK, "{review_goal}");
    let (status, direct_goal) = call(router.clone(), submit("goal-direct-cancel", "notes.local")).await;
    assert_eq!(status, StatusCode::OK, "{direct_goal}");
    let (status, other_goal) = call(router.clone(), submit("goal-unrelated", "notes.other")).await;
    assert_eq!(status, StatusCode::OK, "{other_goal}");
    let task_id = review_goal["task_id"].as_str().unwrap();
    let (status, queue) = call(router.clone(), authed_empty("GET", "/v1/review")).await;
    assert_eq!(status, StatusCode::OK);
    let item = queue["items"].as_array().unwrap().iter()
        .find(|item| item["review_id"] == task_id).unwrap();
    let (status, second_queue) = call(router.clone(), authed_empty("GET", "/v1/review")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(second_queue["items"].as_array().unwrap().contains(item));
    let decision = |action: &str, timestamp| json!({
        "decision": {
            "decision_kind": "reroute_or_cancel_task", "task_id": task_id,
            "expected_version": item["version"], "action": action, "decided_by": "owner"
        },
        "now_ms": timestamp
    });
    let mut unauthenticated = authed("POST", "/v1/review/decide", decision("cancel", 2_000));
    unauthenticated.headers_mut().remove("authorization");
    assert_eq!(call(router.clone(), unauthenticated).await.0, StatusCode::UNAUTHORIZED);
    let version = item["version"].as_i64().unwrap();
    let dashboard_cancel = || Request::builder()
        .method("POST")
        .uri("/dashboard/review/decide")
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("host", "127.0.0.1")
        .header("origin", "http://127.0.0.1")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(format!(
            "category=blocked_worker_capability&review_id={task_id}&expected_version={version}&choice=cancel&now_ms=2000"
        )))
        .unwrap();
    let (status, page) = call(router.clone(), dashboard_cancel()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["raw"].as_str().unwrap().contains("committed=true"));
    let direct_id = direct_goal["task_id"].as_str().unwrap();
    let (status, result) = call(router.clone(), authed("POST", &format!("/v1/tasks/{direct_id}/cancel"), json!({
        "reason": "owner cancelled comparable task", "now_ms": 2_500
    }))).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["already_terminal"], false);
    drop(router);
    drop(state);

    let (router, _) = reopen_router(&tmp);
    let (status, page) = call(router.clone(), dashboard_cancel()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["raw"].as_str().unwrap().contains("committed=false"));
    for action in ["cancel", "select_fallback"] {
        let (status, stale) = call(router.clone(), authed("POST", "/v1/review/decide", decision(action, 3_000))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stale["committed"], false);
        assert_eq!(stale["task_status"], "cancelled");
    }
    for before in [&review_goal, &direct_goal] {
        let goal_id = before["goal_id"].as_str().unwrap();
        let (status, goal) = call(router.clone(), authed_empty("GET", &format!("/v1/goals/{goal_id}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(goal["goal_status"], "cancelled");
        assert_eq!(goal["task_status"], "cancelled");
        assert_eq!(goal["attempt_count"], 0);
    }
    let (_, tasks) = call(router.clone(), authed_empty("GET", "/v1/tasks?status=cancelled")).await;
    let task = tasks.as_array().unwrap().iter().find(|task| task["task_id"] == task_id).unwrap();
    assert_eq!(task["version"], version + 1);
    assert_eq!(task["last_event"]["to_status"], "cancelled");
    assert_eq!(task["last_event"]["recorded_at_ms"], 2_000);
    let other_id = other_goal["goal_id"].as_str().unwrap();
    let (_, other_after) = call(router, authed_empty("GET", &format!("/v1/goals/{other_id}"))).await;
    assert_eq!(other_after, other_goal);
}

#[tokio::test]
async fn approvals_list_and_decide_roundtrip() {
    let now = now_ms();
    let (_tmp, router, _state, approval_id, digest, task_id) =
        test_router_with_pending_approval(3_600_000, now);

    // Unauthenticated list is rejected.
    let (status, _) = call(
        router.clone(),
        Request::builder()
            .method("GET")
            .uri("/v1/approvals")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // List: pending contains it (not expired), decided is empty.
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/approvals?state=pending"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["approval_id"], approval_id);
    assert_eq!(list[0]["task_id"], task_id);
    assert_eq!(list[0]["approval_state"], "pending_review");
    assert_eq!(list[0]["is_expired"], false);
    assert_eq!(list[0]["action_digest_sha256"], digest);
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/approvals?state=decided"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());

    // Wrong digest is 403; stale version is 200 committed:false.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/approve"),
            json!({"expected_version": 1, "current_action_digest": "00".repeat(32)}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, stale) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/approve"),
            json!({"expected_version": 99, "current_action_digest": digest}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "stale: {stale}");
    assert_eq!(stale["committed"], false);

    // Approve: persisted, and the task is re-queued (visible in /v1/tasks).
    let (status, decided) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/approve"),
            json!({"expected_version": 1, "current_action_digest": digest}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "approve: {decided}");
    assert_eq!(decided["committed"], true);
    assert_eq!(decided["approval_state"], "approved");
    assert_eq!(decided["review_version"], 2);
    assert_eq!(decided["task_status"], "queued");
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/tasks?status=queued")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().iter().any(|t| t["task_id"] == task_id));

    // Deciding the same approval again is 422 (already decided).
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/approve"),
            json!({"expected_version": 2, "current_action_digest": digest}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Unknown approval is 404.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/approvals/appr-nope/approve",
            json!({"current_action_digest": digest}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn approvals_defer_keeps_pending_then_reject_cancels_task() {
    let now = now_ms();
    let (_tmp, router, _state, approval_id, digest, task_id) =
        test_router_with_pending_approval(3_600_000, now);

    // Defer: still pending, version bumped, task still awaiting approval.
    let (status, deferred) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/defer"),
            json!({"expected_version": 1}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "defer: {deferred}");
    assert_eq!(deferred["committed"], true);
    assert_eq!(deferred["approval_state"], "pending_review");
    assert_eq!(deferred["review_version"], 2);
    assert_eq!(deferred["task_status"], "awaiting_approval");
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/approvals?state=pending"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/tasks?status=awaiting_approval"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().iter().any(|t| t["task_id"] == task_id));

    // Reject with the bumped version: task cancelled (persisted).
    let (status, rejected) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/reject"),
            json!({"expected_version": 2}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reject: {rejected}");
    assert_eq!(rejected["committed"], true);
    assert_eq!(rejected["approval_state"], "rejected");
    assert_eq!(rejected["task_status"], "cancelled");
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/tasks?status=cancelled"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().iter().any(|t| t["task_id"] == task_id));
    let _ = digest;
}

#[tokio::test]
async fn approvals_expired_are_rejected() {
    let now = now_ms();
    // Issued 10 minutes ago with a 5-minute TTL: already expired by
    // server time before any decision is attempted.
    let (_tmp, router, _state, approval_id, digest, _task_id) =
        test_router_with_pending_approval(300_000, now - 600_000);

    // The list flags it expired.
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/approvals?state=pending"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["is_expired"], true);

    // Approve and defer are both 403 on the stale approval.
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/approve"),
            json!({"current_action_digest": digest}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        router.clone(),
        authed(
            "POST",
            &format!("/v1/approvals/{approval_id}/defer"),
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
