//! Exercise the merged browser and JSON router with synthetic SQLite state.

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use tower::ServiceExt;

const TOKEN: &str = "synthetic-dashboard-token-0123456789";
const HOST: &str = "127.0.0.1:8787";
const ORIGIN: &str = "http://127.0.0.1:8787";

fn browser_request(method: &str, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST)
        .header(header::ACCEPT, "text/html")
}

#[tokio::test]
async fn prism_sign_in_preserves_authentication_and_pause_for_the_first_message() {
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("dashboard.db");
    let mut controller = ControllerService::open(
        &database,
        PolicyConfig::strict_local_slice(temp.path().join("artifacts"), false),
    )
    .unwrap();
    controller.set_global_pause(true, Some("synthetic check"), 1).unwrap();
    let state = ApiServerState::new(controller, TOKEN.into())
        .with_chat_inference("http://127.0.0.1:1".into(), "synthetic".into())
        .unwrap();
    let router = build_authenticated_router(state);

    let unauthed = router.clone().oneshot(
        browser_request("GET", "/dashboard/tasks").body(Body::empty()).unwrap(),
    ).await.unwrap();
    assert_eq!(unauthed.status(), StatusCode::SEE_OTHER);
    assert_eq!(unauthed.headers()[header::LOCATION], "/sign-in");

    let sign_in = |origin: &str| {
        browser_request("POST", "/sign-in")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!("secret={TOKEN}")))
            .unwrap()
    };
    let hostile = router.clone().oneshot(sign_in("https://example.invalid")).await.unwrap();
    assert_eq!(hostile.status(), StatusCode::FORBIDDEN);
    let signed_in = router.clone().oneshot(sign_in(ORIGIN)).await.unwrap();
    assert_eq!(signed_in.status(), StatusCode::SEE_OTHER);
    let assistant_path = signed_in.headers()[header::LOCATION].to_str().unwrap();
    assert_eq!(assistant_path, "/dashboard/workspace");
    let cookie_header = signed_in.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie_header.contains("HttpOnly; SameSite=Strict; Secure;"));
    let cookie = cookie_header.split(';').next().unwrap();
    let assistant = router.clone().oneshot(
        browser_request("GET", assistant_path)
            .header(header::COOKIE, cookie)
            .body(Body::empty()).unwrap(),
    ).await.unwrap();
    assert_eq!(assistant.status(), StatusCode::OK);
    assert!(assistant.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str().unwrap().contains("default-src 'none'"));
    let html = to_bytes(assistant.into_body(), 512_000).await.unwrap();
    let html = std::str::from_utf8(&html).unwrap();
    assert!(html.contains("action=\"/dashboard/assistant/start\""));
    let token = html.split_once("name=\"request_token\" value=\"").unwrap()
        .1.split_once('"').unwrap().0;
    let submit = |origin: &str| {
        browser_request("POST", "/dashboard/assistant/start")
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!("request_token={token}&content=Synthetic+paused+message")))
            .unwrap()
    };
    let cross_site = router.clone().oneshot(submit("https://example.invalid")).await.unwrap();
    assert_eq!(cross_site.status(), StatusCode::FORBIDDEN);
    let response = router.clone().oneshot(submit(ORIGIN)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 512_000).await.unwrap();
    assert!(std::str::from_utf8(&bytes).unwrap().contains("Model replies are paused."));
    let replay = router.oneshot(submit(ORIGIN)).await.unwrap();
    assert_eq!(replay.status(), StatusCode::SEE_OTHER);

    let messages = DurableStore::open(&database).unwrap()
        .get_thread_messages(&format!("assistant-{token}")).unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, "owner");
    assert_eq!(messages[0].content, "Synthetic paused message");
}
