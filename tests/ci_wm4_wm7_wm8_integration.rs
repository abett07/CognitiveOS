//! Executable WM4, WM7, Concept Formation & Actual WM8 Compositional Execution Suite (`CI-T01`–`CI-T17`, `CI-T24`).

use std::collections::BTreeSet;

use cognitive_cognition::{
    detect_novelty_or_ood, evaluate_analogical_transfer, execute_composed_workflow,
    extract_concept_from_experiences, plan_lowest_cost_observation, validate_and_compose_skills,
    validate_neuro_symbolic_proposal, ComposableSkillSpec, ExperiencePatternInput, MetaAction,
    NeuroSymbolicProposal, ObservationOption, ObservationSource, StructuralTaskCase,
};
use cognitive_memory::world_model_wm3::WorldObservationInput;
use cognitive_memory::DurableStore;
use tempfile::tempdir;

#[test]
fn wm4_active_perception_and_neuro_symbolic_validation() {
    // Active perception chooses lowest-cost fresh authorized observation (ExistingMemory over Tool/Owner).
    let plan = plan_lowest_cost_observation(
        "active_gpu_model",
        &[
            ObservationOption {
                source: ObservationSource::AuthorizedTool,
                available: true,
                authorized: true,
                fresh: true,
                cost_score: 20,
                detail: "query nvidia-smi".into(),
            },
            ObservationOption {
                source: ObservationSource::ExistingMemory,
                available: true,
                authorized: true,
                fresh: false, // stale!
                cost_score: 1,
                detail: "stale cache".into(),
            },
            ObservationOption {
                source: ObservationSource::ControllerState,
                available: true,
                authorized: true,
                fresh: true,
                cost_score: 5,
                detail: "read worker_heartbeats".into(),
            },
        ],
    );
    assert_eq!(plan.selected_source, ObservationSource::ControllerState);
    assert!(plan.stop_when_resolved);

    // Falls back to OwnerClarification if no fresh authorized source exists.
    let clarify = plan_lowest_cost_observation("owner_travel_date", &[]);
    assert_eq!(clarify.selected_source, ObservationSource::OwnerClarification);

    // Neuro-symbolic validation: catches wrong LLM arithmetic and blocks unauthorized permissions.
    let perms: BTreeSet<String> = ["write_artifact"].into_iter().map(String::from).collect();
    let bad_math = validate_neuro_symbolic_proposal(
        &NeuroSymbolicProposal {
            proposed_action: "write_budget".into(),
            required_permission: "write_artifact".into(),
            arithmetic_check: Some(("25 * 14".into(), 360)), // wrong! exact is 350
            satisfies_symbolic_constraints: true,
        },
        &perms,
        false,
    );
    assert!(!bad_math.accepted);
    assert_eq!(bad_math.corrected_value, Some(350));

    let bad_perm = validate_neuro_symbolic_proposal(
        &NeuroSymbolicProposal {
            proposed_action: "submit_form".into(),
            required_permission: "external_submit".into(),
            arithmetic_check: None,
            satisfies_symbolic_constraints: true,
        },
        &perms,
        false,
    );
    assert!(!bad_perm.accepted);
    assert!(bad_perm.reason.contains("permission_denied"));

    let ok = validate_neuro_symbolic_proposal(
        &NeuroSymbolicProposal {
            proposed_action: "write_budget".into(),
            required_permission: "write_artifact".into(),
            arithmetic_check: Some(("25 * 14".into(), 350)),
            satisfies_symbolic_constraints: true,
        },
        &perms,
        false,
    );
    assert!(ok.accepted);
}

