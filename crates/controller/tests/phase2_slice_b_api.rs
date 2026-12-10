//! Phase 2 slice B journey tests (HTTP level, no inference):
//! GET /v1/notifications + POST /v1/notifications/{id}/read, and
//! GET /v1/search over FTS5 (message bodies, commitments, tasks,
//! artifacts, memory facts, ranking, scope enforcement, archived
//! exclusion, trigger sync, and the pre-v17 LIKE fallback).
//! Uses throwaway SQLite DBs and the real router + auth middleware;
//! asserted outcomes are re-read through the list/search endpoints
//! (persisted state), not just status codes.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_memory::{DurableStore, MemoryEntryInput};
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

/// Router with slice-B fixtures seeded in the store: two notifications
/// (one delivered, one deferred by quiet hours), a personal thread whose
/// *body* (not title) holds a unique phrase, a work-scope thread holding
/// a different unique phrase, two rank-test artifacts, and a memory fact.
fn test_router_seeded() -> (TempDir, Router, ApiServerState, String, String) {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let mut svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), false),
    )
    .expect("open controller");
    let now = now_ms();
    let delivered = svc
        .store_mut()
        .enqueue_notification(
            "personal",
            "Dentist reminder",
            "Appointment tomorrow at 09:00",
            14,
            None,
            now,
        )
        .expect("seed delivered notification");
    let deferred = svc
        .store_mut()
        .enqueue_notification("personal", "Late ping", "Quiet-hours body", 23, Some((22, 7)), now)
        .expect("seed deferred notification");
    svc.store_mut()
        .create_thread("thr-b", "personal", "Weekly planning", "model-x", now)
        .expect("seed thread");
    svc.store_mut()
        .append_thread_message(
            "thr-b",
            "owner",
            "Owner note about quokka banana orchid migration",
            None,
            now,
        )
        .expect("seed message");
    svc.store_mut()
        .create_thread("thr-work", "work", "Zebra planning", "model-x", now)
        .expect("seed work thread");
    svc.store_mut()
        .append_thread_message(
            "thr-work",
            "owner",
            "Notes on zebra mongoose falcon migration",
            None,
            now,
        )
        .expect("seed work message");
    svc.store_mut()
        .save_workspace_artifact(
            "art-rank-a",
            "personal",
            "Rank A",
            "markdown",
            "quokka banana quokka banana",
            now,
        )
        .expect("seed rank artifact A");
    svc.store_mut()
        .save_workspace_artifact(
            "art-rank-b",
            "personal",
            "Rank B",
            "markdown",
            "quokka only here",
            now,
        )
        .expect("seed rank artifact B");
    svc.store_mut()
        .save_workspace_artifact(
            "art-b",
            "personal",
            "Artichoke notes",
            "markdown",
            "Artichoke quiche recipe artichoke",
            now,
        )
        .expect("seed artichoke artifact");
    svc.store_mut()
        .insert_memory(
            &MemoryEntryInput {
                record_id: "mem-b".into(),
                memory_class: "semantic".into(),
                scope: "personal".into(),
                sensitivity: "personal".into(),
                source_kind: "owner_confirmed".into(),
                source_ref: "test".into(),
                statement: "The owner prefers artichoke pizza".into(),
                confidence_bp: 9000,
                valid_from_ms: now,
                expires_at_ms: None,
            },
            now,
        )
        .expect("seed memory fact");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    (tmp, router, state, delivered.notification_id, deferred.notification_id)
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

fn unauthed(method: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request")
}

fn hit<'a>(list: &'a Value, kind: &str, id: &str) -> Option<&'a Value> {
    list.as_array()
        .unwrap()
        .iter()
        .find(|h| h["entity_kind"] == kind && h["entity_id"] == id)
}

