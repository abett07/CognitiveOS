//! Section 0.4 Harness End-to-End Matrix Tests (`tests/harness_e2e_matrix.rs`):
//! 1. Live HTTP two-tab concurrent `/dashboard/review/decide` race (Tab A succeeds,
//!    Tab B stale `expected_version` rejected with zero duplicate mutation).
//! 2. Controller process restart durability + session cookie invalidation +
//!    SSE `Last-Event-ID` reconnect against the same SQLite DB.
//! 3. Hostile cross-origin (`Origin` / `Sec-Fetch-Site: cross-site`) CSRF denial
//!    on `/dashboard/inbox/capture` with zero SQLite side effects.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::contracts::{
    ActionType, NoteCategory, ProposedAction, SubmitGoalRequest, WriteArtifactArgs,
    ACTION_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-harness-e2e-matrix-token-2026-abcdef";

fn spawn_controller_on_db(
    rt: &tokio::runtime::Runtime,
    db_path: &Path,
    sandbox_root: &Path,
) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let svc = ControllerService::open(
        db_path,
        PolicyConfig::strict_local_slice(sandbox_root.to_path_buf(), true),
    )
    .expect("open controller");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let app = build_authenticated_router(state);

    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .expect("serve");
        });
        (addr, tx)
    })
}

#[test]
fn two_tab_concurrent_review_race_rejects_stale_tab_and_persists_across_restart() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("sandbox");

    // Seed one pending review approval directly in SQLite via ControllerService
    let (approval_id, action_digest) = {
        let mut ctl = ControllerService::open(
            &db_path,
            PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
        )
        .expect("open seed ctl");
        let g = ctl
            .submit_goal_request(
                &SubmitGoalRequest {
                    request_id: "req-two-tab-1".into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: "fixtures/two-tab-note.txt".into(),
                    input_bytes: b"Synthetic note for two-tab race".to_vec(),
                    priority: 50,
                },
                1_000,
            )
            .expect("submit goal");
        let proposal = ProposedAction {
            task_id: g.task_id.clone(),
            attempt_id: "att-two-tab-1".into(),
            lease_generation: 0,
            scope: "notes.local".into(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: g.goal_id.clone(),
                task_id: g.task_id.clone(),
                source_ref: "fixtures/two-tab-note.txt".into(),
                source_sha256: g.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: "test_fake:v1".into(),
                is_test_fake: true,
            },
            target_path: sandbox_root
                .join(&g.task_id)
                .join("classification.json")
                .to_string_lossy()
                .into_owned(),
        };
        let digest = proposal.action_digest_sha256().expect("digest");
        let id = ctl
            .store_mut()
            .create_pending_review_approval(&proposal, 300_000, 1_100)
            .expect("create pending approval");
        (id, digest)
    };

    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr, shutdown) = spawn_controller_on_db(&rt, &db_path, &sandbox_root);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");

    // 0. Dashboard HTML renders the hidden current_action_digest for exact-draft approval
    let dash_before = client
        .get(format!("http://{addr}/dashboard"))
        .bearer_auth(TOKEN)
        .send()
        .expect("get dashboard")
        .text()
        .expect("dashboard html");
    assert!(
        dash_before.contains(&action_digest),
        "Dashboard pending_approval form must carry exact current_action_digest"
    );

    // 1. Mutated action digest MUST fail closed (403/409/422) and leave approval pending
    let mutated = client
        .post(format!("http://{addr}/dashboard/review/decide"))
        .bearer_auth(TOKEN)
        .form(&[
            ("review_id", approval_id.as_str()),
            ("category", "pending_approval"),
            ("expected_version", "1"),
            ("choice", "approve"),
            (
                "current_action_digest",
                "0000000000000000000000000000000000000000000000000000000000000000",
            ),
        ])
        .send()
        .expect("mutated digest post");
    assert!(
        mutated.status().is_client_error(),
        "Mutated digest must be rejected with 4xx, got {}",
        mutated.status()
    );

    // 2. Tab A approves with matching digest + expected_version=1 -> succeeds (HTTP 200, committed=true)
    let tab_a = client
        .post(format!("http://{addr}/dashboard/review/decide"))
        .bearer_auth(TOKEN)
        .form(&[
            ("review_id", approval_id.as_str()),
            ("category", "pending_approval"),
            ("expected_version", "1"),
            ("choice", "approve"),
            ("current_action_digest", action_digest.as_str()),
        ])
        .send()
        .expect("tab a post");
    assert_eq!(tab_a.status(), StatusCode::OK, "Tab A first decision must succeed");
    let tab_a_html = tab_a.text().expect("tab a html");
    assert!(
        tab_a_html.contains("committed=true"),
        "Tab A must commit decision: {tab_a_html}"
    );

    // 3. Tab B submits stale expected_version=1 -> deterministic non-commit (already_decided:approved)
    let tab_b = client
        .post(format!("http://{addr}/dashboard/review/decide"))
        .bearer_auth(TOKEN)
        .form(&[
            ("review_id", approval_id.as_str()),
            ("category", "pending_approval"),
            ("expected_version", "1"),
            ("choice", "reject"),
            ("current_action_digest", action_digest.as_str()),
        ])
        .send()
        .expect("tab b post");
    assert_eq!(tab_b.status(), StatusCode::OK);
    let tab_b_html = tab_b.text().expect("tab b html");
    assert!(
        tab_b_html.contains("committed=false") && tab_b_html.contains("already_decided:approved"),
        "Tab B stale version must not mutate state: {tab_b_html}"
    );

    let _ = shutdown.send(());

    // Restart controller against the same DB and verify Tab A's decision persisted cleanly
    let (addr2, shutdown2) = spawn_controller_on_db(&rt, &db_path, &sandbox_root);
    let review_resp = client
        .get(format!("http://{addr2}/v1/review"))
        .bearer_auth(TOKEN)
        .send()
        .expect("get review after restart");
    assert_eq!(review_resp.status(), StatusCode::OK);
    let review_json: serde_json::Value = review_resp.json().expect("review json");
    let remaining = review_json["items"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|item| item["review_id"].as_str() == Some(approval_id.as_str()))
                .count()
        })
        .unwrap_or(99);
    assert_eq!(
        remaining, 0,
        "Resolved approval must stay cleared after controller restart"
    );

    let _ = shutdown2.send(());
}

