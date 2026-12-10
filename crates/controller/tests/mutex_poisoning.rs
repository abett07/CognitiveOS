//! H-04 (RQ-06) regression: a poisoned controller mutex must fail closed
//! with a well-formed 500 envelope instead of panicking every subsequent
//! handler, and the server must stay up. Uses a real `ControllerService` on
//! a disposable temp DB and real HTTP over loopback; never touches the live
//! DB or production services.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

const TOKEN: &str = "test-bearer-token-0123456789";

/// Minimal blocking HTTP/1.1 GET over loopback. Returns (status, body).
/// Reads exactly one framed response (headers + Content-Length body) and
/// does not wait for the server to close the connection, since hyper may
/// keep it alive for reuse.
fn http_get(addr: std::net::SocketAddr, path: &str, token: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect to test server");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .expect("set write timeout");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    )
    .expect("write test request");
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    // Read until the end of the headers.
    let header_end = loop {
        let n = stream.read(&mut chunk).expect("read test response headers");
        assert!(n > 0, "server closed connection before responding");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
        {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .expect("status line")
        .parse()
        .expect("status code");
    let content_length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse().ok()
            } else {
                None
            }
        })
        .expect("response carries content-length");
    while buf.len() < header_end + content_length {
        let n = stream.read(&mut chunk).expect("read test response body");
        assert!(n > 0, "server closed connection mid-body");
        buf.extend_from_slice(&chunk[..n]);
    }
    let body =
        String::from_utf8_lossy(&buf[header_end..header_end + content_length]).into_owned();
    (status, body)
}

/// Blocking HTTP calls must run on the blocking pool: the test future
/// shares the runtime with the server task, so a blocking socket read on a
/// runtime worker would starve the server.
async fn http_get_async(addr: std::net::SocketAddr, path: &'static str) -> (u16, String) {
    tokio::task::spawn_blocking(move || http_get(addr, path, TOKEN))
        .await
        .expect("http_get task")
}

#[tokio::test(flavor = "multi_thread")]
async fn poisoned_controller_mutex_returns_500_envelope_and_server_stays_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, false),
    )
    .expect("open ControllerService on temp DB");
    let state = ApiServerState::new(svc, TOKEN.to_string());
    let router = build_authenticated_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve test router");
    });

    // Happy path first: behaviour is identical before poisoning.
    let (status, body) = http_get_async(addr, "/v1/system/health").await;
    assert_eq!(status, 200, "pre-poison /v1/system/health body: {body}");

    // Poison the controller mutex: panic in a thread while holding it.
    let controller = Arc::clone(&state.controller);
    let poisoner = std::thread::spawn(move || {
        let _guard = controller.lock().unwrap();
        panic!("H-04 test: intentional controller-mutex poison");
    });
    assert!(poisoner.join().is_err(), "poisoning thread should panic");

    // Subsequent controller calls fail closed with a well-formed 500
    // envelope -- not a panic, not a dropped connection -- and repeat
    // calls keep failing closed the same way (no inconsistent state is
    // served, no recovery is attempted).
    for _ in 0..2 {
        let (status, body) = http_get_async(addr, "/v1/system/health").await;
        assert_eq!(status, 500, "post-poison /v1/system/health body: {body}");
        assert!(
            body.contains("poisoned"),
            "500 body must name the poisoning: {body}"
        );
        let value: serde_json::Value =
            serde_json::from_str(&body).expect("500 body is well-formed JSON");
        assert!(
            value.get("error").is_some(),
            "500 body must carry the error envelope: {body}"
        );
    }

    // An endpoint that does not take the controller lock still answers,
    // proving the process and handler path are alive after the poison.
    let (status, body) = http_get_async(addr, "/v1/health").await;
    assert_eq!(status, 200, "post-poison /v1/health body: {body}");

    server.abort();
}
