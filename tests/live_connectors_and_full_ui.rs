//! End-to-end integration tests for:
//! - T-043: Full Dashboard UI Surface (`/dashboard/*`, `/v1/*` JSON, CSP headers, XSS escaping,
//!          hostile Origin CSRF rejection, webhook replay dedup).
//! - T-044: Optional Live External Connector Adapters (`crates/connectors`) tested against
//!          real local loopback `axum` mock HTTP servers (RSS/Atom, GitHub/Gitea REST,
//!          Home Assistant REST, CalDAV/ICS) with disabled-by-default and write/safety gating.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::{header, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::connectors::caldav::sync_ics_feed;
use cognitive_os::connectors::git_forge::{post_issue_comment, sync_repo_issues};
use cognitive_os::connectors::home_assistant::{call_service, fetch_entity_states};
use cognitive_os::connectors::rss::sync_rss_or_atom_feed;
use cognitive_os::connectors::ConnectorHttpConfig;
use cognitive_os::contracts::{ContractError, SubmitGoalRequest};
use cognitive_os::controller::ControllerService;
use cognitive_os::memory::DurableStore;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use tempfile::TempDir;

const TOKEN: &str = "cogos-full-ui-and-connectors-token-2026-abcdef";

#[derive(Default)]
struct MockUpstreamState {
    rss_rev: u32,
    posted_comments: Vec<String>,
    ha_calls: Vec<serde_json::Value>,
}

fn spawn_mock_upstream(rt: &tokio::runtime::Runtime) -> (SocketAddr, tokio::sync::oneshot::Sender<()>, Arc<Mutex<MockUpstreamState>>) {
    let shared = Arc::new(Mutex::new(MockUpstreamState::default()));
    let state_clone = Arc::clone(&shared);
    let (addr, tx) = rt.block_on(async {
        let app = Router::new()
            .route(
                "/feed.xml",
                get(|State(st): State<Arc<Mutex<MockUpstreamState>>>| async move {
                    let rev = st.lock().unwrap().rss_rev;
                    let summary = if rev == 0 {
                        "Initial Rust 2026 sovereign runtime benchmark"
                    } else {
                        "Updated Rust 2026 sovereign runtime benchmark revision 2"
                    };
                    format!(
                        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Local Tech Feed</title>
<item><title>CognitiveOS Feed</title><link>http://127.0.0.1/article-1</link><description>{summary}</description></item>
</channel></rss>"#
                    )
                }),
            )
            .route(
                "/repos/{owner}/{repo}/issues",
                get(|| async {
                    Json(serde_json::json!([
                        {
                            "number": 42,
                            "title": "Harden connector allowlist",
                            "html_url": "https://git.local/owner/repo/issues/42",
                            "state": "open"
                        }
                    ]))
                }),
            )
            .route(
                "/repos/{owner}/{repo}/issues/{num}/comments",
                post(
                    |State(st): State<Arc<Mutex<MockUpstreamState>>>,
                     AxumPath((_o, _r, num)): AxumPath<(String, String, u64)>,
                     Json(body): Json<serde_json::Value>| async move {
                        let txt = body["body"].as_str().unwrap_or("").to_string();
                        st.lock().unwrap().posted_comments.push(format!("#{num}:{txt}"));
                        Json(serde_json::json!({ "id": 9001, "body": txt }))
                    },
                ),
            )
            .route(
                "/api/states",
                get(|| async {
                    Json(serde_json::json!([
                        { "entity_id": "sensor.office_temp", "state": "21.8", "attributes": { "unit": "C" } },
                        { "entity_id": "light.desk", "state": "off", "attributes": {} }
                    ]))
                }),
            )
            .route(
                "/api/services/{domain}/{service}",
                post(
                    |State(st): State<Arc<Mutex<MockUpstreamState>>>,
                     AxumPath((domain, service)): AxumPath<(String, String)>,
                     Json(payload): Json<serde_json::Value>| async move {
                        st.lock().unwrap().ha_calls.push(serde_json::json!({
                            "domain": domain,
                            "service": service,
                            "payload": payload
                        }));
                        Json(serde_json::json!([{ "result": "ok" }]))
                    },
                ),
            )
            .route(
                "/cal/personal.ics",
                get(|| async {
                    "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
UID:evt-alpha\r\n\
SUMMARY:Architecture Review\r\n\
DTSTART:20261209T140000Z\r\n\
DTEND:20261209T150000Z\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:evt-beta\r\n\
SUMMARY:Dentist Overlap\r\n\
DTSTART:20261209T143000Z\r\n\
DTEND:20261209T153000Z\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n"
                }),
            )
            .with_state(state_clone);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });
    (addr, tx, shared)
}

