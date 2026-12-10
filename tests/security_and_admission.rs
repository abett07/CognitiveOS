//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment A P0 security, admission, epistemic, and priority scheduling tests:
//! - SEC-01: Owner session login, expiry, logout revocation, and failed-login throttling (HTTP 429)
//! - SEC-04: Dashboard CSP/frame/MIME hardening headers & hostile cross-origin/CSRF rejection (HTTP 403)
//! - SEC-11: Monotonic clock-health and backward drift detection
//! - SEC-12: Resource pressure admission control prioritizing controller & interactive tasks
//! - AGT-11: Bounded priority aging preventing starvation
//! - COG-14: Epistemic Confirmed/Inferred/Unknown gating of durable facts

mod common;
use std::net::SocketAddr;
use std::time::Duration;

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_cognition::{
    check_clock_health, evaluate_admission, gate_durable_fact_promotion, ClaimProposal,
    EpistemicStatus, ResourceSnapshot,
};
use cognitive_contracts::{
    ActionType, ContractError, GoalSummary, NoteCategory, ProposedAction, SubmitGoalRequest,
    WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_contracts::ops::{ReviewDecisionRequest, WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_controller::ControllerService;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use reqwest::header;

fn spawn_test_server(
    dir: &std::path::Path,
    token: &str,
) -> (
    tokio::runtime::Runtime,
    SocketAddr,
    tokio::task::JoinHandle<()>,
) {
    let db_path = dir.join("api.db");
    let sandbox = dir.join("artifacts");
    let ctl = ControllerService::open(&db_path, PolicyConfig::strict_local_slice(sandbox, true))
        .unwrap();
    let app = build_authenticated_router(ApiServerState::new(ctl, token.to_string()));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let (addr, handle) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, handle)
    });
    (rt, addr, handle)
}

