//! Acceptance tests for:
//! - T-047: Live connector sync UI & API (`/v1/connectors/{id}/sync`, `/dashboard/connectors/sync`)
//! - T-048: Hybrid `FailoverInferenceBackend` (primary healthy vs automatic fallback on 500/down)
//! - T-049: Real headless Chromium (`chromium 158`) loopback ATS form DOM preview & non-loopback block

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{header, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::career::chromium_cdp::{find_chromium_binary, render_loopback_ats_preview};
use cognitive_os::contracts::ContractError;
use cognitive_os::controller::ControllerService;
use cognitive_os::inference::{
    classify_note_bounded, FailoverInferenceBackend, InferenceBackend, LocalHttpLlamaBackend,
};
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use tempfile::TempDir;

const TOKEN: &str = "cogos-hybrid-chromium-token-2026-0123456789";

#[test]
fn hybrid_failover_backend_switches_to_fallback_on_primary_failure() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let primary_fail = Arc::new(Mutex::new(false));
    let flag_clone = Arc::clone(&primary_fail);

    let (p_addr, fb_addr, p_tx, fb_tx) = rt.block_on(async {
        let p_app = Router::new()
            .route("/health", get(|| async { Json(serde_json::json!({"status":"ok"})) }))
            .route(
                "/v1/chat/completions",
                post(move || {
                    let flag = Arc::clone(&flag_clone);
                    async move {
                        if *flag.lock().unwrap() {
                            (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                Json(serde_json::json!({"error": "simulated CUDA OOM"})),
                            )
                        } else {
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "choices": [{"message": {"content": "{\"category\":\"project\"}"}}],
                                    "usage": {"prompt_tokens": 12, "completion_tokens": 5}
                                })),
                            )
                        }
                    }
                }),
            );
        let fb_app = Router::new()
            .route("/health", get(|| async { Json(serde_json::json!({"status":"ok"})) }))
            .route(
                "/v1/chat/completions",
                post(|| async {
                    Json(serde_json::json!({
                        "choices": [{"message": {"content": "{\"category\":\"reminder\"}"}}],
                        "usage": {"prompt_tokens": 12, "completion_tokens": 5}
                    }))
                }),
            );

        let p_l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fb_l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p_a = p_l.local_addr().unwrap();
        let fb_a = fb_l.local_addr().unwrap();
        let (ptx, prx) = tokio::sync::oneshot::channel::<()>();
        let (ftx, frx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            axum::serve(p_l, p_app)
                .with_graceful_shutdown(async {
                    let _ = prx.await;
                })
                .await
                .unwrap();
        });
        tokio::spawn(async move {
            axum::serve(fb_l, fb_app)
                .with_graceful_shutdown(async {
                    let _ = frx.await;
                })
                .await
                .unwrap();
        });
        (p_a, fb_a, ptx, ftx)
    });

    let primary = Box::new(
        LocalHttpLlamaBackend::new_loopback(
            format!("http://{p_addr}/v1/chat/completions"),
            "bonsai-2.5-27b".into(),
            64,
            Duration::from_secs(5),
        )
        .unwrap(),
    );
    let fallback = Box::new(
        LocalHttpLlamaBackend::new_loopback(
            format!("http://{fb_addr}/v1/chat/completions"),
            "ternary-bonsai-2-4b-ptq1_0".into(),
            64,
            Duration::from_secs(5),
        )
        .unwrap(),
    );
    let hybrid = FailoverInferenceBackend::new(primary, fallback);
    assert!(!hybrid.is_test_fake());
    hybrid.health_check().unwrap();

    // When primary is healthy, primary answers (`project`)
    let res1 = classify_note_bounded(&hybrid, "Build rust binary", 1).unwrap();
    assert_eq!(res1.output.category.as_str(), "project");

    // Simulate primary 500 failure -> automatic failover to 4B resident fallback (`reminder`)
    *primary_fail.lock().unwrap() = true;
    hybrid.health_check().unwrap();
    let res2 = classify_note_bounded(&hybrid, "Remind me tomorrow", 1).unwrap();
    assert_eq!(res2.output.category.as_str(), "reminder");
    assert_eq!(res2.backend_id, "llama_http:ternary-bonsai-2-4b-ptq1_0");

    let _ = p_tx.send(());
    let _ = fb_tx.send(());
}

