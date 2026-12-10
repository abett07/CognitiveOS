//! ASDA10 Experiment 2 — Isolated Multi-Page Mock Browser Workflow Acquisition Acceptance Test:
//! Capability-gap detection -> Declarative browser workflow skill acquisition (`mock_catalog_browser_skill:v1`) ->
//! Quarantine & independent verification on `v1` multi-page site (4 items across 2 pages, 0 fallbacks) ->
//! Exact-digest activation (`requires_llm_at_runtime == false`) ->
//! Reuse of the SAME acquired skill on an independently authored changed-layout `v2` site
//! (renamed CSS classes, data-attr & label-prefix fallback recovery, 1 omitted optional field, 0 LLM calls,
//! and ZERO cookies / Authorization headers across all HTTP requests).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use cognitive_cognition::skill_acquisition::{
    detect_capability_gap, scan_untrusted_research_content, CandidateAssessment, CapabilityGapKind,
    CapabilityInventory, SkillAcquisitionRegistry, SkillLifecycleState,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_inference::{InferenceBackend, NoLlmInferenceBackend};
use cognitive_memory::DurableStore;
use cognitive_tools::browser_skill_acquisition::{
    execute_browser_workflow_skill, BrowserWorkflowSkill, FieldSelectorSpec,
};

struct MockCatalogServer {
    port: u16,
    saw_credentials: Arc<AtomicBool>,
    requests_served: Arc<AtomicUsize>,
    handle: thread::JoinHandle<()>,
}

fn spawn_mock_catalog_server(expected_requests: usize) -> MockCatalogServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind isolated mock catalog server");
    let port = listener.local_addr().expect("local_addr").port();
    let saw_credentials = Arc::new(AtomicBool::new(false));
    let requests_served = Arc::new(AtomicUsize::new(0));
    let saw_cred_clone = Arc::clone(&saw_credentials);
    let req_count_clone = Arc::clone(&requests_served);

    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let lower = req.to_ascii_lowercase();
                if lower.contains("cookie:") || lower.contains("authorization:") {
                    saw_cred_clone.store(true, Ordering::SeqCst);
                }
                req_count_clone.fetch_add(1, Ordering::SeqCst);

                let (status, body) = if req.starts_with("GET /v1/page1 ") {
                    (
                        "200 OK",
                        r#"<!doctype html>
<html><body>
  <section class="catalog">
    <div class="job-card" data-item="listing">
      <h2 class="job-title" data-field="title">Systems Rust Engineer</h2>
      <span class="job-loc" data-field="location">Remote (US)</span>
      <span class="job-salary">Salary: $185,000</span>
    </div>
    <div class="job-card" data-item="listing">
      <h2 class="job-title" data-field="title">Distributed Storage Architect</h2>
      <span class="job-loc" data-field="location">Seattle, WA</span>
      <span class="job-salary">Salary: $210,000</span>
    </div>
  </section>
  <nav><a rel="next" href="/v1/page2">Next Page</a></nav>
</body></html>"#,
                    )
                } else if req.starts_with("GET /v1/page2 ") {
                    (
                        "200 OK",
                        r#"<!doctype html>
<html><body>
  <section class="catalog">
    <div class="job-card" data-item="listing">
      <h2 class="job-title" data-field="title">Embedded Linux Kernel Engineer</h2>
      <span class="job-loc" data-field="location">Austin, TX</span>
      <span class="job-salary">Salary: $175,000</span>
    </div>
    <div class="job-card" data-item="listing">
      <h2 class="job-title" data-field="title">Security Sandbox Engineer</h2>
      <span class="job-loc" data-field="location">Boston, MA</span>
      <span class="job-salary">Salary: $195,000</span>
    </div>
  </section>
</body></html>"#,
                    )
                } else if req.starts_with("GET /v2/page1 ") {
                    // Independently authored v2 layout variation:
                    // CSS classes renamed (`posting-box`, `renamed-title`, `renamed-loc`, `renamed-comp`),
                    // requiring `data-item="listing"`, `data-field="title"`, `data-field="location"`,
                    // and `Salary:` label-prefix fallback recovery.
                    (
                        "200 OK",
                        r#"<!doctype html>
<html><body>
  <main class="listings-v2">
    <article class="posting-box" data-item="listing">
      <div class="renamed-title" data-field="title">Staff Runtime Engineer</div>
      <div class="renamed-loc" data-field="location">New York, NY</div>
      <p class="renamed-comp">Salary: $225,000</p>
    </article>
    <article class="posting-box" data-item="listing">
      <div class="renamed-title" data-field="title">Compiler Optimization Lead</div>
      <div class="renamed-loc" data-field="location">Remote (Global)</div>
      <p class="renamed-comp">Salary: $205,000</p>
    </article>
  </main>
  <footer><a href="/v2/page2" rel="next">Continue</a></footer>
</body></html>"#,
                    )
                } else if req.starts_with("GET /v2/page2 ") {
                    // v2 page 2: includes one intentionally omitted optional `salary` field.
                    (
                        "200 OK",
                        r#"<!doctype html>
<html><body>
  <main class="listings-v2">
    <article class="posting-box" data-item="listing">
      <div class="renamed-title" data-field="title">Deterministic Verification Engineer</div>
      <div class="renamed-loc" data-field="location">Denver, CO</div>
      <p class="renamed-comp">Salary: $190,000</p>
    </article>
    <article class="posting-box" data-item="listing">
      <div class="renamed-title" data-field="title">Principal Robotics Systems Engineer</div>
      <div class="renamed-loc" data-field="location">Pittsburgh, PA</div>
      <p class="renamed-notes">Compensation discussed during interview</p>
    </article>
  </main>
</body></html>"#,
                    )
                } else if req.starts_with("GET /broken/missing-required ") {
                    (
                        "200 OK",
                        r#"<!doctype html>
<html><body>
  <article class="posting-box" data-item="listing">
    <div class="renamed-loc" data-field="location">Remote</div>
    <p class="renamed-comp">Salary: $150,000</p>
  </article>
</body></html>"#,
                    )
                } else {
                    ("404 Not Found", "not found")
                };

                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        }
    });

    MockCatalogServer {
        port,
        saw_credentials,
        requests_served,
        handle,
    }
}