fn real_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[test]
fn dashboard_security_headers_and_hostile_cross_origin_csrf_rejection() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "test-owner-secret-token-0123456789abcdef";
    let (rt, addr, handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    // 1. GET /dashboard returns hardened CSP, X-Frame-Options, nosniff, Referrer-Policy.
    let dash = client
        .get(format!("{base}/dashboard?now_ms=10000&tz=America/Chicago"))
        .bearer_auth(token)
        .send()
        .unwrap();
    assert_eq!(dash.status(), 200);
    assert_eq!(dash.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(dash.headers().get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(dash.headers().get("referrer-policy").unwrap(), "same-origin");
    let csp = dash
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(csp.contains("form-action 'self'"));

    // 2. Hostile Origin on POST /dashboard/inbox/capture is rejected with 403 Forbidden.
    let hostile_origin = client
        .post(format!("{base}/dashboard/inbox/capture"))
        .bearer_auth(token)
        .header(header::ORIGIN, "https://evil.example")
        .form(&[("raw_text", "Malicious external form submit")])
        .send()
        .unwrap();
    assert_eq!(hostile_origin.status(), 403);

    // 3. Cross-site Sec-Fetch-Site is rejected with 403 Forbidden.
    let hostile_sfs = client
        .post(format!("{base}/dashboard/inbox/capture"))
        .bearer_auth(token)
        .header("sec-fetch-site", "cross-site")
        .form(&[("raw_text", "Cross-site submit")])
        .send()
        .unwrap();
    assert_eq!(hostile_sfs.status(), 403);

    // Verify neither hostile request created any Inbox item.
    let inbox: Vec<serde_json::Value> = client
        .get(format!("{base}/v1/inbox"))
        .bearer_auth(token)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(inbox.is_empty(), "hostile POSTs must not mutate Inbox: {inbox:?}");

    handle.abort();
    rt.shutdown_timeout(Duration::from_millis(100));
}

#[test]
fn owner_session_login_expiry_logout_and_failed_login_throttling() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "test-owner-secret-token-0123456789abcdef";
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    // A client clock ~10 years in the future.
    let far_future_ms = real_now_ms() + 10 * 365 * 24 * 60 * 60 * 1000;

    // 1. Lockout is driven by server time (SEC-P2-01): five bad logins, then
    // the 6th is throttled even with a far-future client clock, and the
    // correct secret stays locked out whatever the client clock claims.
    let lockout_dir = temp.path().join("lockout");
    std::fs::create_dir_all(&lockout_dir).unwrap();
    let (rt, addr, handle) = spawn_test_server(&lockout_dir, token);
    let base = format!("http://{addr}");
    for _ in 0..5 {
        let resp = client
            .post(format!("{base}/v1/auth/session"))
            .json(&serde_json::json!({ "secret": "wrong-password", "now_ms": far_future_ms }))
            .send()
            .unwrap();
        assert_eq!(resp.status(), 401);
    }
    let throttled = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": "wrong-password", "now_ms": far_future_ms }))
        .send()
        .unwrap();
    assert_eq!(throttled.status(), 429);
    for skewed in [far_future_ms, 0] {
        let locked = client
            .post(format!("{base}/v1/auth/session"))
            .json(&serde_json::json!({ "secret": token, "now_ms": skewed }))
            .send()
            .unwrap();
        assert_eq!(
            locked.status(),
            429,
            "correct secret must stay locked out with now_ms={skewed}"
        );
    }
    handle.abort();
    rt.shutdown_timeout(Duration::from_millis(100));

    // 2. Session expiry is capped by server time (SEC-P2-01): mint with a
    // far-future client clock and a 2 s TTL; expires_at_ms must be ~2 s from
    // server now, not ~10 years out.
    let expiry_dir = temp.path().join("expiry");
    std::fs::create_dir_all(&expiry_dir).unwrap();
    let (rt, addr, handle) = spawn_test_server(&expiry_dir, token);
    let base = format!("http://{addr}");
    let t0 = real_now_ms();
    let login = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": token, "now_ms": far_future_ms, "ttl_ms": 2_000 }))
        .send()
        .unwrap();
    assert_eq!(login.status(), 200);
    let set_cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let login_json: serde_json::Value = login.json().unwrap();
    let expires_at_ms = login_json["expires_at_ms"].as_i64().unwrap();
    assert!(
        (t0 + 2_000..=t0 + 12_000).contains(&expires_at_ms),
        "session expiry must be ~ttl from server time, got expires_at_ms={expires_at_ms} for t0={t0}"
    );
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

    // 3. A client now_ms of 0 must not change validity while the session is
    // live, and must not resurrect it once the server-time TTL has elapsed.
    let ok_check = client
        .get(format!("{base}/v1/auth/session?now_ms=0"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .unwrap();
    assert_eq!(ok_check.status(), 200);
    std::thread::sleep(Duration::from_millis(2_500));
    for skewed in [0, far_future_ms] {
        let expired_check = client
            .get(format!("{base}/v1/auth/session?now_ms={skewed}"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .unwrap();
        assert_eq!(
            expired_check.status(),
            401,
            "expired session must stay expired with now_ms={skewed}"
        );
    }

    // 4. Fresh session using current wall clock authorizes /v1/system/health until logout immediately revokes it.
    let login2 = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": token }))
        .send()
        .unwrap();
    assert_eq!(login2.status(), 200);
    let cookie2 = login2
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let sys_health = client
        .get(format!("{base}/v1/system/health?now_ms=100001"))
        .header(header::COOKIE, &cookie2)
        .send()
        .unwrap();
    assert_eq!(sys_health.status(), 200);

    let logout = client
        .post(format!("{base}/v1/auth/logout"))
        .header(header::COOKIE, &cookie2)
        .send()
        .unwrap();
    assert_eq!(logout.status(), 200);

    let after_logout = client
        .get(format!("{base}/v1/system/health?now_ms=100002"))
        .header(header::COOKIE, &cookie2)
        .send()
        .unwrap();
    assert_eq!(after_logout.status(), 401);

    handle.abort();
    rt.shutdown_timeout(Duration::from_millis(100));
}

#[test]
fn worker_rpc_ignores_client_clock_for_lease_and_approval_deadlines() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "test-owner-secret-token-0123456789abcdef";
    let (rt, addr, handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let t0 = real_now_ms();
    let plus_1h = t0 + 3_600_000;
    let minus_1h = t0 - 3_600_000;

    // 1. Registration with a +1h client clock: the heartbeat expiry recorded
    // server-side must be ~ttl from server now, and the health snapshot must
    // be generated on server time (H-03 / SEC-P2-11).
    let reg = WorkerRegistration {
        worker_id: "test-worker-1".into(),
        protocol_version: ACTIVE_PROTOCOL_VERSION,
        capabilities: vec!["classify_note".into(), "inference.system2".into()],
        model_ready: true,
        suspended_reason: None,
        free_storage_bytes: 1024 * 1024 * 1024,
        sampled_at_ms: t0,
        heartbeat_ttl_ms: 30_000,
    };
    let registered = client
        .post(format!("{base}/v1/workers/register"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "registration": reg, "now_ms": plus_1h }))
        .send()
        .unwrap();
    assert_eq!(registered.status(), 200);
    let health: serde_json::Value = client
        .get(format!("{base}/v1/system/health?now_ms={plus_1h}"))
        .bearer_auth(token)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(
        (t0..=t0 + 10_000).contains(&health["generated_at_ms"].as_i64().unwrap()),
        "health snapshot must be generated on server time: {:?}",
        health["generated_at_ms"]
    );
    let node = health["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node_id"] == "test-worker-1")
        .expect("registered worker present in health snapshot");
    let hb_expires = node["heartbeat_expires_at_ms"].as_i64().unwrap();
    assert!(
        (t0..=t0 + 40_000).contains(&hb_expires),
        "heartbeat expiry must be ~ttl from server time, got {hb_expires} for t0={t0}"
    );

    // 2. Submit a goal, then claim with a +1h client clock and a 2 s lease:
    // the returned deadline must be ~2 s from server now.
    let goal_req = SubmitGoalRequest {
        request_id: "req-time-1".into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Project milestone: verify worker RPC clock handling.".to_vec(),
        priority: 50,
    };
    let submitted = client
        .post(format!("{base}/v1/goals"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "request": goal_req, "now_ms": t0 }))
        .send()
        .unwrap();
    assert_eq!(submitted.status(), 200);
    let goal: serde_json::Value = submitted.json().unwrap();
    let goal_id = goal["goal_id"].as_str().unwrap().to_string();

    let claimed = client
        .post(format!("{base}/v1/leases/claim"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "worker_id": "test-worker-1", "lease_duration_ms": 2_000, "now_ms": plus_1h }))
        .send()
        .unwrap();
    assert_eq!(claimed.status(), 200);
    let lease: serde_json::Value = claimed.json().unwrap();
    let task_id = lease["task_id"].as_str().unwrap().to_string();
    let attempt_id = lease["attempt_id"].as_str().unwrap().to_string();
    let generation = lease["lease_generation"].as_i64().unwrap();
    let deadline = lease["deadline_ms"].as_i64().unwrap();
    assert!(
        (t0..=t0 + 12_000).contains(&deadline),
        "lease deadline must be ~lease duration from server time, got {deadline} for t0={t0}"
    );

    // 3. Authorize an action on the live lease (approval TTL is 5 min from
    // server time); the issued approval expiry must be server-time based.
    let target_path = temp
        .path()
        .join("artifacts")
        .join(&task_id)
        .join("classification.json");
    let proposal = ProposedAction {
        task_id: task_id.clone(),
        attempt_id: attempt_id.clone(),
        lease_generation: generation,
        scope: "notes.local".into(),
        action_type: ActionType::WriteClassificationArtifact,
        schema_version: ACTION_SCHEMA_VERSION,
        args: WriteArtifactArgs {
            goal_id: goal_id.clone(),
            task_id: task_id.clone(),
            source_ref: "fixtures/project-note.txt".into(),
            source_sha256: lease["input_sha256"].as_str().unwrap().to_string(),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            is_test_fake: true,
        },
        target_path: target_path.to_string_lossy().into_owned(),
    };
    let digest = proposal.action_digest_sha256().unwrap();
    let authorized = client
        .post(format!("{base}/v1/approvals/authorize"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "proposal": proposal, "now_ms": plus_1h }))
        .send()
        .unwrap();
    assert_eq!(authorized.status(), 200);
    let appr: serde_json::Value = authorized.json().unwrap();
    let approval_id = appr["approval_id"].as_str().unwrap().to_string();
    let appr_expires = appr["expires_at_ms"].as_i64().unwrap();
    assert!(
        (t0..=t0 + 310_000).contains(&appr_expires),
        "approval expiry must be ~ttl from server time, got {appr_expires} for t0={t0}"
    );

    // 4. Let the 2 s lease lapse in server time. A +1h heartbeat, a +1h
    // fail, and a -1h revalidation must all fail: skewed client clocks can
    // no longer extend the lease or consume the approval after expiry.
    std::thread::sleep(Duration::from_millis(3_000));
    let hb = client
        .post(format!("{base}/v1/leases/heartbeat"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": task_id, "attempt_id": attempt_id,
            "lease_generation": generation, "checkpoint": "still working",
            "extend_ms": 60_000, "now_ms": plus_1h,
        }))
        .send()
        .unwrap();
    assert_eq!(hb.status(), 409, "heartbeat past the server-time lease deadline must fail");
    let failed = client
        .post(format!("{base}/v1/tasks/fail"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": task_id, "lease_generation": generation,
            "reason": "late failure", "now_ms": plus_1h,
        }))
        .send()
        .unwrap();
    assert_eq!(failed.status(), 409, "fail past the server-time lease deadline must fail");
    let revalidated = client
        .post(format!("{base}/v1/approvals/revalidate"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": task_id, "lease_generation": generation,
            "approval_id": approval_id, "expected_action_digest": digest,
            "now_ms": minus_1h,
        }))
        .send()
        .unwrap();
    assert_eq!(revalidated.status(), 409, "revalidate past the server-time lease deadline must fail");

    // 5. Positive control: a live lease still works with a skewed client clock.
    let goal_req2 = SubmitGoalRequest {
        request_id: "req-time-2".into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Project milestone: verify live lease still works.".to_vec(),
        priority: 50,
    };
    let submitted2 = client
        .post(format!("{base}/v1/goals"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "request": goal_req2, "now_ms": t0 }))
        .send()
        .unwrap();
    assert_eq!(submitted2.status(), 200);
    let claimed2 = client
        .post(format!("{base}/v1/leases/claim"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "worker_id": "test-worker-1", "lease_duration_ms": 30_000, "now_ms": plus_1h }))
        .send()
        .unwrap();
    assert_eq!(claimed2.status(), 200);
    let lease2: serde_json::Value = claimed2.json().unwrap();
    let failed2 = client
        .post(format!("{base}/v1/tasks/fail"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": lease2["task_id"], "lease_generation": lease2["lease_generation"],
            "reason": "live-lease control", "now_ms": plus_1h,
        }))
        .send()
        .unwrap();
    assert_eq!(failed2.status(), 200, "live lease must still be usable with a skewed client clock");

    handle.abort();
    rt.shutdown_timeout(Duration::from_millis(100));
}