#[tokio::test]
async fn notifications_list_and_read_roundtrip() {
    let (_tmp, router, _state, delivered_id, deferred_id) = test_router_seeded();

    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/notifications")).await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 2);
    // Newest first is not time-ordered here (same ms), but both rows are
    // present with unread state and the deferred row keeps its status.
    let delivered = list
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["notification_id"] == delivered_id)
        .expect("delivered row");
    assert_eq!(delivered["status"], "delivered");
    assert_eq!(delivered["read"], false);
    assert_eq!(delivered["title"], "Dentist reminder");
    assert!(delivered["acked_at_ms"].is_null());
    let deferred = list
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["notification_id"] == deferred_id)
        .expect("deferred row");
    assert_eq!(deferred["status"], "deferred_quiet_hours");
    assert_eq!(deferred["read"], false);

    // Read (acknowledge) persists: re-list shows read=true + acked_at_ms.
    let before = now_ms();
    let (status, read) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/notifications/{delivered_id}/read")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "read: {read}");
    assert_eq!(read["notification_id"], delivered_id);
    assert_eq!(read["status"], "acknowledged");
    assert_eq!(read["read"], true);
    let acked = read["acked_at_ms"].as_i64().expect("acked_at_ms");
    assert!(acked >= before && acked <= now_ms(), "acked_at_ms {acked} is not server now");
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/notifications")).await;
    assert_eq!(status, StatusCode::OK, "re-list: {list}");
    let again = list
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["notification_id"] == delivered_id)
        .expect("delivered row after read");
    assert_eq!(again["read"], true);
    assert_eq!(again["status"], "acknowledged");
    assert_eq!(again["acked_at_ms"], acked);

    // Unknown id 404s; missing auth 401s (list and read alike).
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", "/v1/notifications/notif-does-not-exist/read"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(router.clone(), unauthed("GET", "/v1/notifications")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        router.clone(),
        unauthed("POST", &format!("/v1/notifications/{deferred_id}/read")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn search_fts_message_body_returns_thread() {
    let (_tmp, router, _state, _, _) = test_router_seeded();

    // The phrase lives only in a message body, never in the thread title.
    let (status, hits) = call(
        router.clone(),
        authed_empty(
            "GET",
            "/v1/search?q=quokka%20banana%20orchid&scopes=personal",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "search: {hits}");
    let thread = hit(&hits, "thread", "thr-b").expect("thread hit for body-only phrase");
    assert_eq!(thread["scope"], "personal");
    assert!(
        thread["snippet"].as_str().unwrap().contains("quokka banana orchid"),
        "snippet carries the matching message body: {}",
        thread["snippet"]
    );

    // Title search still works on the same endpoint.
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=planning&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "title search: {hits}");
    assert!(hit(&hits, "thread", "thr-b").is_some());

    // Empty and unknown queries return an empty list, not an error.
    let (status, hits) =
        call(router.clone(), authed_empty("GET", "/v1/search?q=&scopes=personal")).await;
    assert_eq!(status, StatusCode::OK, "empty search: {hits}");
    assert_eq!(hits.as_array().unwrap().len(), 0);
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=zzzznothinghere&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "unknown search: {hits}");
    assert_eq!(hits.as_array().unwrap().len(), 0);

    // Search requires auth.
    let (status, _) = call(
        router.clone(),
        unauthed("GET", "/v1/search?q=quokka&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn search_fts_covers_commitments_tasks_artifacts_memory_and_goals() {
    let (_tmp, router, _state, _, _) = test_router_seeded();

    // Commitment over HTTP (capture + confirm), title holds "falconry".
    let (status, item) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/inbox",
            json!({"request": {"request_id": "inb-b-falconry", "raw_text": "Pay the falconry club invoice", "source": "test", "scope": "personal", "url_ref": null, "owner_timezone": "America/Chicago"}, "now_ms": 1_772_300_000_000_i64}),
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
            json!({"request": {"confirm_request_id": "confirm-b-falconry", "inbox_id": inbox_id, "title": "Pay the falconry club invoice", "due_local_date": "2026-12-20", "due_at_ms": null, "is_all_day": true, "timezone": "America/Chicago"}, "now_ms": 1_772_300_001_000_i64}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {cmt}");
    let commitment_id = cmt["commitment_id"].as_str().expect("commitment_id").to_string();

    // Task + goal via the task API; input_ref holds "mongoose".
    let (status, task) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/tasks",
            json!({"request_id": "req-b-mongoose", "title": "Mongoose task", "input_text": "Review the mongoose ledger", "input_ref": "mongoose ledger review", "scope": "personal"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create task: {task}");
    let task_id = task["task_id"].as_str().expect("task_id").to_string();

    // Artifact + memory fact holding "artichoke" (seeded in the router).
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=falconry&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "falconry search: {hits}");
    assert!(
        hit(&hits, "commitment", &commitment_id).is_some(),
        "commitment hit missing: {hits}"
    );
    assert!(
        hits.as_array().unwrap().iter().any(|h| h["entity_kind"] == "inbox"),
        "inbox hit missing: {hits}"
    );

    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=mongoose&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mongoose search: {hits}");
    assert!(hit(&hits, "task", &task_id).is_some(), "task hit missing: {hits}");
    assert!(
        hits.as_array().unwrap().iter().any(|h| h["entity_kind"] == "goal"),
        "goal hit missing: {hits}"
    );

    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=artichoke&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "artichoke search: {hits}");
    assert!(
        hits.as_array().unwrap().iter().any(|h| h["entity_kind"] == "artifact"),
        "artifact hit missing: {hits}"
    );
    assert!(
        hit(&hits, "memory", "mem-b").is_some(),
        "memory hit missing: {hits}"
    );
}

#[tokio::test]
async fn search_fts_ranking_prefers_both_terms() {
    let (_tmp, router, _state, _, _) = test_router_seeded();
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=quokka%20banana&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ranking search: {hits}");
    let artifacts: Vec<&Value> = hits
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["entity_kind"] == "artifact")
        .collect();
    let pos_a = artifacts
        .iter()
        .position(|h| h["entity_id"] == "art-rank-a")
        .expect("rank A present");
    let pos_b = artifacts
        .iter()
        .position(|h| h["entity_id"] == "art-rank-b")
        .expect("rank B present");
    assert!(
        pos_a < pos_b,
        "both-term artifact must rank before one-term artifact: {hits}"
    );
}

#[tokio::test]
async fn search_fts_scope_enforcement() {
    let (_tmp, router, _state, _, _) = test_router_seeded();

    // "zebra" lives only in the work-scope thread: invisible to personal.
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=zebra&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "personal zebra: {hits}");
    assert_eq!(hits.as_array().unwrap().len(), 0);
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=zebra&scopes=work"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "work zebra: {hits}");
    assert!(hit(&hits, "thread", "thr-work").is_some());

    // Every hit under personal scopes carries a personal scope.
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=quokka&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "personal quokka: {hits}");
    assert!(!hits.as_array().unwrap().is_empty());
    assert!(hits.as_array().unwrap().iter().all(|h| h["scope"] == "personal"));
    assert!(!hits.as_array().unwrap().iter().any(|h| h["entity_id"] == "thr-work"));
}