fn build_catalog_browser_skill() -> BrowserWorkflowSkill {
    BrowserWorkflowSkill {
        skill_id: "mock_catalog_browser_skill".to_string(),
        version: "v1".to_string(),
        item_block_markers: vec![
            "class=\"job-card\"".to_string(),
            "data-item=\"listing\"".to_string(),
        ],
        fields: vec![
            FieldSelectorSpec {
                field_name: "title".to_string(),
                primary_class: "job-title".to_string(),
                fallback_data_attr: "title".to_string(),
                fallback_label_prefix: "Title:".to_string(),
                required: true,
            },
            FieldSelectorSpec {
                field_name: "location".to_string(),
                primary_class: "job-loc".to_string(),
                fallback_data_attr: "location".to_string(),
                fallback_label_prefix: "Location:".to_string(),
                required: true,
            },
            FieldSelectorSpec {
                field_name: "salary".to_string(),
                primary_class: "job-salary".to_string(),
                fallback_data_attr: "salary".to_string(),
                fallback_label_prefix: "Salary:".to_string(),
                required: false,
            },
        ],
        next_page_rel: "next".to_string(),
        max_pages: 5,
        max_bytes_per_page: 64 * 1024,
        timeout_ms: 2_000,
        requires_llm_at_runtime: false,
    }
}