#[test]
fn clock_drift_resource_admission_epistemic_gate_and_priority_aging() {
    // 1. SEC-11: Clock health detects negative wall clock & >60s backward jump.
    assert!(!check_clock_health(None, 0, 60_000).healthy);
    assert!(check_clock_health(Some(100_000), 120_000, 60_000).healthy);
    let backward = check_clock_health(Some(200_000), 100_000, 60_000);
    assert!(!backward.healthy);
    assert_eq!(backward.drift_ms, -100_000);

    // 2. SEC-12: Resource pressure defers background work while keeping interactive Pi reminders admitted.
    let pressured = ResourceSnapshot {
        free_ram_pct: 10,
        free_disk_bytes: 2 * 1024 * 1024 * 1024,
        thermal_throttled: false,
    };
    assert!(!evaluate_admission(&pressured, 20).admitted);
    assert!(evaluate_admission(&pressured, 90).admitted);

    let hard_floor = ResourceSnapshot {
        free_ram_pct: 80,
        free_disk_bytes: 10 * 1024 * 1024,
        thermal_throttled: false,
    };
    assert!(!evaluate_admission(&hard_floor, 90).admitted);

    // 3. COG-14: Epistemic gate permits only evidenced Confirmed claims above confidence threshold.
    let confirmed = ClaimProposal {
        subject: "goal:1".into(),
        relation: "deadline".into(),
        value: "2026-12-12".into(),
        status: EpistemicStatus::Confirmed,
        evidence_refs: vec!["inbox:msg-1".into()],
        confidence_bp: 9_000,
    };
    assert!(gate_durable_fact_promotion(&confirmed).is_ok());

    let inferred = ClaimProposal {
        status: EpistemicStatus::Inferred,
        ..confirmed.clone()
    };
    assert!(matches!(
        gate_durable_fact_promotion(&inferred),
        Err(ContractError::PolicyDenied { .. })
    ));

    let unknown = ClaimProposal {
        status: EpistemicStatus::Unknown,
        ..confirmed.clone()
    };
    assert!(matches!(
        gate_durable_fact_promotion(&unknown),
        Err(ContractError::PolicyDenied { .. })
    ));

    let no_evidence = ClaimProposal {
        evidence_refs: vec![],
        ..confirmed
    };
    assert!(matches!(
        gate_durable_fact_promotion(&no_evidence),
        Err(ContractError::PolicyDenied { .. })
    ));

    // 4. AGT-11: Interactive priority beats low-priority work; aged background work avoids starvation.
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("priority.db")).unwrap();

    let make_req = |id: &str, prio: i32| SubmitGoalRequest {
        request_id: id.into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: format!("note:{id}"),
        input_bytes: b"Project work".to_vec(),
        priority: prio,
    };

    // Submitted at t=0: background low-prio task (10).
    let g_bg = store.submit_goal(&make_req("bg-old", 10), 0).unwrap();
    // Submitted at t=0: interactive high-prio task (90).
    let g_hi = store.submit_goal(&make_req("hi-now", 90), 0).unwrap();

    let first = store
        .claim_next_task("sched-worker", 10_000_000, 100)
        .unwrap()
        .unwrap();
    assert_eq!(first.goal_id, g_hi.goal_id, "interactive priority=90 claims first");

    // Now at t=3_600_000 (60 minutes later), while `hi-now` is still leased, submit a fresh priority=50 task.
    // Old background task (10 + 50 aging = 60) must claim ahead of fresh priority=50!
    let _g_mid = store
        .submit_goal(&make_req("mid-fresh", 50), 3_600_000)
        .unwrap();
    let second = store
        .claim_next_task("sched-worker", 30_000, 3_600_000)
        .unwrap()
        .unwrap();
    assert_eq!(
        second.goal_id, g_bg.goal_id,
        "aged background task (10+50=60) must not starve behind fresh priority=50"
    );
}