#[test]
fn live_connectors_enforce_opt_in_allowlist_and_approval_gates() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (mock_addr, shutdown_tx, mock_state) = spawn_mock_upstream(&rt);

    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("connectors.db");
    let mut store = DurableStore::open(&db_path).unwrap();
    let now = 1_700_000_000_000i64;
    let host_port = mock_addr.to_string();
    let base_url = format!("http://{host_port}");

    // 1. Install all 4 connectors (must start disabled by default!)
    store
        .install_connector("conn-rss", "rss", "Tech RSS", &["research".into()], None, now)
        .unwrap();
    store
        .install_connector(
            "conn-git",
            "git_forge",
            "Local Forge",
            &["engineering".into()],
            None,
            now,
        )
        .unwrap();
    store
        .install_connector(
            "conn-ha",
            "home_assistant",
            "Home Assistant",
            &["home".into()],
            None,
            now,
        )
        .unwrap();
    store
        .install_connector("conn-ics", "ics", "Personal CalDAV", &["personal".into()], None, now)
        .unwrap();

    // Negative check: disabled connector is rejected
    let rss_cfg = ConnectorHttpConfig {
        connector_id: "conn-rss".into(),
        base_url: base_url.clone(),
        allowed_hosts: vec![host_port.clone()],
        ..Default::default()
    };
    assert!(matches!(
        sync_rss_or_atom_feed(&mut store, &rss_cfg, "/feed.xml", "research", now),
        Err(ContractError::PolicyDenied { .. })
    ));

    // Negative check: SSRF / unlisted host rejected even after enabling
    store.set_connector_enabled("conn-rss", true, now).unwrap();
    let bad_host_cfg = ConnectorHttpConfig {
        connector_id: "conn-rss".into(),
        base_url: base_url.clone(),
        allowed_hosts: vec!["only.allowed.invalid".into()],
        ..Default::default()
    };
    assert!(matches!(
        sync_rss_or_atom_feed(&mut store, &bad_host_cfg, "/feed.xml", "research", now),
        Err(ContractError::PolicyDenied { .. })
    ));

    // RSS rev 1 ingest -> changed=true; immediate re-sync -> changed=false; bump rev -> changed=true rev=2
    let r1 = sync_rss_or_atom_feed(&mut store, &rss_cfg, "/feed.xml", "research", now + 1).unwrap();
    assert_eq!(r1.items_parsed, 1);
    assert!(r1.results[0].changed);
    assert_eq!(r1.results[0].revision, 1);

    let r2 = sync_rss_or_atom_feed(&mut store, &rss_cfg, "/feed.xml", "research", now + 2).unwrap();
    assert!(!r2.results[0].changed);

    mock_state.lock().unwrap().rss_rev = 1;
    let r3 = sync_rss_or_atom_feed(&mut store, &rss_cfg, "/feed.xml", "research", now + 3).unwrap();
    assert!(r3.results[0].changed);
    assert_eq!(r3.results[0].revision, 2);

    // 2. GitHub / Gitea read-only sync + write gating
    store.set_connector_enabled("conn-git", true, now).unwrap();
    let mut git_cfg = ConnectorHttpConfig {
        connector_id: "conn-git".into(),
        base_url: base_url.clone(),
        allowed_hosts: vec![host_port.clone()],
        allow_writes: false,
        ..Default::default()
    };
    let git_rep =
        sync_repo_issues(&mut store, &git_cfg, "owner", "repo", "engineering", now + 4).unwrap();
    assert_eq!(git_rep.fetched, 1);

    // Write blocked when allow_writes=false and again when missing approval_ref
    assert!(matches!(
        post_issue_comment(
            &mut store,
            &git_cfg,
            "owner",
            "repo",
            42,
            "engineering",
            "hello",
            Some("appr-1"),
            now + 5
        ),
        Err(ContractError::PolicyDenied { .. })
    ));
    git_cfg.allow_writes = true;
    assert!(matches!(
        post_issue_comment(
            &mut store,
            &git_cfg,
            "owner",
            "repo",
            42,
            "engineering",
            "hello",
            None,
            now + 6
        ),
        Err(ContractError::PolicyDenied { .. })
    ));
    let posted = post_issue_comment(
        &mut store,
        &git_cfg,
        "owner",
        "repo",
        42,
        "engineering",
        "verified patch",
        Some("appr-git-42"),
        now + 7,
    )
    .unwrap();
    assert_eq!(posted["id"], 9001);
    assert_eq!(mock_state.lock().unwrap().posted_comments.len(), 1);

    // 3. Home Assistant read-only states + safety-critical service call gate
    store.set_connector_enabled("conn-ha", true, now).unwrap();
    let mut ha_cfg = ConnectorHttpConfig {
        connector_id: "conn-ha".into(),
        base_url: base_url.clone(),
        allowed_hosts: vec![host_port.clone()],
        allow_writes: true,
        ..Default::default()
    };
    let states = fetch_entity_states(&mut store, &ha_cfg, "home", now + 8).unwrap();
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].entity_id, "sensor.office_temp");

    assert!(matches!(
        call_service(
            &mut store,
            &ha_cfg,
            "home",
            "light",
            "turn_on",
            &serde_json::json!({"entity_id": "light.desk"}),
            None,
            now + 9
        ),
        Err(ContractError::PolicyDenied { .. })
    ));
    let ha_res = call_service(
        &mut store,
        &ha_cfg,
        "home",
        "light",
        "turn_on",
        &serde_json::json!({"entity_id": "light.desk"}),
        Some("appr-ha-light"),
        now + 10,
    )
    .unwrap();
    assert_eq!(ha_res[0]["result"], "ok");
    assert_eq!(mock_state.lock().unwrap().ha_calls.len(), 1);
    ha_cfg.allow_writes = false;

    // 4. ICS / CalDAV sync + conflict detection
    store.set_connector_enabled("conn-ics", true, now).unwrap();
    let ics_cfg = ConnectorHttpConfig {
        connector_id: "conn-ics".into(),
        base_url,
        allowed_hosts: vec![host_port],
        ..Default::default()
    };
    let cal_rep = sync_ics_feed(
        &mut store,
        &ics_cfg,
        "/cal/personal.ics",
        "personal",
        "UTC",
        now + 11,
    )
    .unwrap();
    assert_eq!(cal_rep.processed, 2);
    assert_eq!(cal_rep.conflicts.len(), 1);

    let _ = shutdown_tx.send(());
}