#[test]
fn wm7_concept_formation_structural_analogy_and_novelty_detection() {
    // CI-T01..CI-T04: Concept extraction preserves prerequisites and starts strictly as `hypothesis`.
    let exps = vec![
        ExperiencePatternInput {
            episode_id: "ep-1".into(),
            scope: "docs".into(),
            task_category: "markdown_extract".into(),
            step_sequence: vec!["validate".into(), "extract".into(), "verify".into()],
            prerequisites: vec!["max_size_1mb".into(), "utf8_valid".into()],
            verified_success: true,
        },
        ExperiencePatternInput {
            episode_id: "ep-2".into(),
            scope: "docs".into(),
            task_category: "csv_extract".into(),
            step_sequence: vec!["validate".into(), "extract".into(), "verify".into()],
            prerequisites: vec!["max_size_1mb".into(), "no_formula_injection".into()],
            verified_success: true,
        },
    ];
    let concept = extract_concept_from_experiences("docs", &exps).expect("concept discovered");
    assert_eq!(concept.validation_status, "hypothesis");
    assert_eq!(concept.abstraction_level, 4); // cross-category concept
    assert_eq!(concept.supporting_episode_ids, vec!["ep-1", "ep-2"]);
    assert!(concept.preserved_prerequisites.contains(&"utf8_valid".to_string()));
    assert!(concept
        .preserved_prerequisites
        .contains(&"no_formula_injection".to_string()));

    // CI-T05, CI-T07, CI-T08: Structural analogy succeeds across formats; misleading surface rejected.
    let perms: BTreeSet<String> = ["read_doc", "write_summary"]
        .into_iter()
        .map(String::from)
        .collect();
    let src = StructuralTaskCase {
        case_id: "case-md".into(),
        domain: "markdown".into(),
        surface_keywords: vec!["markdown".into(), "notes".into(), "report".into()],
        structural_steps: vec!["validate".into(), "extract".into(), "summarize".into(), "verify".into()],
        required_permissions: vec!["read_doc".into(), "write_summary".into()],
        prerequisites: vec!["utf8_valid".into()],
        verified_strategy: "grounded_extract_v1".into(),
    };
    let good_target = StructuralTaskCase {
        case_id: "case-csv".into(),
        domain: "csv".into(),
        surface_keywords: vec!["spreadsheet".into(), "metrics".into()], // low surface overlap
        structural_steps: vec!["validate".into(), "extract".into(), "summarize".into(), "verify".into()],
        required_permissions: vec!["read_doc".into(), "write_summary".into()],
        prerequisites: vec!["utf8_valid".into(), "fixed_point_numbers".into()],
        verified_strategy: String::new(),
    };
    let good_tr = evaluate_analogical_transfer(&src, &good_target, &perms);
    assert!(good_tr.transfer_allowed);
    assert!(!good_tr.negative_transfer_risk);
    assert!(good_tr
        .required_adaptations
        .contains(&"verify_target_prerequisite:fixed_point_numbers".to_string()));

    // Misleading surface keywords ("markdown", "notes", "report") but completely different structure!
    let trap_target = StructuralTaskCase {
        case_id: "case-trap".into(),
        domain: "external_email".into(),
        surface_keywords: vec!["markdown".into(), "notes".into(), "report".into()],
        structural_steps: vec!["draft_email".into(), "send_smtp".into()],
        required_permissions: vec!["read_doc".into()],
        prerequisites: vec![],
        verified_strategy: String::new(),
    };
    let trap_tr = evaluate_analogical_transfer(&src, &trap_target, &perms);
    assert!(!trap_tr.transfer_allowed);
    assert!(trap_tr.rejected_as_misleading_surface);
    assert!(trap_tr.negative_transfer_risk);

    // CI-T09 & CI-T14: Novelty/OOD detection triggers safe Abstain on unsupported format.
    let known: BTreeSet<String> = ["md", "txt", "csv"].into_iter().map(String::from).collect();
    let ood = detect_novelty_or_ood(&known, "xlsx_encrypted", 0, 0.1, &[]);
    assert!(ood.is_novel_or_ood);
    assert_eq!(ood.recommended_action, MetaAction::Abstain);
}