#[test]
fn local_browser_sign_in_and_sign_out_use_the_existing_session() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "synthetic-test-owner-session-0123456789";
    let (_rt, addr, _handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build().unwrap();

    let entry = client.get(format!("{base}/dashboard"))
        .header(header::ACCEPT, "text/html").send().unwrap();
    assert_eq!(entry.status(), 303);
    assert_eq!(entry.headers()[header::LOCATION], "/sign-in");
    let form = client.get(format!("{base}/sign-in")).send().unwrap();
    assert_eq!(form.headers()[header::CACHE_CONTROL], "no-store");
    assert!(form.text().unwrap().contains("type=\"password\""));

    let submit = |origin: &str, value: &str| client.post(format!("{base}/sign-in"))
        .header(header::ORIGIN, origin).form(&[("secret", value)]).send().unwrap();
    assert_eq!(submit("https://example.invalid", token).status(), 403);
    assert_eq!(submit(&base, "wrong").status(), 401);
    let signed_in = submit(&base, token);
    assert_eq!(signed_in.status(), 303);
    let cookie_header = signed_in.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie_header.contains("HttpOnly; SameSite=Strict; Secure;"));
    let cookie = cookie_header.split(';').next().unwrap();
    let dashboard = || client.get(format!("{base}/dashboard")).header(header::COOKIE, cookie).send().unwrap();
    assert_eq!(dashboard().status(), 200);
    let sign_out = || client.post(format!("{base}/sign-out")).header(header::COOKIE, cookie);
    assert_eq!(sign_out().header(header::ORIGIN, "https://example.invalid").send().unwrap().status(), 403);
    assert_eq!(dashboard().status(), 200);
    assert_eq!(sign_out().header(header::ORIGIN, &base).send().unwrap().status(), 303);
    assert_eq!(dashboard().status(), 401);
}

