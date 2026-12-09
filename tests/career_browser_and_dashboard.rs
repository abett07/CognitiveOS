//! T-014 end-to-end verification of:
//! 1. Local HTML mock ATS fixtures served over loopback HTTP (`greenhouse_mock.html`, `lever_mock.html`, `ashby_mock.html`),
//! 2. Deterministic HTML DOM extraction matching canonical ATS contracts + CAPTCHA blocking,
//! 3. Authenticated remote Career API / scoped extension preparation boundary (`GET /v1/career/profiles`,
//!    `POST /v1/career/prepare`, `POST /v1/career/mock/{id}/decide`, `POST /v1/career/briefs/{id}/followup`),
//! 4. Interactive `/dashboard` HTML approval, reconciliation, and interview-date Inbox follow-up forms,
//! 5. Real physical résumé file staging + `multipart/form-data` HTTP file upload + receipt verification.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::HeaderMap;
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_os::api::{build_authenticated_router, ApiServerState, RemoteControllerClient};
use cognitive_os::career::html_ats::{
    build_multipart_form_body, parse_html_ats_page, stage_frozen_resume_file,
};
use cognitive_os::career::mock_ats::State as MockState;
use cognitive_os::career::{CandidateProfile, JobPosting, MockDecisionWire};
use cognitive_os::contracts::sha256_hex;
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use tempfile::TempDir;

const API_TOKEN: &str = "cogos-career-browser-test-token-0123456789abcdef";