#[test]
fn wm8_actual_composed_workflow_execution_and_world_model_persistence() {
    let perms: BTreeSet<String> = ["read_doc", "write_summary", "create_reminder"]
        .into_iter()
        .map(String::from)
        .collect();

    let skills = vec![
        ComposableSkillSpec {
            skill_id: "doc_ingest".into(),
            version: 1,
            digest_sha256: "d1".into(),
            input_type: "Document".into(),
            output_type: "ExtractedText".into(),
            required_permissions: vec!["read_doc".into()],
            max_tokens: 0,
            max_wall_ms: 100,
            depends_on: vec![],
        },
        ComposableSkillSpec {
            skill_id: "grounded_summarize".into(),
            version: 1,
            digest_sha256: "d2".into(),
            input_type: "ExtractedText".into(),
            output_type: "Summary".into(),
            required_permissions: vec!["write_summary".into()],
            max_tokens: 150,
            max_wall_ms: 500,
            depends_on: vec!["doc_ingest".into()],
        },
        ComposableSkillSpec {
            skill_id: "schedule_reminder".into(),
            version: 1,
            digest_sha256: "d3".into(),
            input_type: "Summary".into(),
            output_type: "Reminder".into(),
            required_permissions: vec!["create_reminder".into()],
            max_tokens: 0,
            max_wall_ms: 100,
            depends_on: vec!["grounded_summarize".into()],
        },
    ];

    let wf = validate_and_compose_skills(&skills, &perms, 300, 1_000).unwrap();

    // CI-T10: Actually execute all 3 skills end-to-end with real data flow and digest provenance.
    let trace = execute_composed_workflow(
        &wf,
        &skills,
        "Invoice #42 due Friday: $120",
        &perms,
        false,
        |spec, input| match spec.skill_id.as_str() {
            "doc_ingest" => Ok((format!("EXTRACTED[{input}]"), 0, 2)),
            "grounded_summarize" => Ok((format!("SUMMARY({input})"), 45, 35)),
            "schedule_reminder" => Ok((format!("REMINDER_CREATED<{input}>"), 0, 3)),
            other => Err(format!("unexpected skill {other}")),
        },
    );
    assert!(trace.completed);
    assert_eq!(trace.steps_executed.len(), 3);
    assert_eq!(trace.total_tokens_used, 45);
    assert_eq!(
        trace.final_output.as_deref(),
        Some("REMINDER_CREATED<SUMMARY(EXTRACTED[Invoice #42 due Friday: $120])>")
    );

    // CI-T24: Global pause halts composed execution with 0 steps run.
    let paused = execute_composed_workflow(&wf, &skills, "x", &perms, true, |_, _| {
        panic!("must not execute under global pause")
    });
    assert!(!paused.completed);
    assert_eq!(paused.steps_executed.len(), 0);

    // CI-T12: Revoked mid-flight permission halts before executing the unpermitted skill.
    let reduced_perms: BTreeSet<String> = ["read_doc", "write_summary"]
        .into_iter()
        .map(String::from)
        .collect();
    let revoked = execute_composed_workflow(
        &wf,
        &skills,
        "Invoice #42",
        &reduced_perms,
        false,
        |spec, input| Ok((format!("{}:{}", spec.skill_id, input), 0, 1)),
    );
    assert!(!revoked.completed);
    assert_eq!(revoked.steps_executed.len(), 2);
    assert!(revoked
        .halt_reason
        .unwrap()
        .contains("step_permission_revoked"));

    // Persist the verified composed workflow outcome into the SQLite World Model.
    let dir = tempdir().unwrap();
    let mut store = DurableStore::open(&dir.path().join("wm8_exec.db")).unwrap();
    let obs = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "personal".into(),
                entity_kind: "workflow".into(),
                entity_id: "doc_to_reminder".into(),
                attribute: "last_composition_digest".into(),
                value_json: format!("\"{}\"", trace.composition_digest_sha256),
                evidence_state: "observed_fact".into(),
                source_ref: format!("composed_exec:{}", trace.steps_executed[2].output_sha256),
                event_time_ms: 1_000,
                observed_at_ms: 1_005,
                valid_from_ms: 1_000,
                valid_until_ms: None,
                owner_confirmed: false,
            },
            1_005,
        )
        .unwrap();
    assert_eq!(obs.evidence_state, "observed_fact");
}