#[test]
fn full_ui_surface_and_extended_v1_endpoints_are_csp_and_csrf_hardened() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("full-ui.db");
    let sandbox = tmp.path().join("sandbox");
    let mut ctl =
        ControllerService::open(&db_path, PolicyConfig::strict_local_slice(sandbox, true)).unwrap();

    // Seed a goal in `personal` so universal search + period review have real state
    ctl.submit_goal_request(
        &SubmitGoalRequest {
            request_id: "req-search-seed".into(),
            owner: "owner".into(),
            scope: "personal".into(),
            goal_kind: "classify_note".into(),
            input_ref: "quantum-notes.md".into(),
            input_bytes: b"quantum note body".to_vec(),
            priority: 50,
        },
        1_700_000_000_000,
    )
    .unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (addr, shutdown_tx) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = build_authenticated_router(ApiServerState::new(ctl, TOKEN.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    let base = format!("http://{addr}");
    let client = Client::builder().timeout(Duration::from_secs(5)).build().unwrap();
    let auth = format!("Bearer {TOKEN}");

    // 1. CSRF / Hostile Origin blocked on new dashboard POST forms (HTTP 403)
    let csrf_resp = client
        .post(format!("{base}/dashboard/projects"))
        .header(header::AUTHORIZATION, &auth)
        .header(header::ORIGIN, "https://evil.example")
        .form(&[("project_id", "p-evil"), ("scope", "personal"), ("name", "Evil")])
        .send()
        .unwrap();
    assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);

    // 2. Universal Search page + /v1/search + XSS escaping
    let search_html = client
        .get(format!("{base}/dashboard/search?q=quantum&scope=personal"))
        .header(header::AUTHORIZATION, &auth)
        .send()
        .unwrap();
    assert_eq!(search_html.status(), StatusCode::OK);
    let csp = search_html
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(csp.contains("default-src 'none'"));
    let body = search_html.text().unwrap();
    assert!(body.contains("quantum-notes.md"));
    assert!(!body.contains("<script>"));

    // 3. Threads & Artifacts Workspace (+ XSS escaping test)
    let xss_title = "Design <script>alert(1)</script>";
    let ws_create = client
        .post(format!("{base}/dashboard/threads"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("thread_id", "th-1"),
            ("scope", "personal"),
            ("title", xss_title),
            ("model_id", "bonsai-2.5-27b"),
        ])
        .send()
        .unwrap();
    assert_eq!(ws_create.status(), StatusCode::OK);
    let ws_body = ws_create.text().unwrap();
    assert!(!ws_body.contains("<script>"));
    assert!(ws_body.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

    let art_resp = client
        .post(format!("{base}/v1/artifacts"))
        .header(header::AUTHORIZATION, &auth)
        .json(&serde_json::json!({
            "artifact_id": "art-1",
            "scope": "personal",
            "title": "Architecture Spec",
            "format": "markdown",
            "content": "# Draft v1",
            "now_ms": 1700000000100i64
        }))
        .send()
        .unwrap()
        .json::<serde_json::Value>()
        .unwrap();
    let sha = art_resp["content_sha256"].as_str().unwrap();
    let verified = client
        .post(format!("{base}/v1/artifacts/art-1/1/verify"))
        .header(header::AUTHORIZATION, &auth)
        .json(&serde_json::json!({ "expected_sha256": sha }))
        .send()
        .unwrap()
        .json::<serde_json::Value>()
        .unwrap();
    assert_eq!(verified["status"], "verified");

    // 4. Compartments & Connectors UI + JSON API
    let comp_page = client
        .post(format!("{base}/dashboard/compartments"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("compartment_id", "comp-pers"),
            ("name", "Personal"),
            ("kind", "personal"),
            ("scope", "personal"),
        ])
        .send()
        .unwrap();
    assert_eq!(comp_page.status(), StatusCode::OK);
    assert!(!comp_page.text().unwrap().contains("<script>"));

    let conn_install = client
        .post(format!("{base}/dashboard/connectors/install"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("connector_id", "c-demo"),
            ("kind", "rss"),
            ("display_name", "Demo Feed"),
            ("scopes", "research"),
        ])
        .send()
        .unwrap();
    assert_eq!(conn_install.status(), StatusCode::OK);
    assert!(conn_install.text().unwrap().contains("disabled"));

    // 5. Workflows + Visual Graph + Webhook Replay Deduplication
    let wf_json = serde_json::json!({
        "workflow_id": "wf-web",
        "version": 1,
        "schema_version": 1,
        "trigger_event_kind": "webhook",
        "required_scopes": ["research"],
        "max_loop_iterations": 4,
        "steps": [
            { "step_id": "ingest", "action_kind": "read_rss", "depends_on": [], "irreversible_external": false },
            { "step_id": "notify", "action_kind": "local_notify", "depends_on": ["ingest"], "irreversible_external": false }
        ]
    });
    let wf_save = client
        .post(format!("{base}/dashboard/workflows"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[("definition_json", &wf_json.to_string())])
        .send()
        .unwrap();
    assert_eq!(wf_save.status(), StatusCode::OK);
    let wf_save_body = wf_save.text().unwrap();
    assert!(wf_save_body.contains("wf-step-ingest"));
    assert!(!wf_save_body.contains("<script>"));

    let graph_page = client
        .get(format!("{base}/dashboard/workflows/wf-web/1"))
        .header(header::AUTHORIZATION, &auth)
        .send()
        .unwrap();
    assert_eq!(graph_page.status(), StatusCode::OK);
    assert!(graph_page.text().unwrap().contains("depends_on: ingest"));

    assert_eq!(
        client
            .post(format!("{base}/v1/workflows/wf-web/1/test"))
            .header(header::AUTHORIZATION, &auth)
            .json(&BTreeMap::<String, String>::new())
            .send()
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client
            .post(format!("{base}/v1/workflows/wf-web/1/activate"))
            .header(header::AUTHORIZATION, &auth)
            .send()
            .unwrap()
            .status(),
        StatusCode::OK
    );

    let wh1 = client
        .post(format!("{base}/v1/webhooks/github"))
        .header(header::AUTHORIZATION, &auth)
        .json(&serde_json::json!({
            "event_id": "evt-001",
            "workflow_id": "wf-web",
            "state_json": "{\"pr\":12}"
        }))
        .send()
        .unwrap()
        .json::<serde_json::Value>()
        .unwrap();
    assert_eq!(wh1["deduplicated_replay"], false);

    let wh2 = client
        .post(format!("{base}/v1/webhooks/github"))
        .header(header::AUTHORIZATION, &auth)
        .json(&serde_json::json!({
            "event_id": "evt-001",
            "workflow_id": "wf-web",
            "state_json": "{\"pr\":12}"
        }))
        .send()
        .unwrap()
        .json::<serde_json::Value>()
        .unwrap();
    assert_eq!(wh2["deduplicated_replay"], true);
    assert_eq!(wh1["workflow_run"]["run_id"], wh2["workflow_run"]["run_id"]);

    // 6. Projects Kanban Board + Intelligence Page (Research, Decisions, Period Review)
    client
        .post(format!("{base}/dashboard/projects"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[("project_id", "p1"), ("scope", "personal"), ("name", "Pi Rollout")])
        .send()
        .unwrap();
    client
        .post(format!("{base}/dashboard/projects/items"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("project_id", "p1"),
            ("item_id", "it-1"),
            ("title", "Deploy v11"),
            ("lane", "todo"),
        ])
        .send()
        .unwrap();
    let moved_html = client
        .post(format!("{base}/dashboard/projects/items/move"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[("item_id", "it-1"), ("new_lane", "done")])
        .send()
        .unwrap()
        .text()
        .unwrap();
    assert!(moved_html.contains("Deploy v11"));

    let intel_res = client
        .post(format!("{base}/dashboard/research"))
        .header(header::AUTHORIZATION, &auth)
        .form(&[
            ("scope", "personal"),
            ("url", "https://spec.local/v3"),
            ("excerpt", "Pi 4B stays below 55C on ext4"),
        ])
        .send()
        .unwrap();
    assert_eq!(intel_res.status(), StatusCode::OK);
    let intel_body = intel_res.text().unwrap();
    assert!(intel_body.contains("Pi 4B stays below 55C on ext4"));
    assert!(!intel_body.contains("<script>"));

    let _ = shutdown_tx.send(());
}