#[test]
fn dashboard_default_search_finds_own_inbox_and_preserves_explicit_scope() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "synthetic-test-inbox-search-0123456789";
    let (rt, addr, handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");
    let client = reqwest::blocking::Client::new();
    let text = "Inspect synthetic onboarding checklist";
    assert_eq!(client.post(format!("{base}/dashboard/inbox/capture"))
        .bearer_auth(token).form(&[("raw_text", text)]).send().unwrap().status(), 200);
    let search = |scope: &str| client.get(format!("{base}/dashboard/search?q=onboarding{scope}"))
        .bearer_auth(token).send().unwrap().text().unwrap();
    assert!(search("").contains(text));
    assert!(search("&scope=inbox.personal").contains(text));
    assert!(!search("&scope=unrelated").contains(text));
    handle.abort();
    drop(rt);
    let (_rt, addr, _handle) = spawn_test_server(temp.path(), token);
    let reopened = client.get(format!("http://{addr}/dashboard/search?q=onboarding"))
        .bearer_auth(token).send().unwrap().text().unwrap();
    assert!(reopened.contains(text));
}

/// H-01 (RQ-04): every production lease claim routes through the gated admission
/// contract. `POST /v1/leases/claim` refuses unregistered workers, incompatible
/// protocol versions, stale heartbeats, and not-model-ready workers (403), withholds
/// a lease from capability-mismatched workers (200 + null), and leases to a properly
/// registered worker — including a No-LLM worker (M-12).
#[test]
fn gated_lease_claim_rejects_unregistered_stale_and_mismatched_workers() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "test-owner-secret-token-0123456789abcdef";
    let (rt, addr, handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    let post = |path: &str, body: serde_json::Value| -> (u16, String) {
        let resp = client
            .post(format!("{base}{path}"))
            .bearer_auth(token)
            .json(&body)
            .send()
            .unwrap();
        let status = resp.status().as_u16();
        (status, resp.text().unwrap())
    };

    let submit_goal = |request_id: &str, at: i64| -> GoalSummary {
        let req = SubmitGoalRequest {
            request_id: request_id.into(),
            owner: "owner".into(),
            scope: "notes.local".into(),
            goal_kind: "classify_note".into(),
            input_ref: format!("note:{request_id}"),
            input_bytes: b"Project work".to_vec(),
            priority: 50,
        };
        let (status, body) = post("/v1/goals", serde_json::json!({ "request": req, "now_ms": at }));
        assert_eq!(status, 200, "submit {request_id}: {body}");
        serde_json::from_str(&body).unwrap()
    };

    let register = |worker_id: &str,
                    protocol: u32,
                    caps: &[&str],
                    model_ready: bool,
                    ttl_ms: i64,
                    at: i64| {
        let reg = WorkerRegistration {
            worker_id: worker_id.into(),
            protocol_version: protocol,
            capabilities: caps.iter().map(|c| c.to_string()).collect(),
            model_ready,
            suspended_reason: if model_ready {
                None
            } else {
                Some("worker_model_not_ready".into())
            },
            free_storage_bytes: 1024 * 1024 * 1024,
            sampled_at_ms: at,
            heartbeat_ttl_ms: ttl_ms,
        };
        let (status, body) = post(
            "/v1/workers/register",
            serde_json::json!({ "registration": reg, "now_ms": at }),
        );
        assert_eq!(status, 200, "register {worker_id}: {body}");
    };

    let claim = |worker_id: &str, at: i64| -> (u16, String) {
        post(
            "/v1/leases/claim",
            serde_json::json!({
                "worker_id": worker_id,
                "lease_duration_ms": 30_000,
                "now_ms": at,
            }),
        )
    };

    // One queued task; every refused claim below must leave it queued.
    let g_a = submit_goal("req-h01-a", 1_000);

    // (a) A worker that never registered is refused.
    let (status, body) = claim("never-registered", 1_100);
    assert_eq!(status, 403, "unregistered claim: {body}");
    assert!(body.contains("must register capabilities"), "unregistered claim: {body}");

    // (b) Incompatible protocol version is refused.
    register(
        "bad-proto",
        99,
        &["classify_note", "inference.system2"],
        true,
        30_000,
        1_200,
    );
    let (status, body) = claim("bad-proto", 1_300);
    assert_eq!(status, 403, "bad protocol claim: {body}");
    assert!(body.contains("protocol_version_mismatch"), "bad protocol claim: {body}");

    // (b) model_ready == false without the No-LLM capability is refused.
    register(
        "model-down",
        ACTIVE_PROTOCOL_VERSION,
        &["classify_note", "inference.system2"],
        false,
        30_000,
        1_400,
    );
    let (status, body) = claim("model-down", 1_500);
    assert_eq!(status, 403, "model-down claim: {body}");
    assert!(body.contains("worker_model_not_ready"), "model-down claim: {body}");

    // (b) A heartbeat that expired before claim time is refused.
    // Merge note (time + H-01): heartbeat expiry is computed from
    // controller (server) time, so a fake logical clock can no longer
    // simulate staleness. Register with the minimum 1s TTL, let real
    // time pass, then claim: the heartbeat is genuinely expired.
    register(
        "short-lived",
        ACTIVE_PROTOCOL_VERSION,
        &["classify_note", "inference.system2"],
        true,
        1_000,
        1_600,
    );
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    let (status, body) = claim("short-lived", 5_000);
    assert_eq!(status, 403, "stale heartbeat claim: {body}");
    assert!(body.contains("heartbeat expired"), "stale heartbeat claim: {body}");

    // (c) A capability-mismatched worker receives no lease (200 + null), not an error.
    register(
        "narrow",
        ACTIVE_PROTOCOL_VERSION,
        &["classify_note"],
        true,
        30_000,
        5_100,
    );
    let (status, body) = claim("narrow", 5_200);
    assert_eq!(status, 200, "mismatched claim: {body}");
    assert_eq!(body, "null", "mismatched claim must withhold the lease: {body}");

    // (d) A properly registered, fresh-heartbeat, model-ready, capability-matched
    // worker claims successfully.
    register(
        "good",
        ACTIVE_PROTOCOL_VERSION,
        &["classify_note", "inference.system2"],
        true,
        30_000,
        5_300,
    );
    let (status, body) = claim("good", 5_400);
    assert_eq!(status, 200, "good claim: {body}");
    let lease: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        lease.get("goal_id").and_then(|v| v.as_str()),
        Some(g_a.goal_id.as_str())
    );

    // (d, M-12) A No-LLM worker (model_ready == false by design) can still claim.
    let g_b = submit_goal("req-h01-b", 6_000);
    register(
        "nollm",
        ACTIVE_PROTOCOL_VERSION,
        &["classify_note", "inference.no_llm"],
        false,
        30_000,
        6_100,
    );
    let (status, body) = claim("nollm", 6_200);
    assert_eq!(status, 200, "no-llm claim: {body}");
    let lease: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        lease.get("goal_id").and_then(|v| v.as_str()),
        Some(g_b.goal_id.as_str())
    );

    handle.abort();
    drop(rt);
}