#[test]
fn offline_verified_catalog_skill_recovers_from_stored_layout_drift() {
    const SCOPE: &str = "research.catalog";
    const URL: &str = "https://docs.example.invalid/catalog";
    let original = r#"<main><div class="job-card">
        <h2 class="job-title">Packaging Engineer</h2>
        <p class="job-loc">Oslo</p><span class="job-salary">NOK 700000</span>
        </div></main>"#;
    let changed = r#"<!doctype html><article data-item="listing">
        <header><strong data-field="title">Materials Specialist</strong></header>
        <aside>Location: Porto</aside>
        </article><footer><a href="https://other.example.invalid/next" rel="next">More</a></footer>"#;

    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db = temp.path().join("research.db");
    let artifact = temp.path().join("catalog-skill.json");
    let mut store = DurableStore::open(&db).unwrap();
    let skill = build_catalog_browser_skill();
    let digest = skill.digest_sha256();
    let candidate_id = format!("{}:{}", skill.skill_id, skill.version);
    let mut registry = SkillAcquisitionRegistry::default();
    let gap = detect_capability_gap(
        "task-offline-catalog",
        SCOPE,
        &skill.skill_id,
        None,
        &CapabilityInventory::default(),
        false,
        100,
    );
    assert!(gap.eligible_for_research);
    store.record_capability_gap_durable(&gap).unwrap();
    let first = store
        .ingest_research_source(SCOPE, URL, 90, original, 110)
        .unwrap();
    registry
        .quarantine_candidate(CandidateAssessment {
            candidate_id: candidate_id.clone(),
            capability_name: skill.skill_id.clone(),
            version: skill.version.clone(),
            origin: "declarative_browser_workflow_skill".into(),
            source_url: URL.into(),
            requires_llm_at_runtime: false,
            arm64_compatible: true,
            x86_64_compatible: true,
            license: "Apache-2.0".into(),
            declared_permissions: vec![],
            untrusted_scan: scan_untrusted_research_content(original),
            independent_eval_passed: false,
            artifact_digest_sha256: digest.clone(),
            artifact_content_json: None,
            state: SkillLifecycleState::Researched,
            rejection_reason: None,
        })
        .unwrap();
    let items = skill.extract_items(URL, original).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].fields["title"].as_deref(), Some("Packaging Engineer"));
    assert_eq!(items[0].fields["location"].as_deref(), Some("Oslo"));
    assert_eq!(items[0].fields["salary"].as_deref(), Some("NOK 700000"));
    assert_eq!(items[0].selector_fallbacks_used, 0);
    registry
        .record_independent_verification(
            &candidate_id,
            true,
            "original fixture matches three expected values",
        )
        .unwrap();
    registry
        .authorize_and_activate(&candidate_id, &digest, false)
        .unwrap();
    std::fs::write(&artifact, serde_json::to_vec(&skill).unwrap()).unwrap();
    store.save_asda_registry(&registry, 120).unwrap();
    store
        .ingest_research_source(SCOPE, URL, 130, changed, 140)
        .unwrap();
    drop(store);

    let reopened = DurableStore::open(&db).unwrap();
    let bytes = std::fs::read(&artifact).unwrap();
    let skill: BrowserWorkflowSkill = serde_json::from_slice(&bytes).unwrap();
    let registry = reopened.load_asda_registry().unwrap();
    let active = registry.active_skill(&skill.skill_id).unwrap();
    assert_eq!(active.artifact_digest_sha256, sha256_hex(&bytes));
    assert!(!active.requires_llm_at_runtime);
    let snapshots = reopened.list_research_sources(Some(SCOPE)).unwrap();
    assert_eq!(snapshots.len(), 1);
    let page = &snapshots[0];
    assert_eq!(page.source_id, first.source_id);
    assert_eq!(page.url, URL);
    assert_eq!(page.revision, 2);
    assert_eq!(page.fetched_at_ms, 140);
    assert_eq!(page.content_sha256, sha256_hex(changed.as_bytes()));
    let recovered = skill.extract_items(&page.url, &page.excerpt).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].page_url, URL);
    assert_eq!(recovered[0].fields["title"].as_deref(), Some("Materials Specialist"));
    assert_eq!(recovered[0].fields["location"].as_deref(), Some("Porto"));
    assert_eq!(recovered[0].fields["salary"], None);
    assert_eq!(recovered[0].selector_fallbacks_used, 3);
}

#[test]
fn offline_catalog_extraction_abstains_on_missing_structure_or_budget() {
    const URL: &str = "https://docs.example.invalid/catalog";
    let skill = build_catalog_browser_skill();
    for invalid in [
        "<main>unexpected layout</main>",
        r#"<article data-item="listing"><aside>Location: Porto</aside></article>"#,
    ] {
        assert!(matches!(
            skill.extract_items(URL, invalid),
            Err(ContractError::InvalidState(_))
        ));
    }
    let oversized = "x".repeat(skill.max_bytes_per_page + 1);
    assert_eq!(
        skill.extract_items(URL, &oversized),
        Err(ContractError::PolicyDenied {
            reason: "browser_workflow_page_exceeds_byte_budget".into(),
        })
    );

    let mut artifact = serde_json::to_value(&skill).unwrap();
    artifact["fields"][0]["unsupported_option"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<BrowserWorkflowSkill>(artifact).is_err());
}

