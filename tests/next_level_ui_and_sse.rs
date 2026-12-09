//! Integration tests for Next-Level Product Engineering (`T-056`, `T-058`):
//! - Upgraded WCAG 2.2 AA design-token CSS (light/dark/reduced-motion/skip-link/main landmark)
//! - Model Lab (`/dashboard/models`) & System Observatory (`/dashboard/observatory`)
//! - Authenticated SSE (`GET /v1/events/stream`) with `Last-Event-ID` support and 401 enforcement

use std::net::SocketAddr;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-next-level-ui-sse-test-token-2026-xyz";

fn spawn_test_controller(
    rt: &tokio::runtime::Runtime,
) -> (TempDir, SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox_root = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox_root).expect("sandbox dir");

    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root, true),
    )
    .expect("open controller");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let app = build_authenticated_router(state);

    let (addr, tx) = rt.block_on(async {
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
    });

    (dir, addr, tx)
}

#[test]
fn model_lab_and_observatory_render_wcag_tokens_and_strict_csp() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (_dir, addr, shutdown) = spawn_test_controller(&rt);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");

    for (path, expected_title, expected_snippet) in [
        (
            "/dashboard/models",
            "CognitiveOS v3 — Model Lab",
            "Model Lab &amp; Inference Benchmarks",
        ),
        (
            "/dashboard/observatory",
            "CognitiveOS v3 — System Observatory",
            "System Observatory &amp; Live Telemetry",
        ),
        (
            "/dashboard/mobile",
            "CognitiveOS Mobile Companion",
            "Quick Capture &amp; Status",
        ),
    ] {
        let url = format!("http://{addr}{path}");
        let unauth = client.get(&url).send().expect("unauth dashboard route");
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "path {path} must fail closed without auth"
        );
        let resp = client
            .get(&url)
            .bearer_auth(TOKEN)
            .send()
            .expect("get dashboard route");
        assert_eq!(resp.status(), StatusCode::OK, "path {path} must return 200");

        let csp = resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            csp.contains("default-src 'none'"),
            "path {path} must enforce strict CSP, got: {csp}"
        );

        let body = resp.text().expect("html body");
        assert!(body.contains("<html lang=\"en\">"), "{path} missing lang=en");
        assert!(
            body.contains("class=\"skip-link\" href=\"#main-content\""),
            "{path} missing skip-link"
        );
        assert!(
            body.contains("<main id=\"main-content\""),
            "{path} missing #main-content landmark"
        );
        assert!(
            body.contains("@media(prefers-color-scheme:dark)"),
            "{path} missing dark-mode design tokens"
        );
        assert!(
            body.contains("@media(prefers-reduced-motion:reduce)"),
            "{path} missing reduced-motion media query"
        );
        assert!(
            !body.contains("<script"),
            "{path} must contain zero <script> tags"
        );
        assert!(body.contains(expected_title), "{path} missing title");
        assert!(body.contains(expected_snippet), "{path} missing heading");
    }

    let _ = shutdown.send(());
}

#[test]
fn sse_events_stream_enforces_auth_and_honors_last_event_id() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (_dir, addr, shutdown) = spawn_test_controller(&rt);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");

    let url = format!("http://{addr}/v1/events/stream");

    // 1. Unauthenticated request must fail closed with 401
    let unauth = client.get(&url).send().expect("unauth sse");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Authenticated request with Last-Event-ID returns valid SSE stream payload
    let resp = client
        .get(&url)
        .bearer_auth(TOKEN)
        .header("Last-Event-ID", "1700000000000")
        .send()
        .expect("auth sse");
    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        ct.starts_with("text/event-stream"),
        "expected text/event-stream, got: {ct}"
    );
    let cc = resp
        .headers()
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert_eq!(cc, "no-cache");

    let body = resp.text().expect("sse body");
    assert!(body.contains("retry: 5000\n"), "missing retry directive");
    assert!(body.contains("event: status\n"), "missing status event");
    assert!(
        body.contains("\"resumed_from_event_id\":\"1700000000000\""),
        "missing Last-Event-ID echo in body: {body}"
    );
    assert!(
        body.contains("\"schema_version\":14"),
        "missing schema_version in body: {body}"
    );

    let _ = shutdown.send(());
}
