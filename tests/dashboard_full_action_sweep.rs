//! Full `/dashboard/*` interactive form & API persistence sweep (`T-063`).
//! Exercises every advertised operator form across threads, artifacts, compartments,
//! connectors, workflows + graph, project Kanban, research, decisions, search,
//! mobile capture, Model Lab, and System Observatory through real HTTP + SQLite.

use std::net::SocketAddr;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-dashboard-full-sweep-token-2026-abcdef";

fn spawn_controller(
    rt: &tokio::runtime::Runtime,
) -> (TempDir, SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, true),
    )
    .expect("open controller");
    let app = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    let (addr, tx) = rt.block_on(async {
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
    });
    (dir, addr, tx)
}

#[test]
fn every_dashboard_form_action_persists_and_returns_valid_csp_html() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (_dir, addr, shutdown) = spawn_controller(&rt);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");
    let base = format!("http://{addr}");

    // 1. Threads + Messages + Artifacts + SHA Verify
    let r = client
        .post(format!("{base}/dashboard/threads"))
        .bearer_auth(TOKEN)
        .form(&[
            ("thread_id", "thr-sweep-1"),
            ("scope", "personal"),
            ("title", "Sweep Thread"),
            ("model_id", "ternary-bonsai-2-9b-ptq1_0"),
        ])
        .send()
        .expect("create thread");
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.text().unwrap().contains("Sweep Thread"));

    let r = client
        .post(format!("{base}/dashboard/threads/message"))
        .bearer_auth(TOKEN)
        .form(&[
            ("thread_id", "thr-sweep-1"),
            ("role", "owner"),
            ("content", "Verify message durability"),
        ])
        .send()
        .expect("append msg");
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.text().unwrap().contains("Verify message durability"));

    let r = client
        .post(format!("{base}/dashboard/artifacts"))
        .bearer_auth(TOKEN)
        .form(&[
            ("artifact_id", "art-sweep-1"),
            ("scope", "personal"),
            ("title", "Sweep Plan"),
            ("format", "markdown"),
            ("content", "# Plan\nDeterministic step 1"),
        ])
        .send()
        .expect("save artifact");
    assert_eq!(r.status(), StatusCode::OK);

    let arts: serde_json::Value = client
        .get(format!("{base}/v1/artifacts?scope=personal"))
        .bearer_auth(TOKEN)
        .send()
        .expect("list artifacts")
        .json()
        .expect("artifacts json");
    let sha = arts[0]["content_sha256"]
        .as_str()
        .expect("sha256")
        .to_string();

    let r = client
        .post(format!("{base}/dashboard/artifacts/verify"))
        .bearer_auth(TOKEN)
        .form(&[
            ("artifact_id", "art-sweep-1"),
            ("expected_sha256", sha.as_str()),
        ])
        .send()
        .expect("verify artifact");
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.text().unwrap().contains("verified"));

    // 2. Compartments + Grant + Connectors Install / Enable / Disable / Revoke
    for (cid, name, kind, scope) in [
        ("cmp-work", "Work", "project", "work"),
        ("cmp-pers", "Personal", "personal", "personal"),
    ] {
        let r = client
            .post(format!("{base}/dashboard/compartments"))
            .bearer_auth(TOKEN)
            .form(&[
                ("compartment_id", cid),
                ("name", name),
                ("kind", kind),
                ("scope", scope),
            ])
            .send()
            .expect("create compartment");
        assert_eq!(r.status(), StatusCode::OK);
    }

    let r = client
        .post(format!("{base}/dashboard/compartments/grant"))
        .bearer_auth(TOKEN)
        .form(&[("from_id", "cmp-work"), ("to_id", "cmp-pers")])
        .send()
        .expect("grant compartment");
    assert_eq!(r.status(), StatusCode::OK);

    let r = client
        .post(format!("{base}/dashboard/connectors/install"))
        .bearer_auth(TOKEN)
        .form(&[
            ("connector_id", "conn-rss-sweep"),
            ("kind", "rss"),
            ("display_name", "Synthetic RSS"),
            ("scopes", "personal"),
        ])
        .send()
        .expect("install connector");
    assert_eq!(r.status(), StatusCode::OK);

    for act in ["enable", "disable", "revoke"] {
        let r = client
            .post(format!("{base}/dashboard/connectors/action"))
            .bearer_auth(TOKEN)
            .form(&[("connector_id", "conn-rss-sweep"), ("action", act)])
            .send()
            .expect("connector action");
        assert_eq!(r.status(), StatusCode::OK, "connector action {act} failed");
    }

    // 3. Workflows Save + Graph + Dry-Run Test + Activate + Trigger
    let wf_json = serde_json::json!({
        "workflow_id": "wf-sweep-1",
        "version": 1,
        "schema_version": 1,
        "trigger_event_kind": "manual.sweep",
        "required_scopes": ["personal"],
        "max_loop_iterations": 1,
        "steps": [
            {
                "step_id": "step_a",
                "action_kind": "classify_note",
                "depends_on": [],
                "irreversible_external": false
            }
        ]
    })
    .to_string();

    let r = client
        .post(format!("{base}/dashboard/workflows"))
        .bearer_auth(TOKEN)
        .form(&[("definition_json", wf_json.as_str())])
        .send()
        .expect("save workflow");
    assert_eq!(r.status(), StatusCode::OK);

    let graph = client
        .get(format!("{base}/dashboard/workflows/wf-sweep-1/1"))
        .bearer_auth(TOKEN)
        .send()
        .expect("workflow graph");
    assert_eq!(graph.status(), StatusCode::OK);
    assert!(graph.text().unwrap().contains("wf-step-step_a"));

    for act in ["test", "activate"] {
        let r = client
            .post(format!("{base}/dashboard/workflows/action"))
            .bearer_auth(TOKEN)
            .form(&[
                ("workflow_id", "wf-sweep-1"),
                ("version", "1"),
                ("action", act),
            ])
            .send()
            .expect("workflow action");
        assert_eq!(r.status(), StatusCode::OK, "workflow action {act} failed");
    }

    let trig = client
        .post(format!("{base}/v1/workflows/wf-sweep-1/trigger"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "trigger_event_id": "evt-sweep-1",
            "state_json": "{}"
        }))
        .send()
        .expect("trigger workflow");
    assert_eq!(trig.status(), StatusCode::OK, "workflow trigger failed");

    // 4. Projects Kanban Create + Add Item + Move Lane
    let r = client
        .post(format!("{base}/dashboard/projects"))
        .bearer_auth(TOKEN)
        .form(&[
            ("project_id", "proj-sweep-1"),
            ("scope", "personal"),
            ("name", "Sweep Board"),
        ])
        .send()
        .expect("create project");
    assert_eq!(r.status(), StatusCode::OK);

    let r = client
        .post(format!("{base}/dashboard/projects/items"))
        .bearer_auth(TOKEN)
        .form(&[
            ("project_id", "proj-sweep-1"),
            ("item_id", "item-sweep-1"),
            ("title", "Verify Kanban"),
            ("lane", "todo"),
        ])
        .send()
        .expect("add project item");
    assert_eq!(r.status(), StatusCode::OK);

    let r = client
        .post(format!("{base}/dashboard/projects/items/move"))
        .bearer_auth(TOKEN)
        .form(&[("item_id", "item-sweep-1"), ("new_lane", "done")])
        .send()
        .expect("move project item");
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.text().unwrap().contains("Verify Kanban"));

    // 5. Research Ingest + Decisions Record + Intelligence View
    let r = client
        .post(format!("{base}/dashboard/research"))
        .bearer_auth(TOKEN)
        .form(&[
            ("scope", "personal"),
            ("url", "https://example.invalid/sweep-source"),
            ("excerpt", "Verified synthetic benchmark source excerpt."),
        ])
        .send()
        .expect("ingest research");
    assert_eq!(r.status(), StatusCode::OK);

    let r = client
        .post(format!("{base}/dashboard/decisions"))
        .bearer_auth(TOKEN)
        .form(&[
            ("decision_id", "dec-sweep-1"),
            ("scope", "personal"),
            ("choice", "Use 9B Vulkan for unattended daemon"),
            ("alternatives", "27B CUDA, 4B Vulkan"),
            ("evidence_refs", "var/phase11-results/9b.json"),
        ])
        .send()
        .expect("record decision");
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.text().unwrap().contains("Use 9B Vulkan"));

    // 6. Universal Search + Mobile + Models + Observatory GETs all return 200 + strict CSP
    for path in [
        "/dashboard",
        "/dashboard/mobile",
        "/dashboard/search?q=Sweep&scope=personal",
        "/dashboard/workspace?thread_id=thr-sweep-1",
        "/dashboard/connectors",
        "/dashboard/workflows",
        "/dashboard/projects",
        "/dashboard/intelligence?scope=personal",
        "/dashboard/models",
        "/dashboard/observatory",
    ] {
        let resp = client
            .get(format!("{base}{path}"))
            .bearer_auth(TOKEN)
            .send()
            .expect("get dashboard page");
        assert_eq!(resp.status(), StatusCode::OK, "GET {path} failed");
        let csp = resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(csp.contains("default-src 'none'"), "GET {path} missing CSP");
    }

    let _ = shutdown.send(());
}
