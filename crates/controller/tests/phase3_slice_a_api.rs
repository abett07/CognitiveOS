//! Phase 3 slice A journey tests (HTTP level, no inference):
//! routines + responsibilities lifecycle, notifications dismiss, and
//! `Automate` mode creating a routine draft only.
//! Uses throwaway SQLite DBs and the real router + auth middleware;
//! asserted outcomes are re-read through the endpoints (persisted state),
//! not just status codes.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use cognitive_api::{build_authenticated_router, ApiServerState};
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

/// Router with slice-A fixtures seeded in the store: two notifications (one
/// delivered, one deferred by quiet hours) and a personal thread for the
/// `Automate` draft path.
fn test_router_seeded() -> (TempDir, Router, String, String) {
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
        .create_thread("thr-auto", "personal", "Automation thread", "model-x", now)
        .expect("seed thread");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state);
    (tmp, router, delivered.notification_id, deferred.notification_id)
}

fn test_router() -> (TempDir, Router) {
    let (tmp, router, _, _) = test_router_seeded();
    (tmp, router)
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

/// A complete, unambiguous routine definition (six-point confirmation).
fn routine_def() -> Value {
    json!({
        "title": "Weekday briefing",
        "objective": "Draft a weekday morning briefing from memory and inbox",
        "scope": "personal",
        "trigger": {"kind": "schedule", "schedule": "30 8 * * 1-5", "timezone": "America/Chicago"},
        "allowed_sources": ["memory", "inbox"],
        "approval_boundary": "read-only: draft only, never send; ask first for anything else",
        "expected_output": "a markdown briefing artifact",
        "budget": {"max_runs_per_day": 10, "max_minutes_per_run": 30, "max_actions_per_run": 20},
        "success_condition": "briefing draft saved",
        "stop_condition": "stop after 3 consecutive source failures",
        "stale_data_policy": "fail",
        "missed_execution_policy": "report",
        "requires_approval_for": ["send"]
    })
}

fn routine_def_with(patch: Value) -> Value {
    let mut def = routine_def();
    for (key, value) in patch.as_object().unwrap() {
        def[key] = value.clone();
    }
    def
}

#[tokio::test]
async fn stale_definition_edits_are_rejected_after_controller_reopen() {
    let (tmp, router) = test_router();
    let mut paths = Vec::new();
    for (collection, id_field) in [
        ("/v1/routines", "routine_id"),
        ("/v1/responsibilities", "responsibility_id"),
    ] {
        let (status, created) = call(router.clone(), authed("POST", collection, routine_def())).await;
        assert_eq!(status, StatusCode::OK, "{created}");
        let path = format!("{collection}/{}", created[id_field].as_str().unwrap());
        let edit = format!("{path}?expected_version=1");
        let (status, saved) = call(
            router.clone(),
            authed(
                "PUT",
                &edit,
                routine_def_with(json!({"title": "Saved by first tab"})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["version"], 2);
        paths.push(path);
    }

    drop(router);
    let svc = ControllerService::open(
        &tmp.path().join("controller.db"),
        PolicyConfig::strict_local_slice(tmp.path().join("sandbox"), false),
    )
    .unwrap();
    let router = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    for path in paths {
        let edit = format!("{path}?expected_version=1");
        let stale = routine_def_with(json!({
            "title": "Stale tab",
            "scope": "work",
            "approval_boundary": "A different approval boundary",
        }));
        let (status, error) = call(router.clone(), authed("PUT", &edit, stale)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert!(error
            .to_string()
            .contains("expected version 1, current version 2"));

        let (status, history) =
            call(router.clone(), authed_empty("GET", &format!("{path}/versions"))).await;
        assert_eq!(status, StatusCode::OK, "{history}");
        let history = history.as_array().unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0]["version"], 2);
        assert_eq!(history[0]["snapshot"]["title"], "Saved by first tab");
        assert_eq!(history[0]["snapshot"]["scope"], routine_def()["scope"]);
        assert_eq!(
            history[0]["snapshot"]["approval_boundary"],
            routine_def()["approval_boundary"]
        );
        assert_eq!(history[1]["version"], 1);
        assert_eq!(history[1]["snapshot"]["title"], routine_def()["title"]);
    }
}

#[tokio::test]
async fn routines_full_lifecycle_persists() {
    let (_tmp, router) = test_router();

    // Create: born draft, version 1, complete, next run computed.
    let (status, created) = call(
        router.clone(),
        authed("POST", "/v1/routines", routine_def()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    let id = created["routine_id"].as_str().expect("routine_id").to_string();
    assert_eq!(created["state"], "draft");
    assert_eq!(created["version"], 1);
    assert_eq!(created["definition_complete"], true);
    assert_eq!(created["fixture_test_passed"], false);
    assert_eq!(created["stale_data_policy"], "fail");
    assert_eq!(created["missed_execution_policy"], "report");
    let next_run = created["next_run_ms"].as_i64().expect("next_run_ms");
    assert!(next_run > now_ms(), "next run {next_run} must be in the future");
    assert!(created["validation_notes"].as_array().unwrap().is_empty());

    // Unauthenticated list is refused.
    let (status, _) = call(router.clone(), unauthed("GET", "/v1/routines")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Dry-run validate: valid, no state change.
    let (status, report) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/validate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "validate: {report}");
    assert_eq!(report["valid"], true);
    assert!(report["validation_errors"].as_array().unwrap().is_empty());
    assert_eq!(report["checklist"].as_array().unwrap().len(), 5);
    assert!(report["checklist"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["passed"] == true));
    assert_eq!(report["next_run_ms"], next_run);
    let (status, again) = call(router.clone(), authed_empty("GET", &format!("/v1/routines/{id}"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["state"], "draft");

    // Fixture test: full pass moves draft -> tested and records a run.
    let (status, test) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "test: {test}");
    assert_eq!(test["passed"], true);
    assert_eq!(test["routine"]["state"], "tested");
    assert_eq!(test["routine"]["fixture_test_passed"], true);
    assert!(test["routine"]["fixture_tested_at_ms"].is_number());
    assert_eq!(test["run"]["trigger"], "fixture_test");
    assert_eq!(test["run"]["state"], "succeeded");
    assert_eq!(test["run"]["checklist"].as_array().unwrap().len(), 5);

    // Activate: tested -> scheduled, explicit owner action.
    let (status, activated) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "activate: {activated}");
    assert_eq!(activated["state"], "scheduled");
    assert!(activated["next_run_ms"].as_i64().unwrap() > now_ms());

    // Pause remembers where it came from; resume restores it.
    let (status, paused) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/pause")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "pause: {paused}");
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["paused_from"], "scheduled");
    let (status, resumed) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/resume")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "resume: {resumed}");
    assert_eq!(resumed["state"], "scheduled");
    assert!(resumed["paused_from"].is_null());

    // Run-now records a queued manual run; the routine stays scheduled.
    let (status, run) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "run-now: {run}");
    assert_eq!(run["trigger"], "manual");
    assert_eq!(run["state"], "queued");
    assert!(run["outcome_note"]
        .as_str()
        .unwrap()
        .contains("manual occurrences have no execution grant"));
    let manual_run_id = run["run_id"].as_str().unwrap().to_string();
    let (status, runs) = call(
        router.clone(),
        authed_empty("GET", &format!("/v1/routines/{id}/runs")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "runs: {runs}");
    assert_eq!(runs.as_array().unwrap().len(), 2, "fixture run + manual run");
    assert!(runs
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["trigger"] == "fixture_test" && r["state"] == "succeeded"));
    assert!(runs
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["trigger"] == "manual" && r["state"] == "queued"));

    // Cancel the queued run; a second cancel and cancelling the succeeded
    // fixture run are both refused.
    let (status, cancelled) = call(
        router.clone(),
        authed_empty(
            "POST",
            &format!("/v1/routines/{id}/runs/{manual_run_id}/cancel"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel: {cancelled}");
    assert_eq!(cancelled["state"], "cancelled");
    assert!(cancelled["finished_at_ms"].is_number());
    let (status, err) = call(
        router.clone(),
        authed_empty(
            "POST",
            &format!("/v1/routines/{id}/runs/{manual_run_id}/cancel"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "re-cancel: {err}");
    let fixture_run_id = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["trigger"] == "fixture_test")
        .unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, err) = call(
        router.clone(),
        authed_empty(
            "POST",
            &format!("/v1/routines/{id}/runs/{fixture_run_id}/cancel"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "cancel succeeded: {err}");

    // Edit: new version, back to draft, prior version retained.
    let edited = routine_def_with(json!({
        "objective": "Draft a weekday morning briefing from memory, inbox, and goals",
        "allowed_sources": ["memory", "inbox", "goals"],
    }));
    let (status, updated) = call(
        router.clone(),
        authed("PUT", &format!("/v1/routines/{id}"), edited),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "edit: {updated}");
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["state"], "draft");
    assert_eq!(updated["fixture_test_passed"], false);
    assert_eq!(
        updated["objective"],
        "Draft a weekday morning briefing from memory, inbox, and goals"
    );
    let (status, versions) = call(
        router.clone(),
        authed_empty("GET", &format!("/v1/routines/{id}/versions")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "versions: {versions}");
    assert_eq!(versions.as_array().unwrap().len(), 2);
    let v1 = versions
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == 1)
        .expect("v1 snapshot");
    assert_eq!(
        v1["snapshot"]["objective"],
        "Draft a weekday morning briefing from memory and inbox"
    );
    let v2 = versions
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == 2)
        .expect("v2 snapshot");
    assert_eq!(
        v2["snapshot"]["objective"],
        "Draft a weekday morning briefing from memory, inbox, and goals"
    );

    // Re-test + re-activate after the edit, then disable and delete.
    let (status, test2) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-test: {test2}");
    assert_eq!(test2["passed"], true);
    let (status, activated2) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-activate: {activated2}");
    assert_eq!(activated2["state"], "scheduled");
    let (status, disabled) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/disable")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disable: {disabled}");
    assert_eq!(disabled["state"], "disabled");
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "activate disabled: {err}");
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "run-now disabled: {err}");

    // Delete: soft, with a receipt; versions + runs retained.
    let (status, receipt) = call(
        router.clone(),
        authed_empty("DELETE", &format!("/v1/routines/{id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "delete: {receipt}");
    assert_eq!(receipt["record_id"], id);
    assert_eq!(receipt["kind"], "routine");
    assert_eq!(receipt["versions_retained"], 2);
    assert_eq!(receipt["runs_retained"], 3);
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/routines")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty(), "deleted excluded from list");
    let (status, list) = call(
        router.clone(),
        authed_empty("GET", "/v1/routines?state=deleted"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, got) = call(router.clone(), authed_empty("GET", &format!("/v1/routines/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "get deleted: {got}");
    assert_eq!(got["state"], "deleted");
    let (status, err) = call(
        router.clone(),
        authed_empty("DELETE", &format!("/v1/routines/{id}")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "re-delete: {err}");

    // Unknown routine 404s.
    let (status, _) = call(
        router.clone(),
        authed_empty("GET", "/v1/routines/routine-does-not-exist"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn routine_create_rejects_incomplete_and_ambiguous() {
    let (_tmp, router) = test_router();

    // Each case is missing or ambiguous in exactly one way; each must be
    // rejected with a 422 naming the gap, and must persist nothing.
    let cases: Vec<(Value, &str)> = vec![
        (routine_def_with(json!({"objective": "   "})), "objective"),
        (routine_def_with(json!({"trigger": null})), "trigger"),
        (
            routine_def_with(json!({"trigger": {"kind": "schedule", "schedule": "61 9 * * *", "timezone": "UTC"}})),
            "does not parse",
        ),
        (
            routine_def_with(json!({"trigger": {"kind": "schedule", "schedule": "0 9 * * *", "timezone": "Mars/Olympus"}})),
            "unknown",
        ),
        (
            routine_def_with(json!({"trigger": {"kind": "schedule", "schedule": "0 0 30 2 *", "timezone": "UTC"}})),
            "no upcoming run",
        ),
        (
            routine_def_with(json!({"trigger": {"kind": "event", "source": "inbox", "event": ""}})),
            "event name",
        ),
        (
            routine_def_with(json!({"trigger": {"kind": "event", "source": "telepathy", "event": "new"}})),
            "not a known source",
        ),
        (routine_def_with(json!({"allowed_sources": []})), "allowed_sources"),
        (
            routine_def_with(json!({"allowed_sources": ["memory", "telepathy"]})),
            "unknown source",
        ),
        (routine_def_with(json!({"approval_boundary": null})), "approval_boundary"),
        (routine_def_with(json!({"expected_output": null})), "expected_output"),
        (routine_def_with(json!({"success_condition": null})), "success_condition"),
        (routine_def_with(json!({"stop_condition": null})), "stop_condition"),
        (routine_def_with(json!({"stale_data_policy": "yolo"})), "stale_data_policy"),
        (
            routine_def_with(json!({"missed_execution_policy": "yolo"})),
            "missed_execution_policy",
        ),
        (
            routine_def_with(json!({"requires_approval_for": ["teleport"]})),
            "unknown action",
        ),
        (
            routine_def_with(json!({"budget": {"max_runs_per_day": 0, "max_minutes_per_run": 30, "max_actions_per_run": 20}})),
            "max_runs_per_day",
        ),
    ];
    for (def, needle) in cases {
        let (status, err) = call(router.clone(), authed("POST", "/v1/routines", def)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "expected 422: {err}");
        assert!(
            err["error"].to_string().contains(needle),
            "error should name '{needle}': {err}"
        );
    }
    // Nothing was persisted and nothing auto-activated.
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/routines")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty(), "rejected creates persist nothing");
}

#[tokio::test]
async fn routine_activate_requires_tested_and_fixture_failure_is_recorded() {
    let (_tmp, router) = test_router();

    // `calendar` is a known source, so create succeeds -- but the bounded
    // fixture cannot supply it, so the fixture test must fail honestly.
    let (status, created) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/routines",
            routine_def_with(json!({"allowed_sources": ["memory", "calendar"]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    let id = created["routine_id"].as_str().unwrap().to_string();

    // Activation straight from draft is refused.
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "activate draft: {err}");

    // Fixture test fails, stays draft, and the failed run is recorded.
    let (status, test) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "test: {test}");
    assert_eq!(test["passed"], false);
    assert_eq!(test["routine"]["state"], "draft");
    assert_eq!(test["run"]["state"], "failed");
    let inputs = test["run"]["checklist"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "inputs_current")
        .expect("inputs_current item");
    assert_eq!(inputs["passed"], false);
    assert!(inputs["note"].as_str().unwrap().contains("calendar"));

    // Still cannot activate after a failed test.
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "activate untested: {err}");

    // Fix the definition via edit (new version, still draft), then the
    // fixture test passes and activation succeeds.
    let (status, updated) = call(
        router.clone(),
        authed(
            "PUT",
            &format!("/v1/routines/{id}"),
            routine_def_with(json!({"allowed_sources": ["memory"]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "edit: {updated}");
    assert_eq!(updated["version"], 2);
    let (status, test) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-test: {test}");
    assert_eq!(test["passed"], true);
    let (status, activated) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "activate: {activated}");
    assert_eq!(activated["state"], "scheduled");
    let (status, run) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "run-now: {run}");
    assert_eq!(run["state"], "queued");
}

#[tokio::test]
async fn routine_policies_are_recorded_with_defaults() {
    let (_tmp, router) = test_router();

    // Omitting both policies and the budget applies the honest defaults:
    // fail-and-report, never silently use stale data or catch up.
    let mut def = routine_def();
    def.as_object_mut().unwrap().remove("stale_data_policy");
    def.as_object_mut().unwrap().remove("missed_execution_policy");
    def.as_object_mut().unwrap().remove("budget");
    def.as_object_mut().unwrap().remove("owner");
    let (status, created) = call(router.clone(), authed("POST", "/v1/routines", def)).await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    assert_eq!(created["stale_data_policy"], "fail");
    assert_eq!(created["missed_execution_policy"], "report");
    assert_eq!(created["owner"], "owner");
    assert_eq!(created["budget"]["max_runs_per_day"], 10);
    assert_eq!(created["budget"]["max_minutes_per_run"], 30);
    assert_eq!(created["budget"]["max_actions_per_run"], 20);

    // Explicit non-default policies are stored as given.
    let (status, created) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/routines",
            routine_def_with(json!({"stale_data_policy": "use_stale_labelled", "missed_execution_policy": "catch_up"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    assert_eq!(created["stale_data_policy"], "use_stale_labelled");
    assert_eq!(created["missed_execution_policy"], "catch_up");
}

#[tokio::test]
async fn routine_next_run_uses_schedule_and_timezone() {
    let (_tmp, router) = test_router();

    // 08:30 UTC daily: the next run is always at 08:30 UTC, whatever day.
    let (status, created) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/routines",
            routine_def_with(json!({"trigger": {"kind": "schedule", "schedule": "30 8 * * *", "timezone": "UTC"}})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    let next_run = created["next_run_ms"].as_i64().expect("next_run_ms");
    assert!(next_run > now_ms());
    assert_eq!(next_run % 86_400_000, 30_600_000, "08:30 UTC, got {next_run}");
    let id = created["routine_id"].as_str().unwrap().to_string();

    // Validate reports the same upcoming run.
    let (status, report) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/validate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "validate: {report}");
    assert_eq!(report["next_run_ms"], next_run);

    // Event triggers have no next run.
    let (status, created) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/routines",
            routine_def_with(json!({"trigger": {"kind": "event", "source": "inbox", "event": "new_message", "filter": "from:dot"}})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create event: {created}");
    assert!(created["next_run_ms"].is_null());
}

#[tokio::test]
async fn routine_run_now_requires_scheduled() {
    let (_tmp, router) = test_router();

    let (status, created) = call(router.clone(), authed("POST", "/v1/routines", routine_def())).await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    let id = created["routine_id"].as_str().unwrap().to_string();

    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "run-now draft: {err}");
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "run-now tested: {err}");
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, run) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "run-now scheduled: {run}");
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/pause")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "run-now paused: {err}");
}

#[tokio::test]
async fn responsibilities_lifecycle_no_execution() {
    let (_tmp, router) = test_router();

    // Create: born draft, execution explicitly not wired.
    let (status, created) = call(
        router.clone(),
        authed("POST", "/v1/responsibilities", routine_def()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create: {created}");
    let id = created["responsibility_id"].as_str().expect("id").to_string();
    assert_eq!(created["state"], "draft");
    assert_eq!(created["version"], 1);
    assert_eq!(created["execution_wired"], false);
    assert!(created["next_run_ms"].is_number());

    // Validate is a dry run; activation records active and still wires
    // nothing.
    let (status, report) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/validate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "validate: {report}");
    assert_eq!(report["valid"], true);
    assert_eq!(report["kind"], "responsibility");
    let (status, active) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "activate: {active}");
    assert_eq!(active["state"], "active");
    assert_eq!(active["execution_wired"], false);

    // Pause / resume.
    let (status, paused) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/pause")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "pause: {paused}");
    assert_eq!(paused["state"], "paused");
    let (status, resumed) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/resume")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "resume: {resumed}");
    assert_eq!(resumed["state"], "active");

    // No execution surface exists for responsibilities: no fixture test,
    // no run-now, no runs list.
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no test endpoint for responsibilities");
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/run-now")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no run-now for responsibilities");

    // Complete, then edit (new version, back to draft), re-activate,
    // disable, delete with a receipt.
    let (status, completed) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/complete")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "complete: {completed}");
    assert_eq!(completed["state"], "completed");
    let (status, updated) = call(
        router.clone(),
        authed(
            "PUT",
            &format!("/v1/responsibilities/{id}"),
            routine_def_with(json!({"objective": "Keep the weekly review current"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "edit: {updated}");
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["state"], "draft");
    let (status, versions) = call(
        router.clone(),
        authed_empty("GET", &format!("/v1/responsibilities/{id}/versions")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "versions: {versions}");
    assert_eq!(versions.as_array().unwrap().len(), 2);
    let (status, active) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-activate: {active}");
    let (status, disabled) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/responsibilities/{id}/disable")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disable: {disabled}");
    assert_eq!(disabled["state"], "disabled");
    let (status, receipt) = call(
        router.clone(),
        authed_empty("DELETE", &format!("/v1/responsibilities/{id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "delete: {receipt}");
    assert_eq!(receipt["kind"], "responsibility");
    assert_eq!(receipt["versions_retained"], 2);
    assert_eq!(receipt["runs_retained"], 0, "responsibilities record no runs");
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/responsibilities")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());

    // Incomplete responsibility definitions are rejected at create, like
    // routines.
    let (status, err) = call(
        router.clone(),
        authed("POST", "/v1/responsibilities", routine_def_with(json!({"trigger": null}))),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "incomplete: {err}");
}

#[tokio::test]
async fn notifications_dismiss_persists() {
    let (_tmp, router, delivered_id, deferred_id) = test_router_seeded();

    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/notifications")).await;
    assert_eq!(status, StatusCode::OK, "list: {list}");
    assert_eq!(list.as_array().unwrap().len(), 2);
    let delivered = list
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["notification_id"] == delivered_id)
        .expect("delivered row");
    assert_eq!(delivered["read"], false);
    assert!(delivered["dismissed_at_ms"].is_null());

    // Dismiss persists: re-list shows dismissed + read + dismissed_at_ms.
    let before = now_ms();
    let (status, dismissed) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/notifications/{delivered_id}/dismiss")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "dismiss: {dismissed}");
    assert_eq!(dismissed["notification_id"], delivered_id);
    assert_eq!(dismissed["status"], "dismissed");
    assert_eq!(dismissed["read"], true);
    let at = dismissed["dismissed_at_ms"].as_i64().expect("dismissed_at_ms");
    assert!(at >= before && at <= now_ms(), "dismissed_at_ms {at} is not server now");
    assert!(dismissed["acked_at_ms"].is_null());
    let (status, list) = call(router.clone(), authed_empty("GET", "/v1/notifications")).await;
    assert_eq!(status, StatusCode::OK, "re-list: {list}");
    let again = list
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["notification_id"] == delivered_id)
        .expect("delivered row after dismiss");
    assert_eq!(again["status"], "dismissed");
    assert_eq!(again["read"], true);
    assert_eq!(again["dismissed_at_ms"], at);

    // Read (acknowledge) still works on the other notification.
    let (status, read) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/notifications/{deferred_id}/read")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "read: {read}");
    assert_eq!(read["status"], "acknowledged");
    assert_eq!(read["read"], true);
    assert!(read["dismissed_at_ms"].is_null());

    // Unknown id 404s; missing auth 401s.
    let (status, _) = call(
        router.clone(),
        authed_empty("POST", "/v1/notifications/notif-does-not-exist/dismiss"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        router.clone(),
        unauthed("POST", &format!("/v1/notifications/{deferred_id}/dismiss")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn automate_header_key_replays_after_controller_reopen() {
    let (tmp, router) = test_router();
    let send = |mode: &str, content: &str| {
        let mut req = authed(
            "POST",
            "/v1/threads/thr-auto/send",
            json!({"content": content, "idempotency_key": "ignored-body-key", "mode": mode}),
        );
        req.headers_mut().insert("idempotency-key", "retained-header-key".parse().unwrap());
        req
    };
    let (status, first) = call(router, send("automate", "Plan a briefing")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["replayed"], false);
    assert_eq!(first["idempotency_key"], "retained-header-key");

    let svc = ControllerService::open(
        &tmp.path().join("controller.db"),
        PolicyConfig::strict_local_slice(tmp.path().join("sandbox"), false),
    ).unwrap();
    let router = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    let (status, replay) = call(router.clone(), send("automate", "Plan a briefing")).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["message"], first["message"]);
    assert_eq!(replay["routine_draft_id"], first["routine_draft_id"]);
    for (mode, content) in [
        ("automate", "Change the briefing"),
        ("automate", ""),
        ("ask", "Plan a briefing"),
    ] {
        let (status, error) = call(router.clone(), send(mode, content)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
    }

    let mut task = send("ask", "Ordinary message");
    task.headers_mut().insert("idempotency-key", "task-key".parse().unwrap());
    let (status, queued) = call(router.clone(), task).await;
    assert_eq!(status, StatusCode::OK, "{queued}");
    assert_eq!(queued["task_status"], "queued");
    let mut automate = send("automate", "Ordinary message");
    automate.headers_mut().insert("idempotency-key", "task-key".parse().unwrap());
    let (status, error) = call(router, automate).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
}

#[tokio::test]
async fn automate_mode_creates_draft_only() {
    let (_tmp, router, _, _) = test_router_seeded();

    // Automate: message persisted, draft recorded, no task submitted.
    let (status, sent) = call(
        router.clone(),
        authed(
            "POST",
            "/v1/threads/thr-auto/send",
            json!({"content": "Remind me every weekday at 9am to review my goals", "idempotency_key": "auto-draft-1", "mode": "automate"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "automate send: {sent}");
    assert_eq!(sent["mode"], "automate");
    assert_eq!(sent["task_status"], "blocked");
    assert_eq!(sent["task_id"], "");
    assert_eq!(sent["goal_id"], "");
    let draft_id = sent["routine_draft_id"].as_str().expect("routine_draft_id").to_string();
    assert!(sent["note"].as_str().unwrap().contains("routine draft"));

    // The draft is incomplete by design: objective + scope only.
    let (status, draft) = call(
        router.clone(),
        authed_empty("GET", &format!("/v1/routines/{draft_id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "draft: {draft}");
    assert_eq!(draft["state"], "draft");
    assert_eq!(draft["definition_complete"], false);
    assert_eq!(
        draft["objective"],
        "Remind me every weekday at 9am to review my goals"
    );
    assert_eq!(draft["scope"], "personal");
    assert!(draft["next_run_ms"].is_null());
    let notes = draft["validation_notes"].as_array().expect("validation_notes");
    assert!(!notes.is_empty(), "draft lists its gaps");
    let notes_text = notes
        .iter()
        .filter_map(|n| n.as_str())
        .collect::<Vec<&str>>()
        .join("; ");
    assert!(notes_text.contains("trigger"), "notes: {notes_text}");
    assert!(notes_text.contains("allowed_sources"), "notes: {notes_text}");
    assert!(notes_text.contains("approval_boundary"), "notes: {notes_text}");

    // A draft can never activate or fixture-test until completed.
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{draft_id}/activate")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "activate draft: {err}");
    let (status, err) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{draft_id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "test draft: {err}");

    // Complete the draft via edit, then the normal lifecycle works.
    let (status, updated) = call(
        router.clone(),
        authed("PUT", &format!("/v1/routines/{draft_id}"), routine_def()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "complete draft via edit: {updated}");
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["state"], "draft");
    assert_eq!(updated["definition_complete"], true);
    let (status, test) = call(
        router.clone(),
        authed_empty("POST", &format!("/v1/routines/{draft_id}/test")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "test completed draft: {test}");
    assert_eq!(test["passed"], true);

    // Learn is still honestly unavailable; bogus is still unknown.
    for (mode, needle) in [("learn", "not available"), ("bogus", "unknown thread mode")] {
        let (status, err) = call(
            router.clone(),
            authed(
                "POST",
                "/v1/threads/thr-auto/send",
                json!({"content": "do it", "idempotency_key": format!("mode-{mode}"), "mode": mode}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "mode {mode}: {err}");
        assert!(
            err["error"].to_string().contains(needle),
            "mode {mode}: {err}"
        );
    }
}

#[tokio::test]
async fn period_review_selects_calendar_and_shows_scoped_source_ids_after_reopen() {
    use cognitive_contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};

    let tmp = TempDir::new().expect("run with TMPDIR on local ext4");
    let db = tmp.path().join("controller.db");
    let policy = || PolicyConfig::strict_local_slice(tmp.path().join("sandbox"), false);
    let mut svc = ControllerService::open(&db, policy()).unwrap();
    let start = now_ms();
    let mut seed_overdue = |scope: &str| {
        let store = svc.store_mut();
        let inbox = store.capture_inbox_item(
            &CaptureInboxRequest {
                request_id: format!("review-capture-{scope}"),
                scope: scope.into(),
                source: "cli".into(),
                raw_text: "Past due".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            start - 56 * 86_400_000,
        ).unwrap();
        store.confirm_inbox_commitment(
            &ConfirmCommitmentRequest {
                confirm_request_id: format!("review-confirm-{scope}"),
                inbox_id: inbox.inbox_id,
                title: "Past due".into(),
                due_local_date: None,
                due_at_ms: Some(start - 55 * 86_400_000),
                is_all_day: false,
                timezone: "America/Chicago".into(),
            },
            start - 56 * 86_400_000,
        ).unwrap().commitment_id
    };
    let personal = seed_overdue("personal");
    let work = seed_overdue("work");
    drop(svc);
    let svc = ControllerService::open(&db, policy()).unwrap();
    let router = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));

    for period in ["weekly", "monthly"] {
        let query = format!("scope=personal&period={period}&timezone=America%2FChicago");
        let api_path = format!("/v1/review/period?{query}");
        let (status, summary) = call(router.clone(), authed_empty("GET", &api_path)).await;
        assert_eq!(status, StatusCode::OK, "{summary}");
        assert_eq!(summary["period"], period);
        assert_eq!(summary["timezone"], "America/Chicago");
        assert_eq!(summary["overdue_commitment_ids"], json!([personal]));
        assert_eq!(summary["upcoming_commitment_ids"], json!([]));
        let days = (summary["end_at_ms_exclusive"].as_i64().unwrap()
            - summary["start_at_ms"].as_i64().unwrap()) as f64 / 86_400_000.0;
        if period == "weekly" {
            assert!((6.9..=7.1).contains(&days));
        } else {
            assert!((27.9..=31.1).contains(&days));
        }

        let page_path = format!("/dashboard/intelligence?{query}");
        let (status, page) = call(router.clone(), authed_empty("GET", &page_path)).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let page = page["raw"].as_str().unwrap();
        assert!(page.contains(&format!("value=\"{period}\" selected")));
        assert!(page.contains(&format!("<h3>Overdue commitments (1)</h3>\n<ul>\n<li><code>{personal}</code>")));
        assert!(page.contains("<h3>Upcoming commitments (0)</h3>"));
        assert!(!page.contains(&work));
    }
    for query in ["period=fortnightly", "timezone=Not%2FAZone"] {
        let path = format!("/v1/review/period?{query}");
        let (status, _) = call(router.clone(), authed_empty("GET", &path)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn task_briefing_requires_authenticated_exact_tested_definition() {
    let (_tmp, router) = test_router();
    let definition = routine_def_with(json!({
        "allowed_sources":["tasks"], "requires_approval_for":[],
        "expected_output":"local_task_briefing_v1",
        "approval_boundary":"read-only tasks; local notification only"
    }));
    let (status, created) = call(router.clone(), authed("POST", "/v1/routines", definition)).await;
    assert_eq!(status, StatusCode::OK);
    let path = format!("/v1/routines/{}", created["routine_id"].as_str().unwrap());
    let activate = format!("{path}/activate-task-briefing");
    let grant = json!({"expected_version":1,"scope":"personal","quiet_start_hour":22,"quiet_end_hour":7});
    assert_eq!(call(router.clone(), unauthed("POST", &activate)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(router.clone(), authed("POST", &activate, grant.clone())).await.0,
        StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(router.clone(), authed_empty("POST", &format!("{path}/test"))).await.0,
        StatusCode::OK);
    for (key,value) in [("scope",json!("other")),("expected_version",json!(2)),("quiet_end_hour",json!(24))] {
        let mut denied = grant.clone();
        denied[key] = value;
        assert_eq!(call(router.clone(), authed("POST", &activate, denied)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, activated) = call(router, authed("POST", &activate, grant)).await;
    assert_eq!(status, StatusCode::OK, "{activated}");
    assert_eq!(activated["state"], "scheduled");
}

#[tokio::test]
async fn responsibility_followup_grant_requires_authentication_scope_and_revision() {
    let (_tmp, router) = test_router();
    let definition = routine_def_with(json!({
        "allowed_sources":["inbox"],"requires_approval_for":[],
        "expected_output":"local_overdue_commitment_followup_v1",
        "approval_boundary":"read-only scoped commitments; local notification only"
    }));
    let (status, created) = call(router.clone(),authed("POST","/v1/responsibilities",definition)).await;
    assert_eq!(status,StatusCode::OK,"{created}");
    let path=format!("/v1/responsibilities/{}",created["responsibility_id"].as_str().unwrap());
    let activate=format!("{path}/activate-followup");
    let grant=json!({"expected_version":1,"scope":"personal","quiet_start_hour":22,"quiet_end_hour":7});
    assert_eq!(call(router.clone(),unauthed("POST",&activate)).await.0,StatusCode::UNAUTHORIZED);
    for (key,value) in [("scope",json!("other")),("expected_version",json!(2)),("quiet_end_hour",json!(24))] {
        let mut denied=grant.clone();denied[key]=value;
        assert_eq!(call(router.clone(),authed("POST",&activate,denied)).await.0,StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status,active)=call(router.clone(),authed("POST",&activate,grant)).await;
    assert_eq!(status,StatusCode::OK,"{active}");
    assert_eq!(active["execution_wired"],true);
    assert_eq!(active["state"],"active");
    let (status,paused)=call(router,authed_empty("POST",&format!("{path}/pause"))).await;
    assert_eq!(status,StatusCode::OK,"{paused}");
    assert_eq!(paused["state"],"paused");
}
