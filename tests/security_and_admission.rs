//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment A P0 security, admission, epistemic, and priority scheduling tests:
//! - SEC-01: Owner session login, expiry, logout revocation, and failed-login throttling (HTTP 429)
//! - SEC-04: Dashboard CSP/frame/MIME hardening headers & hostile cross-origin/CSRF rejection (HTTP 403)
//! - SEC-11: Monotonic clock-health and backward drift detection
//! - SEC-12: Resource pressure admission control prioritizing controller & interactive tasks
//! - AGT-11: Bounded priority aging preventing starvation
//! - COG-14: Epistemic Confirmed/Inferred/Unknown gating of durable facts

use std::net::SocketAddr;
use std::time::Duration;

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_cognition::{
    check_clock_health, evaluate_admission, gate_durable_fact_promotion, ClaimProposal,
    EpistemicStatus, ResourceSnapshot,
};
use cognitive_contracts::{ContractError, SubmitGoalRequest};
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
    let (rt, addr, handle) = spawn_test_server(temp.path(), token);
    let base = format!("http://{addr}");

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    // 1. Five bad login attempts trigger HTTP 429 lockout on the 6th.
    for _ in 0..5 {
        let resp = client
            .post(format!("{base}/v1/auth/session"))
            .json(&serde_json::json!({ "secret": "wrong-password", "now_ms": 1_000 }))
            .send()
            .unwrap();
        assert_eq!(resp.status(), 401);
    }
    let throttled = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": token, "now_ms": 10_000 }))
        .send()
        .unwrap();
    assert_eq!(throttled.status(), 429);

    // 2. After lockout window (now_ms = 65_000), valid secret issues HttpOnly; SameSite=Strict cookie.
    let login = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": token, "now_ms": 65_000, "ttl_ms": 5_000 }))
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
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

    // 3. Session valid before expiry (69_000), rejected after expiry (70_000).
    let ok_check = client
        .get(format!("{base}/v1/auth/session?now_ms=69000"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .unwrap();
    assert_eq!(ok_check.status(), 200);

    let expired_check = client
        .get(format!("{base}/v1/auth/session?now_ms=70000"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .unwrap();
    assert_eq!(expired_check.status(), 401);

    // 4. Fresh session using current wall clock authorizes /v1/system/health until logout immediately revokes it.
    let real_now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let login2 = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": token, "now_ms": real_now_ms }))
        .send()
        .unwrap();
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
