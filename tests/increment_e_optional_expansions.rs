//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment E Optional Expansions (T-040, T-041, T-042):
//! - MM-01/02/03/05/06/08/09: Document QA with provenance/abstention, Markdown/CSV generators,
//!   fixed-point spreadsheet analysis, and opt-in voice/wake-word/screen consent & turn interruption
//! - AUT-04 + UI-08 + UI-11: Validated workflow graph HTML renderer & accessible CSP-hardened
//!   mobile companion view (`GET /dashboard/mobile`)
//! - INT-07/12/13 + LRN-03: Opt-in Dev/Smart-Home connector read-only guard, external client API
//!   contract validation, and side-effect-free shadow evaluation blocking regressions

use std::time::Duration;

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_cognition::{
    evaluate_opt_in_connector_action, evaluate_shadow_replay, validate_external_client_contract,
    ConnectorActionCheck, ExternalClientContract, ShadowEvalCase, WorkflowDefinition, WorkflowStep,
};
use cognitive_contracts::ContractError;
use cognitive_controller::ControllerService;
use cognitive_dashboard::render_workflow_graph_html;
use cognitive_policy::PolicyConfig;
use cognitive_tools::{
    analyze_csv_numeric_column, answer_from_document_sections, generate_validated_csv,
    generate_validated_markdown_report, parse_bounded_text_document, VoiceTurnController,
};

#[test]
fn document_qa_csv_analysis_and_opt_in_voice_consent_controls() {
    // 1. Bounded document parse & provenance QA with abstention on missing topic.
    let doc = "# Storage Rules\nSQLite WAL must stay on POSIX ext4.\n---\n# GPU Tier\nRTX 4050 uses Vulkan or CUDA.\n";
    let sections = parse_bounded_text_document(doc, 8192).unwrap();
    assert_eq!(sections.len(), 2);

    let hit = answer_from_document_sections(&sections, "SQLite ext4");
    assert!(!hit.abstained);
    assert_eq!(hit.matched_sections[0].page_or_section, "section 1: Storage Rules");

    let miss = answer_from_document_sections(&sections, "quantumFlux");
    assert!(miss.abstained);
    assert!(miss.matched_sections.is_empty());

    // 2. Document generation & deterministic CSV analysis.
    let md = generate_validated_markdown_report("Weekly Summary", &[("Done", "Passed tests")]).unwrap();
    assert!(md.contains("## Done"));

    let csv = generate_validated_csv(
        &["item", "amount"],
        &[
            vec!["Rent".into(), "1200.50".into()],
            vec!["Food".into(), "45.25".into()],
            vec!["Bad".into(), "N/A".into()],
        ],
    )
    .unwrap();
    let stats = analyze_csv_numeric_column(&csv, "amount").unwrap();
    assert_eq!(stats.count, 2);
    assert_eq!(stats.invalid_cells, 1);
    assert_eq!(stats.sum_cents, 124_575);
    assert_eq!(stats.min_cents, 4_525);
    assert_eq!(stats.max_cents, 120_050);

    // 3. Voice, wake-word, ambient audio retention & screen capture opt-in defaults + interruption.
    let mut voice = VoiceTurnController::default();
    assert!(!voice.consent.voice_enabled);
    assert!(!voice.consent.wake_word_enabled);
    assert!(matches!(
        voice.start_turn("turn-1"),
        Err(ContractError::PolicyDenied { .. })
    ));

    voice.consent.voice_enabled = true;
    voice.consent.ambient_audio_retention = true;
    assert!(matches!(
        voice.start_turn("turn-1"),
        Err(ContractError::PolicyDenied { .. })
    ));

    voice.consent.ambient_audio_retention = false;
    voice.start_turn("turn-1").unwrap();
    assert!(voice.recording_indicator_visible);
    assert_eq!(voice.interrupt_active_turn().as_deref(), Some("turn-1"));
    assert!(!voice.recording_indicator_visible);
}