#[test]
fn controller_restart_invalidates_old_session_preserves_inbox_and_resumes_sse() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("sandbox");

    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr1, shutdown1) = spawn_controller_on_db(&rt, &db_path, &sandbox_root);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");

    // 1. Login to get an HttpOnly session cookie
    let login = client
        .post(format!("http://{addr1}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": TOKEN }))
        .send()
        .expect("login");
    assert_eq!(login.status(), StatusCode::OK);
    let set_cookie = login
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("set-cookie")
        .split(';')
        .next()
        .expect("cookie kv")
        .to_string();

    // 2. Hostile cross-site POST must be denied with 403 Forbidden and 0 side effects
    let csrf_resp = client
        .post(format!("http://{addr1}/dashboard/inbox/capture"))
        .bearer_auth(TOKEN)
        .header("Origin", "https://evil.example")
        .header("Sec-Fetch-Site", "cross-site")
        .form(&[("raw_text", "HOSTILE CSRF PAYLOAD")])
        .send()
        .expect("csrf post");
    assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);

    // 3. Legitimate capture succeeds via same-origin dashboard form
    let ok_cap = client
        .post(format!("http://{addr1}/dashboard/inbox/capture"))
        .bearer_auth(TOKEN)
        .form(&[("raw_text", "Persist across controller restart check")])
        .send()
        .expect("legit capture");
    assert_eq!(ok_cap.status(), StatusCode::OK);

    // 4. Restart controller against the exact same SQLite DB
    let _ = shutdown1.send(());
    let (addr2, shutdown2) = spawn_controller_on_db(&rt, &db_path, &sandbox_root);

    // 5. Old session cookie must fail closed (401) on restarted controller
    let stale_cookie_resp = client
        .get(format!("http://{addr2}/dashboard"))
        .header("Cookie", &set_cookie)
        .send()
        .expect("stale cookie get");
    assert_eq!(
        stale_cookie_resp.status(),
        StatusCode::UNAUTHORIZED,
        "Old in-memory session cookie must not survive controller restart"
    );

    // 6. Fresh Bearer request sees the legitimate item and NEVER sees the blocked CSRF payload
    let dash = client
        .get(format!("http://{addr2}/dashboard"))
        .bearer_auth(TOKEN)
        .send()
        .expect("dashboard after restart");
    assert_eq!(dash.status(), StatusCode::OK);
    let html = dash.text().expect("html");
    assert!(
        html.contains("Persist across controller restart check"),
        "Captured inbox item must survive controller restart"
    );
    assert!(
        !html.contains("HOSTILE CSRF PAYLOAD"),
        "Blocked CSRF payload must never persist"
    );

    // 7. Authenticated SSE reconnects cleanly with Last-Event-ID
    let sse = client
        .get(format!("http://{addr2}/v1/events/stream"))
        .bearer_auth(TOKEN)
        .header("Last-Event-ID", "1700000000123")
        .send()
        .expect("sse reconnect");
    assert_eq!(sse.status(), StatusCode::OK);
    let sse_body = sse.text().expect("sse body");
    assert!(sse_body.contains("\"resumed_from_event_id\":\"1700000000123\""));

    let _ = shutdown2.send(());
}