/// H-01: the gated contract revalidates revocation at claim time, and a No-LLM worker
/// claims a task rerouted to require exactly `inference.no_llm`, while an LLM worker
/// without that capability does not claim it.
#[test]
fn gated_claim_revalidates_revocation_and_matches_no_llm_capability() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("gated-claim.db");
    let sandbox = temp.path().join("artifacts");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), true),
    )
    .unwrap();

    let goal_req = |request_id: &str| SubmitGoalRequest {
        request_id: request_id.into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: format!("note:{request_id}"),
        input_bytes: b"Project work".to_vec(),
        priority: 50,
    };

    // Revocation is revalidated at the effect boundary: register, claim once, revoke,
    // and the next claim is refused even though registration was valid before.
    let g1 = ctl.submit_goal_request(&goal_req("req-h01-revoke"), 1_000).unwrap();
    common::register_test_worker(&mut ctl, "worker-1", 1_000);
    let lease = ctl.claim_next_task("worker-1", 30_000, 1_100).unwrap().unwrap();
    assert_eq!(lease.goal_id, g1.goal_id);
    ctl.store_mut()
        .revoke_worker("worker-1", "key rotation test", 2_000)
        .unwrap();
    let g2 = ctl.submit_goal_request(&goal_req("req-h01-revoke-2"), 2_100).unwrap();
    let revoked_err = ctl.claim_next_task("worker-1", 30_000, 2_200).unwrap_err();
    assert!(matches!(revoked_err, ContractError::Unauthorized(_)));

    // Drain the second goal with a healthy worker so only the rerouted task stays queued.
    common::register_test_worker(&mut ctl, "worker-2", 2_200);
    let lease2 = ctl.claim_next_task("worker-2", 30_000, 2_300).unwrap().unwrap();
    assert_eq!(lease2.goal_id, g2.goal_id);

    // A task rerouted to require `inference.no_llm` is claimed by a No-LLM worker
    // (exact capability match, M-12) but not by an LLM worker lacking that capability.
    let g3 = ctl.submit_goal_request(&goal_req("req-h01-nollm-cap"), 3_000).unwrap();
    ctl.store_mut()
        .apply_review_decision(
            &ReviewDecisionRequest::RerouteOrCancelTask {
                task_id: g3.task_id.clone(),
                expected_version: 1,
                action: "select_fallback".into(),
                fallback_capability: Some("inference.no_llm".into()),
                decided_by: "owner_console".into(),
            },
            3_100,
        )
        .unwrap();
    common::register_test_worker(&mut ctl, "worker-llm", 3_200);
    assert!(ctl.claim_next_task("worker-llm", 30_000, 3_300).unwrap().is_none());
    common::register_test_no_llm_worker(&mut ctl, "worker-nollm", 3_200);
    let nollm_lease = ctl
        .claim_next_task("worker-nollm", 30_000, 3_400)
        .unwrap()
        .unwrap();
    assert_eq!(nollm_lease.goal_id, g3.goal_id);
}
