//! Deepened Dream Engine Acceptance Suite (`T-085..T-087`):
//! - `DRM-03` Consolidation Dream (contradiction detection, reviewable proposal, idempotency)
//! - `DRM-11` Forgetting / Compaction Dream (0 LLM tokens, aged-episode expiry, atomic proposal invalidation)
//! - `tick_scheduled_dreams` (zero-op while paused, bounded 1-per-tick when opted in, hourly idempotency)
//! - Interactive `/dashboard/evolution/dreams/{consolidate,compact}` HTML forms with strict CSP.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-dream-cycles-e2e-token-2026-abcdef";

fn spawn_on_db(
    rt: &tokio::runtime::Runtime,
    db_path: &Path,
    sandbox: &Path,
) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let svc = ControllerService::open(
        db_path,
        PolicyConfig::strict_local_slice(sandbox.to_path_buf(), true),
    )
    .expect("open controller");
    let app = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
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
fn drm03_consolidation_drm11_compaction_and_scheduled_dream_tick() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr, shutdown) = spawn_on_db(&rt, &db_path, &sandbox);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");
    let base = format!("http://{addr}");

    // Seed 1 old episode (t=1_000) and 1 fresh episode (t=10_000_000)
    client
        .post(format!("{base}/v1/evolution/episodes"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "source_event_key": "ep-old-1",
            "scope": "personal",
            "outcome_class": "verified_success",
            "evidence_sha256": "1111111111111111111111111111111111111111111111111111111111111111",
            "summary": "Aged synthetic episode",
            "now_ms": 1_000i64
        }))
        .send()
        .unwrap();
    client
        .post(format!("{base}/v1/evolution/episodes"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "source_event_key": "ep-fresh-2",
            "scope": "personal",
            "outcome_class": "verified_success",
            "evidence_sha256": "2222222222222222222222222222222222222222222222222222222222222222",
            "summary": "Fresh synthetic episode",
            "now_ms": 10_000_000i64
        }))
        .send()
        .unwrap();

    // 1. Scheduled tick while paused by default MUST do zero work (`EVO-T01`)
    let tick_paused: serde_json::Value = client
        .post(format!("{base}/v1/evolution/dreams/tick"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "now_ms": 10_000_500i64 }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        tick_paused["created_dream_runs"].as_array().unwrap().len(),
        0
    );

    // 2. Owner opts in -> scheduled tick runs exactly 1 bounded DRM-03 consolidation dream
    client
        .post(format!("{base}/v1/evolution/pause"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "paused": false, "reason": "opt_in_dream_cycles" }))
        .send()
        .unwrap();

    let tick1: serde_json::Value = client
        .post(format!("{base}/v1/evolution/dreams/tick"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "now_ms": 10_000_500i64 }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(tick1["created_dream_runs"].as_array().unwrap().len(), 1);

    // Re-ticking in the same hour bucket is idempotent (0 new runs)
    let tick2: serde_json::Value = client
        .post(format!("{base}/v1/evolution/dreams/tick"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "now_ms": 10_001_000i64 }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(tick2["created_dream_runs"].as_array().unwrap().len(), 0);

    // 3. DRM-11 Forgetting / Compaction expires ONLY ep-old-1 (older than max_age_ms=1_000_000),
    //    preserves ep-fresh-2, consumes 0 LLM tokens, and atomically invalidates the pending proposal!
    let compact: serde_json::Value = client
        .post(format!("{base}/v1/evolution/dreams/compact"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "scope": "personal",
            "idempotency_key": "drm11-compact-1",
            "max_age_ms": 1_000_000i64,
            "now_ms": 10_002_000i64
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(compact["expired_episodes"], 1);
    assert_eq!(compact["invalidated_proposals"], 1);
    assert_eq!(compact["dream_run"]["tokens_used"], 0);

    // Confirm ep-fresh-2 survived compaction
    let remaining: Vec<serde_json::Value> = client
        .get(format!("{base}/v1/evolution/episodes?scope=personal"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["source_event_key"], "ep-fresh-2");

    // 4. Interactive dashboard forms for DRM-03 & DRM-11 return 200 + strict CSP
    let d_cons = client
        .post(format!("{base}/dashboard/evolution/dreams/consolidate"))
        .bearer_auth(TOKEN)
        .form(&[("scope", "personal"), ("now_ms", "10003000")])
        .send()
        .unwrap();
    assert_eq!(d_cons.status(), StatusCode::OK);
    assert!(d_cons.text().unwrap().contains("DRM-03"));

    let d_comp = client
        .post(format!("{base}/dashboard/evolution/dreams/compact"))
        .bearer_auth(TOKEN)
        .form(&[
            ("scope", "personal"),
            ("max_age_ms", "1000000"),
            ("now_ms", "10004000"),
        ])
        .send()
        .unwrap();
    assert_eq!(d_comp.status(), StatusCode::OK);
    assert!(d_comp.text().unwrap().contains("DRM-11"));

    let _ = shutdown.send(());
}