#[tokio::test]
async fn search_fts_archived_threads_excluded_and_triggers_stay_in_sync() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox = tmp.path().join("sandbox");
    let mut svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), false),
    )
    .expect("open controller");
    let now = now_ms();
    svc.store_mut()
        .create_thread("thr-sync", "personal", "Weekly planning", "model-x", now)
        .expect("seed thread");
    svc.store_mut()
        .append_thread_message("thr-sync", "owner", "Body about quokka sync", None, now)
        .expect("seed message");
    svc.store_mut()
        .save_workspace_artifact(
            "art-sync",
            "personal",
            "Sync notes",
            "markdown",
            "Body mentions artichoke sync",
            now,
        )
        .expect("seed artifact");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());

    // Rename: old title leaves the index, new title enters it.
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=planning&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "before rename: {hits}");
    assert!(hit(&hits, "thread", "thr-sync").is_some());
    // Rename + artifact re-save through a fresh store handle on the same DB.
    drop(router);
    let mut store = DurableStore::open(&db_path).expect("reopen store");
    store
        .rename_thread("thr-sync", "Zanzibar weekly", now)
        .expect("rename thread");
    store
        .save_workspace_artifact(
            "art-sync",
            "personal",
            "Sync notes",
            "markdown",
            "No marker here",
            now,
        )
        .expect("re-save artifact without marker");
    drop(store);
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), false),
    )
    .expect("reopen controller");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());

    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=planning&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "after rename: {hits}");
    assert!(hit(&hits, "thread", "thr-sync").is_none(), "old title must leave the index");
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=zanzibar&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "new title: {hits}");
    assert!(hit(&hits, "thread", "thr-sync").is_some());
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=artichoke&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "after re-save: {hits}");
    assert!(hit(&hits, "artifact", "art-sync").is_none(), "old content must leave the index");

    // Archive hides the thread; delete removes it entirely.
    let mut store = DurableStore::open(&db_path).expect("reopen store 2");
    store
        .archive_thread("thr-sync", true, now)
        .expect("archive thread");
    drop(store);
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), false),
    )
    .expect("reopen controller 2");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=quokka&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "archived: {hits}");
    assert!(hit(&hits, "thread", "thr-sync").is_none(), "archived thread must not surface");
    let mut store = DurableStore::open(&db_path).expect("reopen store 3");
    store.delete_thread("thr-sync").expect("delete thread");
    drop(store);
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), false),
    )
    .expect("reopen controller 3");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    let (status, hits) = call(
        router.clone(),
        authed_empty("GET", "/v1/search?q=zanzibar&scopes=personal"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "deleted: {hits}");
    assert!(hit(&hits, "thread", "thr-sync").is_none(), "deleted thread must not surface");
}