#[derive(Default)]
struct MockAtsServerState {
    submissions: Vec<(String, String, usize)>,
    receipts: BTreeMap<String, String>,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn html_mock_ats_pages_match_canonical_jobs_and_extension_manifest_is_scoped() {
    let root = repo_root();
    let pairs = [
        ("fixtures/ats/greenhouse_mock.html", "fixtures/ats/greenhouse_systems_rust.json"),
        ("fixtures/ats/lever_mock.html", "fixtures/ats/lever_distributed_runtime.json"),
        ("fixtures/ats/ashby_mock.html", "fixtures/ats/ashby_security_sandbox.json"),
    ];
    for (html_rel, json_rel) in pairs {
        let html = std::fs::read_to_string(root.join(html_rel)).unwrap();
        let extracted = parse_html_ats_page(&html).unwrap();
        let canonical = JobPosting::parse_json(&std::fs::read_to_string(root.join(json_rel)).unwrap()).unwrap();
        assert_eq!(extracted.job, canonical, "HTML extractor mismatch for {html_rel}");
        assert!(extracted.file_input_name.is_some());
    }

    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("extension/manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["manifest_version"], 3);
    let perms = manifest["permissions"].as_array().unwrap();
    assert!(perms.iter().any(|p| p == "activeTab"));
    let hosts = manifest["host_permissions"].as_array().unwrap();
    assert_eq!(hosts, &vec![serde_json::json!("http://127.0.0.1/*")]);
}

#[test]
fn remote_career_api_html_upload_dashboard_decisions_and_interview_inbox_followup() {
    let root = repo_root();
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let upload_sandbox = tmp.path().join("browser-uploads");

    let profile: CandidateProfile = serde_json::from_slice(
        &std::fs::read(root.join("fixtures/ats/candidate_profile.synthetic.json")).unwrap(),
    )
    .unwrap();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), false),
    )
    .unwrap();
    // Profile import stays strictly local to the owner controller/CLI.
    let profile_id = ctl.store_mut().save_candidate_profile(&profile, 1_000).unwrap();

    let ats_state = Arc::new(Mutex::new(MockAtsServerState::default()));
    let ats_state_for_srv = ats_state.clone();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (ctl_addr, ats_addr, shutdown_tx) = rt.block_on(async move {
        // 1. Authenticated CognitiveOS Controller API + Dashboard
        let ctl_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ctl_addr = ctl_listener.local_addr().unwrap();
        let ctl_router =
            build_authenticated_router(ApiServerState::new(ctl, API_TOKEN.to_string()));

        // 2. Local Mock ATS HTTP Server serving real HTML pages & accepting multipart uploads
        let ats_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ats_addr = ats_listener.local_addr().unwrap();
        let gh_html = include_str!("../fixtures/ats/greenhouse_mock.html");
        let ash_html = include_str!("../fixtures/ats/ashby_mock.html");

        let ats_router = Router::new()
            .route("/greenhouse", get(move || async move { Html(gh_html) }))
            .route("/ashby", get(move || async move { Html(ash_html) }))
            .route(
                "/submit/{platform}/{job_id}",
                post(
                    |State(st): State<Arc<Mutex<MockAtsServerState>>>,
                     AxumPath((platform, job_id)): AxumPath<(String, String)>,
                     headers: HeaderMap,
                     body: Bytes| async move {
                        let ct = headers
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        assert!(ct.starts_with("multipart/form-data; boundary="));
                        let body_str = String::from_utf8_lossy(&body);
                        assert!(body_str.contains("filename=\"resume.txt\""));
                        let body_sha = sha256_hex(&body);
                        let receipt_id = format!("rcpt-{platform}-{job_id}");
                        let mut guard = st.lock().unwrap();
                        guard
                            .submissions
                            .push((platform, job_id.clone(), body.len()));
                        guard.receipts.insert(
                            receipt_id.clone(),
                            format!("received application for {job_id} upload_sha={body_sha}"),
                        );
                        Json(serde_json::json!({ "receipt_id": receipt_id, "status": "received" }))
                    },
                ),
            )
            .route(
                "/receipt/{receipt_id}",
                get(
                    |State(st): State<Arc<Mutex<MockAtsServerState>>>,
                     AxumPath(receipt_id): AxumPath<String>| async move {
                        let guard = st.lock().unwrap();
                        guard
                            .receipts
                            .get(&receipt_id)
                            .cloned()
                            .unwrap_or_else(|| "missing".to_string())
                    },
                ),
            )
            .with_state(ats_state_for_srv);

        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let (tx2, rx2) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(ctl_listener, ctl_router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        tokio::spawn(async move {
            axum::serve(ats_listener, ats_router)
                .with_graceful_shutdown(async {
                    let _ = rx2.await;
                })
                .await
                .unwrap();
        });

        let (combo_tx, combo_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = combo_rx.await;
            let _ = tx.send(());
            let _ = tx2.send(());
        });
        (ctl_addr, ats_addr, combo_tx)
    });

    let ctl_url = format!("http://{ctl_addr}");
    let ats_url = format!("http://{ats_addr}");

    let (snapshot_id, followup_id, mock_id, resume_sha) = thread::spawn(move || {
        let http = reqwest::blocking::Client::new();
        let client =
            RemoteControllerClient::new(&ctl_url, API_TOKEN, Duration::from_secs(10)).unwrap();

        // 1. Extension lists profiles (must never leak PRIVATE_DEMOGRAPHIC_SENTINEL!)
        let profiles = client.list_career_profiles().unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].profile_id, profile_id);
        let profiles_json = serde_json::to_string(&profiles).unwrap();
        assert!(!profiles_json.contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));

        // 2. Fetch Ashby HTML page over HTTP -> CAPTCHA detected and blocks form fill plan
        let ashby_html = http.get(format!("{ats_url}/ashby")).send().unwrap().text().unwrap();
        let ashby_parsed = parse_html_ats_page(&ashby_html).unwrap();
        let ashby_prep = client
            .prepare_career_application(&profile_id, ashby_parsed.job, false, 2_000)
            .unwrap();
        assert!(!ashby_prep.prepared.form_plan.ready_for_preview);
        assert!(ashby_prep
            .prepared
            .form_plan
            .blocking_reasons
            .iter()
            .any(|r| r.contains("captcha_present")));

        // 3. Fetch Greenhouse HTML page over HTTP -> prepare snapshot + start mock draft via API
        let gh_html = http
            .get(format!("{ats_url}/greenhouse"))
            .send()
            .unwrap()
            .text()
            .unwrap();
        let gh_parsed = parse_html_ats_page(&gh_html).unwrap();
        let prep_res = client
            .prepare_career_application(&profile_id, gh_parsed.job.clone(), true, 3_000)
            .unwrap();
        let snapshot = prep_res.prepared.snapshot;
        let draft = prep_res.mock_draft.unwrap();
        assert_eq!(draft.state, MockState::NeedsAnswers);

        // 4. Revise missing sensitive/contact answers remotely via API -> ReadyForApproval
        let mut answers = BTreeMap::new();
        answers.insert("first_name".into(), "Synthetic".into());
        answers.insert("last_name".into(), "Candidate".into());
        answers.insert("email".into(), "candidate@example.invalid".into());
        answers.insert("location_city".into(), "Chicago, IL".into());
        answers.insert("work_auth_us".into(), "yes".into());
        answers.insert("privacy_consent".into(), "yes".into());
        let revised = client
            .decide_mock_application(
                &draft.id,
                draft.version,
                MockDecisionWire::Revise {
                    answers: answers.clone(),
                },
                3_100,
            )
            .unwrap();
        assert_eq!(revised.draft.state, MockState::ReadyForApproval);

        // 5. Inspect `/dashboard` HTML -> approve the exact preview_sha256 from `/dashboard/career/mock/decide`
        let dash_before = client.fetch_dashboard_html("America/Chicago", 3_200).unwrap();
        assert!(dash_before.contains(&snapshot.snapshot_id));
        assert!(dash_before.contains(&draft.id));
        assert!(!dash_before.contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));

        let dash_after_approve = client
            .post_dashboard_form(
                "/dashboard/career/mock/decide",
                &[
                    ("draft_id", &draft.id),
                    ("expected_version", &revised.draft.version.to_string()),
                    ("action", "approve"),
                    ("preview_sha256", &revised.draft.preview_sha256),
                    ("now_ms", "3300"),
                ],
            )
            .unwrap();
        assert!(dash_after_approve.contains("Approved"));

        // 6. Stage real physical tailored résumé file in sandbox & POST multipart/form-data to local HTML ATS server
        let (staged_path, staged_sha) =
            stage_frozen_resume_file(&upload_sandbox, &draft.id, &snapshot.resume).unwrap();
        assert_eq!(staged_sha, snapshot.resume.content_sha256);
        let file_bytes = std::fs::read(&staged_path).unwrap();
        let boundary = "cogos-mock-ats-boundary-789";
        let multipart_body = build_multipart_form_body(
            boundary,
            &answers,
            gh_parsed.file_input_name.as_deref().unwrap_or("resume_upload"),
            "resume.txt",
            &file_bytes,
        );
        let submit_resp: serde_json::Value = http
            .post(format!("{ats_url}{}", gh_parsed.form_action))
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(multipart_body)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .unwrap();
        let receipt_id = submit_resp["receipt_id"].as_str().unwrap();

        // Read-only receipt check confirms ATS server recorded the uploaded submission
        let receipt_text = http
            .get(format!("{ats_url}/receipt/{receipt_id}"))
            .send()
            .unwrap()
            .text()
            .unwrap();
        assert!(receipt_text.contains(&gh_parsed.job.ats_job_id));

        // 7. Record simulated lost receipt -> reconcile from `/dashboard/career/mock/decide`
        let approved_view = client.inspect_mock_application(&draft.id).unwrap();
        let lost = client
            .decide_mock_application(
                &draft.id,
                approved_view.draft.version,
                MockDecisionWire::Submit { lose_receipt: true },
                3_400,
            )
            .unwrap();
        assert_eq!(lost.draft.state, MockState::UnknownOutcome);

        let dash_after_reconcile = client
            .post_dashboard_form(
                "/dashboard/career/mock/decide",
                &[
                    ("draft_id", &draft.id),
                    ("expected_version", &lost.draft.version.to_string()),
                    ("action", "reconcile"),
                    ("now_ms", "3500"),
                ],
            )
            .unwrap();
        assert!(dash_after_reconcile.contains("SubmittedConfirmed"));

        // 8. §16.4 Prepare interview brief + record interview date via `/dashboard/career/followup` -> linked Inbox + Today!
        let brief = client
            .prepare_interview_brief(&snapshot.snapshot_id, 3_600)
            .unwrap();
        assert_eq!(brief.snapshot_id, snapshot.snapshot_id);
        assert!(!brief.editable_markdown.contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));

        let dash_after_followup = client
            .post_dashboard_form(
                "/dashboard/career/followup",
                &[
                    ("snapshot_id", &snapshot.snapshot_id),
                    ("due_local_date", "2026-12-17"),
                    ("title", "Systems engineering panel interview"),
                    ("now_ms", "3700"),
                    ("tz", "America/Chicago"),
                ],
            )
            .unwrap();
        assert!(dash_after_followup.contains("Systems engineering panel interview"));
        assert!(dash_after_followup.contains("2026-12-17"));

        let today = client.today_view("America/Chicago", 3_800).unwrap();
        let cmt = today
            .scheduled_items
            .iter()
            .find(|i| i.title == "Systems engineering panel interview")
            .expect("interview follow-up visible in TodayView");
        assert_eq!(cmt.due_display.as_deref(), Some("2026-12-17"));

        (
            snapshot.snapshot_id,
            cmt.item_id.clone(),
            draft.id,
            snapshot.resume.content_sha256,
        )
    })
    .join()
    .unwrap();

    let _ = shutdown_tx.send(());
    drop(rt);

    // Verify 1 physical multipart upload happened against the local HTML ATS server
    let guard = ats_state.lock().unwrap();
    assert_eq!(guard.submissions.len(), 1);
    assert_eq!(guard.submissions[0].0, "greenhouse");
    assert_eq!(guard.submissions[0].1, "gh-482910");
    drop(guard);

    // Reopen SQLite DB directly after shutdown to verify persistence across restart
    let reopened = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root, false),
    )
    .unwrap();
    let persisted_cmt = reopened.store().get_commitment(&followup_id).unwrap();
    assert_eq!(persisted_cmt.due_local_date.as_deref(), Some("2026-12-17"));
    assert_eq!(persisted_cmt.scope, "career.inbox");
    assert_eq!(
        reopened.store().application_snapshot(&snapshot_id).unwrap().resume.content_sha256,
        resume_sha
    );
    assert_eq!(
        reopened.store().inspect_mock_application(&mock_id).unwrap().0.state,
        MockState::SubmittedConfirmed
    );
}