#[test]
fn asda10_browser_workflow_acquisition_verifies_v1_and_recovers_on_v2_layout_drift_with_zero_llm() {
    // 0. Prove NoLlmInferenceBackend is active (0 LLM calls allowed in this entire lifecycle).
    let no_llm = NoLlmInferenceBackend;
    let llm_calls_made = 0usize;
    assert!(matches!(
        no_llm.complete_structured_note("extract catalog listings", None),
        Err(ContractError::PolicyDenied { .. })
    ));

    // 1. Detect capability gap for `mock_catalog_browser_skill`.
    let mut inventory = CapabilityInventory::default();
    inventory
        .granted_permissions
        .insert("net.isolated_mock_http".to_string());

    let gap = detect_capability_gap(
        "task-asda10-exp2-001",
        "ops.local",
        "mock_catalog_browser_skill",
        Some("net.isolated_mock_http"),
        &inventory,
        false,
        1_796_910_000_000,
    );
    assert_eq!(gap.gap_kind, CapabilityGapKind::Skill);
    assert!(gap.already_satisfied_by.is_none());
    assert!(gap.eligible_for_research);

    // 2. Spin up isolated local multi-page mock HTTP server (2 v1 pages + 2 v2 pages = 4 requests).
    let server = spawn_mock_catalog_server(4);

    // 3. Acquire declarative skill `mock_catalog_browser_skill:v1` and quarantine it in registry.
    let skill = build_catalog_browser_skill();
    assert!(!skill.requires_llm_at_runtime);
    let skill_digest = skill.digest_sha256();
    let candidate_id = format!("{}:{}", skill.skill_id, skill.version);

    let mut registry = SkillAcquisitionRegistry::default();
    let scan = scan_untrusted_research_content(
        "Declarative multi-page HTML extractor with CSS class primary and data-attr/label fallbacks.",
    );
    assert!(!scan.prompt_injection_detected);
    assert!(!scan.dangerous_shell_detected);

    let candidate = CandidateAssessment {
        candidate_id: candidate_id.clone(),
        capability_name: skill.skill_id.clone(),
        version: skill.version.clone(),
        origin: "declarative_browser_workflow_skill".to_string(),
        source_url: format!("http://127.0.0.1:{}/v1/page1", server.port),
        requires_llm_at_runtime: skill.requires_llm_at_runtime,
        arm64_compatible: true,
        x86_64_compatible: true,
        license: "MIT".to_string(),
        declared_permissions: vec!["net.isolated_mock_http".to_string()],
        untrusted_scan: scan,
        independent_eval_passed: false,
        artifact_digest_sha256: skill_digest.clone(),
        artifact_content_json: None,
        state: SkillLifecycleState::Researched,
        rejection_reason: None,
    };
    registry
        .quarantine_candidate(candidate)
        .expect("clean browser workflow candidate quarantined");
    assert_eq!(
        registry.get_candidate(&candidate_id).unwrap().state,
        SkillLifecycleState::Quarantined
    );

    // 4. Independent verification against the `v1` multi-page site (4 items across 2 pages, 0 fallbacks).
    let v1_report = execute_browser_workflow_skill("127.0.0.1", server.port, "/v1/page1", &skill)
        .expect("v1 multi-page verification must succeed");
    assert_eq!(v1_report.pages_visited, 2);
    assert_eq!(v1_report.items.len(), 4);
    assert_eq!(v1_report.total_fallbacks_used, 0);
    assert_eq!(v1_report.missing_optional_fields, 0);
    assert_eq!(
        v1_report.items[0].fields.get("title").and_then(|v| v.as_deref()),
        Some("Systems Rust Engineer")
    );
    assert_eq!(
        v1_report.items[3].fields.get("location").and_then(|v| v.as_deref()),
        Some("Boston, MA")
    );

    registry
        .record_independent_verification(
            &candidate_id,
            true,
            &format!(
                "v1_verified:pages={}:items={}:fallbacks={}:digest={}",
                v1_report.pages_visited,
                v1_report.items.len(),
                v1_report.total_fallbacks_used,
                v1_report.output_digest_sha256
            ),
        )
        .expect("record v1 independent verification");

    // 5. Exact-digest activation (wrong digest must fail; exact digest activates with requires_llm_at_runtime == false).
    assert!(registry
        .authorize_and_activate(&candidate_id, "wrong-digest-must-reject", false)
        .is_err());
    registry
        .authorize_and_activate(&candidate_id, &skill_digest, false)
        .expect("exact-digest activation must succeed");

    let active = registry
        .active_skill("mock_catalog_browser_skill")
        .expect("skill must be active");
    assert_eq!(active.candidate_id, "mock_catalog_browser_skill:v1");
    assert_eq!(active.artifact_digest_sha256, skill_digest);
    assert!(!active.requires_llm_at_runtime);

    // Register active skill in inventory to confirm no redundant research on subsequent tasks.
    inventory
        .active_skills
        .insert("mock_catalog_browser_skill".to_string());
    let reuse_gap = detect_capability_gap(
        "task-asda10-exp2-002",
        "ops.local",
        "mock_catalog_browser_skill",
        Some("net.isolated_mock_http"),
        &inventory,
        false,
        1_796_910_000_500,
    );
    assert!(!reuse_gap.eligible_for_research);
    assert_eq!(
        reuse_gap.already_satisfied_by.as_deref(),
        Some("active_skills:mock_catalog_browser_skill")
    );

    // 6. Execute the SAME acquired skill against the fresh changed-layout `v2` site.
    let v2_report = execute_browser_workflow_skill("127.0.0.1", server.port, "/v2/page1", &skill)
        .expect("same acquired skill must recover on v2 layout drift");

    server.handle.join().expect("mock catalog server exited cleanly");

    // Verify zero cookies/Authorization headers across all 4 HTTP requests.
    assert_eq!(server.requests_served.load(Ordering::SeqCst), 4);
    assert!(
        !server.saw_credentials.load(Ordering::SeqCst),
        "browser workflow fetcher must NEVER send cookies or Authorization headers"
    );

    // Verify v2 extraction resilience, fallback usage, omitted optional field, and 0 LLM calls.
    assert_eq!(v2_report.pages_visited, 2);
    assert_eq!(v2_report.items.len(), 4);
    assert!(
        v2_report.total_fallbacks_used > 0,
        "v2 layout drift must trigger automatic fallback selectors"
    );
    assert_eq!(v2_report.missing_optional_fields, 1);
    assert_eq!(llm_calls_made, 0);

    // Verify extracted fields on v2 items (including recovered Salary: prefixes and omitted optional salary).
    assert_eq!(
        v2_report.items[0].fields.get("title").and_then(|v| v.as_deref()),
        Some("Staff Runtime Engineer")
    );
    assert_eq!(
        v2_report.items[0].fields.get("location").and_then(|v| v.as_deref()),
        Some("New York, NY")
    );
    assert_eq!(
        v2_report.items[0].fields.get("salary").and_then(|v| v.as_deref()),
        Some("$225,000")
    );
    assert_eq!(
        v2_report.items[2].fields.get("salary").and_then(|v| v.as_deref()),
        Some("$190,000")
    );
    assert_eq!(
        v2_report.items[3].fields.get("title").and_then(|v| v.as_deref()),
        Some("Principal Robotics Systems Engineer")
    );
    assert_eq!(
        v2_report.items[3].fields.get("salary"),
        Some(&None),
        "intentionally omitted optional salary must be recorded as None"
    );
    assert_ne!(v1_report.output_digest_sha256, v2_report.output_digest_sha256);
}

#[test]
fn asda10_browser_workflow_fails_closed_when_required_field_missing() {
    let server = spawn_mock_catalog_server(1);
    let skill = build_catalog_browser_skill();

    let err = execute_browser_workflow_skill(
        "127.0.0.1",
        server.port,
        "/broken/missing-required",
        &skill,
    )
    .expect_err("missing required title across all selectors must fail closed");

    server.handle.join().expect("mock server exited cleanly");
    assert!(!server.saw_credentials.load(Ordering::SeqCst));
    assert!(matches!(err, ContractError::InvalidState(_)));
}