#[test]
fn search_like_fallback_on_pre_v17_store_and_backfill_on_upgrade() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("v16.db");
    let now = now_ms();
    {
        let mut store = DurableStore::open_up_to_version(&db_path, 16).expect("open v16");
        assert_eq!(store.current_schema_version().expect("v16 schema"), 16);
        store
            .save_workspace_artifact(
                "art-v16",
                "personal",
                "Legacy notes",
                "markdown",
                "Body mentions quokka legacy",
                now,
            )
            .expect("seed artifact at v16");
        store
            .create_thread("thr-v16", "personal", "Legacy planning", "model-x", now)
            .expect("seed thread at v16");
        // No FTS tables yet: the legacy LIKE search still finds both rows.
        let hits = store.universal_search(&["personal"], "quokka", 10).expect("v16 search");
        assert!(
            hits.iter().any(|h| h.entity_kind == "artifact" && h.entity_id == "art-v16"),
            "v16 artifact: {hits:?}"
        );
        let hits = store.universal_search(&["personal"], "Legacy", 10).expect("v16 search 2");
        assert!(
            hits.iter().any(|h| h.entity_kind == "thread" && h.entity_id == "thr-v16"),
            "v16 thread: {hits:?}"
        );
    }
    // Reopen at latest (v17): the migration backfills the FTS indexes, so
    // the pre-migration rows are searchable through the FTS path too.
    let store = DurableStore::open(&db_path).expect("upgrade to v17");
    assert_eq!(store.current_schema_version().expect("v17 schema"), 17);
    let hits = store.universal_search(&["personal"], "quokka", 10).expect("v17 search");
    assert!(
        hits.iter().any(|h| h.entity_kind == "artifact" && h.entity_id == "art-v16"),
        "v17 artifact: {hits:?}"
    );
    let hits = store.universal_search(&["personal"], "Legacy", 10).expect("v17 search 2");
    assert!(
        hits.iter().any(|h| h.entity_kind == "thread" && h.entity_id == "thr-v16"),
        "v17 thread: {hits:?}"
    );
}