#[test]
fn workflow_visual_renderer_and_mobile_companion_enforce_validation_and_csp() {
    // 1. Visual workflow renderer rejects cyclic definitions and renders valid DAGs accessibly.
    let cyclic = WorkflowDefinition {
        workflow_id: "wf-bad".into(),
        version: 1,
        schema_version: 1,
        trigger_event_kind: "manual".into(),
        required_scopes: vec!["notes.local".into()],
        max_loop_iterations: 2,
        steps: vec![
            WorkflowStep {
                step_id: "a".into(),
                action_kind: "step".into(),
                condition: None,
                depends_on: vec!["b".into()],
                irreversible_external: false,
                compensating_action: None,
            },
            WorkflowStep {
                step_id: "b".into(),
                action_kind: "step".into(),
                condition: None,
                depends_on: vec!["a".into()],
                irreversible_external: false,
                compensating_action: None,
            },
        ],
    };
    assert!(render_workflow_graph_html(&cyclic).is_err());

    let valid = WorkflowDefinition {
        workflow_id: "wf-good".into(),
        version: 2,
        schema_version: 1,
        trigger_event_kind: "manual".into(),
        required_scopes: vec!["notes.local".into()],
        max_loop_iterations: 2,
        steps: vec![WorkflowStep {
            step_id: "send".into(),
            action_kind: "post_notice".into(),
            condition: None,
            depends_on: vec![],
            irreversible_external: true,
            compensating_action: None,
        }],
    };
    let html = render_workflow_graph_html(&valid).unwrap();
    assert!(html.contains("aria-label=\"Workflow Graph\""));
    assert!(html.contains("IRREVERSIBLE EXTERNAL EFFECT"));

    // 2. Live authenticated loopback GET /dashboard/mobile returns responsive HTML + CSP headers.
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let token = "mobile-test-secret-token-0123456789abcdef";
    let ctl = ControllerService::open(
        &temp.path().join("mobile.db"),
        PolicyConfig::strict_local_slice(temp.path().join("artifacts"), true),
    )
    .unwrap();
    let app = build_authenticated_router(ApiServerState::new(ctl, token.to_string()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let (addr, handle) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let h = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, h)
    });

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let resp = client
        .get(format!("http://{addr}/dashboard/mobile?now_ms=10000"))
        .bearer_auth(token)
        .send()
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers().get("x-frame-options").unwrap(), "DENY");
    assert!(resp.headers().contains_key("content-security-policy"));
    let body = resp.text().unwrap();
    assert!(body.contains("width=device-width"));
    assert!(body.contains("online controller revalidation"));

    handle.abort();
    rt.shutdown_timeout(Duration::from_millis(100));
}

#[test]
fn opt_in_connector_guards_external_client_contract_and_shadow_replay() {
    // 1. Read-only permitted inside scope; write & safety-critical blocked without approval.
    let read_req = ConnectorActionCheck {
        connector_kind: "github_issues".into(),
        scope: "dev.repo_read".into(),
        write_requested: false,
        safety_critical: false,
        explicit_approval_ref: None,
    };
    assert!(evaluate_opt_in_connector_action(&read_req, &["dev.repo_read"]).is_ok());

    let smart_home_write = ConnectorActionCheck {
        connector_kind: "home_assistant".into(),
        scope: "home.lights".into(),
        write_requested: true,
        safety_critical: true,
        explicit_approval_ref: None,
    };
    assert!(matches!(
        evaluate_opt_in_connector_action(&smart_home_write, &["home.lights"]),
        Err(ContractError::PolicyDenied { .. })
    ));

    // 2. External client API contract rejects version mismatch & unauthorized scope.
    let bad_ver = ExternalClientContract {
        client_id: "cli-ext".into(),
        api_major: 2,
        requested_scopes: vec!["notes.local".into()],
    };
    assert!(validate_external_client_contract(&bad_ver, 1, &["notes.local"]).is_err());

    let bad_scope = ExternalClientContract {
        api_major: 1,
        requested_scopes: vec!["career.private".into()],
        ..bad_ver
    };
    assert!(matches!(
        validate_external_client_contract(&bad_scope, 1, &["notes.local"]),
        Err(ContractError::Unauthorized(_))
    ));

    // 3. Shadow replay detects regression and never executes external effects.
    let shadow = evaluate_shadow_replay(&[
        ShadowEvalCase {
            case_id: "c1".into(),
            expected: "project".into(),
            baseline_actual: "project".into(),
            candidate_actual: "other".into(),
        },
        ShadowEvalCase {
            case_id: "c2".into(),
            expected: "reminder".into(),
            baseline_actual: "reminder".into(),
            candidate_actual: "reminder".into(),
        },
    ]);
    assert!(!shadow.external_effects_executed);
    assert!(!shadow.recommend_promote);
    assert_eq!(shadow.regressions, vec!["c1"]);
}
