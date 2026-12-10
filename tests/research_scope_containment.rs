use cognitive_api::ExtendedWorkspaceHost;
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

#[test]
fn research_ingest_rejects_cross_scope_refresh_and_replacement() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db = temp.path().join("research.db");
    let open = || {
        ControllerService::open(
            &db,
            PolicyConfig::strict_local_slice(temp.path().join("sandbox"), false),
        )
        .unwrap()
    };
    let url = "https://docs.example.invalid/reference/pump-modes";
    let excerpt = "Standby maintains pressure at three bar.";
    let source = open()
        .ingest_research_source("research.ops", url, 100, excerpt, 110)
        .unwrap();

    let mut other = open();
    let attempts = [excerpt, "Standby drains pressure."]
        .map(|text| other.ingest_research_source("research.other", url, 200, text, 220));
    drop(other);

    let reopened = open();
    let stored = reopened.list_research_sources(Some("research.ops")).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].url, url);
    assert_eq!(stored[0].excerpt, excerpt);
    assert_eq!(stored[0].content_sha256, sha256_hex(excerpt.as_bytes()));
    assert_eq!(stored[0].revision, 1);
    assert_eq!(stored[0].fetched_at_ms, 110);
    assert_eq!(stored[0].published_at_ms, 100);
    assert!(reopened
        .list_research_sources(Some("research.other"))
        .unwrap()
        .is_empty());

    let claims = [("Standby maintains pressure".into(), Some(source.source_id))];
    let report = reopened
        .build_cited_research_report("research.ops", "Pump modes", &claims)
        .unwrap();
    assert_eq!(report.cited_claims[0].source_url, url);
    assert_eq!(report.cited_claims[0].excerpt, excerpt);
    let other = reopened
        .build_cited_research_report("research.other", "Pump modes", &claims)
        .unwrap();
    assert!(other.cited_claims.is_empty());
    assert_eq!(other.unsupported_claims, ["Standby maintains pressure"]);
    for attempt in attempts {
        assert_eq!(
            attempt,
            Err(ContractError::PolicyDenied {
                reason: "research_source_scope_mismatch".into(),
            }),
        );
    }
}