#[test]
fn live_connector_sync_api_and_dashboard_form_ingest_loopback_feed() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let tmp = TempDir::new().unwrap();
    let ctl = ControllerService::open(
        &tmp.path().join("sync-ui.db"),
        PolicyConfig::strict_local_slice(tmp.path().join("sandbox"), true),
    )
    .unwrap();

    let (api_addr, feed_addr, api_tx, feed_tx) = rt.block_on(async {
        let app = build_authenticated_router(ApiServerState::new(ctl, TOKEN.to_string()));
        let feed_app = Router::new().route(
            "/feed.xml",
            get(|| async {
                r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Live Sync Feed</title>
<item><title>Hybrid Dispatch Active</title><link>http://127.0.0.1/hybrid</link><description>27B GPU + 4B CPU fallback online</description></item>
</channel></rss>"#
            }),
        );

        let a_l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let f_l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let aa = a_l.local_addr().unwrap();
        let fa = f_l.local_addr().unwrap();
        let (atx, arx) = tokio::sync::oneshot::channel::<()>();
        let (ftx, frx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            axum::serve(a_l, app)
                .with_graceful_shutdown(async {
                    let _ = arx.await;
                })
                .await
                .unwrap();
        });
        tokio::spawn(async move {
            axum::serve(f_l, feed_app)
                .with_graceful_shutdown(async {
                    let _ = frx.await;
                })
                .await
                .unwrap();
        });
        (aa, fa, atx, ftx)
    });

    let base = format!("http://{api_addr}");
    let feed_host = feed_addr.to_string();
    let feed_base = format!("http://{feed_host}");
    let auth = format!("Bearer {TOKEN}");
    let client = Client::builder().timeout(Duration::from_secs(10)).build().unwrap();

    // Install & enable RSS connector via /v1/connectors
    client
        .post(format!("{base}/v1/connectors"))
        .header(header::AUTHORIZATION, &auth)
        .json(&serde_json::json!({
            "connector_id": "live-rss",
            "kind": "rss",
            "display_name": "Local Tech RSS",
            "scopes": ["research"]
        }))
        .send()
        .unwrap();
    client
        .post(format!("{base}/v1/connectors/live-rss/enable"))
        .header(header::AUTHORIZATION, &auth)
        .send()
        .unwrap();

    // Trigger real read-only sync via dashboard form (/dashboard/connectors/sync)
    let sync_page = client
        .post(format!("{base}/dashboard/connectors/sync"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("connector_id", "live-rss"),
            ("base_url", &feed_base),
            ("allowed_host", &feed_host),
            ("path_or_repo", "/feed.xml"),
            ("scope", "research"),
        ])
        .send()
        .unwrap();
    assert_eq!(sync_page.status(), StatusCode::OK);
    let html = sync_page.text().unwrap();
    assert!(html.contains("Read-only sync completed for connector live-rss"));
    assert!(html.contains("ok:rss:1"));
    assert!(!html.contains("<script>"));

    // Verify /v1/research now contains the ingested RSS item
    let report = client
        .get(format!("{base}/v1/research?scope=research&topic=Hybrid"))
        .header(header::AUTHORIZATION, &auth)
        .send()
        .unwrap()
        .json::<serde_json::Value>()
        .unwrap();
    assert_eq!(report["cited_claims"].as_array().unwrap().len(), 1);
    assert!(report["cited_claims"][0]["claim"]
        .as_str()
        .unwrap()
        .contains("Hybrid Dispatch Active"));

    let _ = api_tx.send(());
    let _ = feed_tx.send(());
}

#[test]
fn real_headless_chromium_renders_loopback_ats_form_and_blocks_external_urls() {
    // Negative check: non-loopback external URL must fail closed with PolicyDenied
    assert!(matches!(
        render_loopback_ats_preview("https://example.com/jobs/1", 10),
        Err(ContractError::PolicyDenied { .. })
    ));

    let Some(chromium_bin) = find_chromium_binary() else {
        panic!("expected chromium or chromium-browser to be installed on workstation");
    };
    assert!(chromium_bin.exists());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (ats_addr, ats_tx) = rt.block_on(async {
        let app = Router::new().route(
            "/ats/apply",
            get(|| async {
                axum::response::Html(
                    r#"<!DOCTYPE html><html><head><title>Loopback Mock ATS — Senior Rust Engineer</title></head>
                    <body><main><h1>Apply Now</h1>
                    <form method="post" action="/ats/submit">
                      <input type="text" name="full_name" />
                      <input type="email" name="email" />
                      <input type="file" name="resume" />
                      <select name="work_auth"><option value="yes">Authorized</option></select>
                      <button type="submit">Submit</button>
                    </form></main></body></html>"#,
                )
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a = l.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(l, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (a, tx)
    });

    let preview = render_loopback_ats_preview(&format!("http://{ats_addr}/ats/apply"), 20).unwrap();
    assert_eq!(preview.title, "Loopback Mock ATS — Senior Rust Engineer");
    assert_eq!(preview.form_count, 1);
    assert!(preview.field_names.contains(&"full_name".to_string()));
    assert!(preview.field_names.contains(&"email".to_string()));
    assert!(preview.field_names.contains(&"resume".to_string()));
    assert!(preview.field_names.contains(&"work_auth".to_string()));
    assert_eq!(preview.dom_sha256.len(), 64);
    assert!(preview.dom_bytes > 100);

    let _ = ats_tx.send(());
}
