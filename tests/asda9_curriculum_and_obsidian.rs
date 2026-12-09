//! ASDA9 Acceptance Suite: Bounded Self-Education Curriculum (§20) &
//! Expanded Obsidian Knowledge Export (`02-Goals`, `08-Skills`, `12-Evolution`, `14-Models`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use cognitive_cognition::curriculum::{
    compute_curriculum_priority_score, plan_self_education_curriculum, CurriculumBudget,
    CurriculumCandidate,
};
use cognitive_contracts::SubmitGoalRequest;
use cognitive_memory::evolution_e3::CandidateInput;
use cognitive_memory::DurableStore;
use cognitive_tools::obsidian_bridge::DEFAULT_VAULT_DIRS;
use tempfile::tempdir;

fn make_candidate(
    gap_id: &str,
    capability_name: &str,
    linked_goal_id: Option<&str>,
    demand: u32,
    failures: u32,
    token_savings: u64,
    cost_ms: u64,
    risk_score: u8,
    eval_feasible: bool,
    owner_authorized_scope: bool,
) -> CurriculumCandidate {
    CurriculumCandidate {
        gap_id: gap_id.into(),
        capability_name: capability_name.into(),
        linked_goal_id: linked_goal_id.map(ToOwned::to_owned),
        scope: "personal".into(),
        task_demand_count: demand,
        verified_failure_count: failures,
        expected_token_savings: token_savings,
        estimated_acquisition_cost_ms: cost_ms,
        risk_score,
        eval_feasible,
        owner_authorized_scope,
    }
}

#[test]
fn asda9_curriculum_prioritizes_authorized_gaps_and_rejects_ineligible() {
    let budget = CurriculumBudget {
        max_items: 2,
        max_total_cost_ms: 40_000,
        max_risk_score: 40,
        require_linked_goal: true,
    };
    budget.validate().expect("valid budget");

    let candidates = vec![
        // High-demand, high-failure, high-savings, low-risk authorized gap (should rank #1).
        make_candidate(
            "gap-high-value",
            "structured_table_extraction",
            Some("goal-001"),
            20,
            8,
            15_000,
            15_000,
            10,
            true,
            true,
        ),
        // Medium-value authorized gap that fits within remaining cost budget (should rank #2).
        make_candidate(
            "gap-medium-value",
            "rfc4180_csv_repair",
            Some("goal-002"),
            10,
            3,
            5_000,
            20_000,
            15,
            true,
            true,
        ),
        // Lower-value authorized gap (should be deferred by max_items / budget_exhausted).
        make_candidate(
            "gap-low-value",
            "markdown_toc_polish",
            Some("goal-003"),
            2,
            1,
            1_000,
            5_000,
            5,
            true,
            true,
        ),
        // Unauthorized scope -> rejected.
        make_candidate(
            "gap-unauth",
            "unauth_scraper",
            Some("goal-004"),
            50,
            20,
            50_000,
            5_000,
            5,
            true,
            false,
        ),
        // Unlinked autonomous mission -> rejected when require_linked_goal=true.
        make_candidate(
            "gap-unlinked",
            "self_directed_web_crawl",
            None,
            50,
            20,
            50_000,
            5_000,
            5,
            true,
            true,
        ),
        // Evaluation infeasible -> rejected.
        make_candidate(
            "gap-no-eval",
            "unverifiable_creative_skill",
            Some("goal-005"),
            30,
            10,
            20_000,
            5_000,
            5,
            false,
            true,
        ),
        // Risk exceeds budget ceiling -> rejected.
        make_candidate(
            "gap-high-risk",
            "privileged_shell_refactor",
            Some("goal-006"),
            40,
            15,
            30_000,
            5_000,
            75,
            true,
            true,
        ),
    ];

    for c in &candidates {
        c.validate().expect("valid candidate");
    }

    let plan = plan_self_education_curriculum(&candidates, &budget, false);

    assert_eq!(plan.selected.len(), 2, "expected 2 selected items: {plan:?}");
    assert_eq!(plan.selected[0].gap_id, "gap-high-value");
    assert_eq!(plan.selected[1].gap_id, "gap-medium-value");
    assert!(plan.selected[0].priority_score > plan.selected[1].priority_score);
    assert_eq!(plan.total_budgeted_cost_ms, 35_000);
    assert!(plan.selected.iter().all(|d| d.selected));

    let reason_of = |id: &str| -> String {
        plan.deferred_or_rejected
            .iter()
            .find(|d| d.gap_id == id)
            .unwrap_or_else(|| panic!("missing decision for {id}"))
            .reason
            .clone()
    };

    assert_eq!(reason_of("gap-unauth"), "unauthorized_scope");
    assert_eq!(reason_of("gap-unlinked"), "missing_linked_goal");
    assert_eq!(reason_of("gap-no-eval"), "eval_infeasible");
    assert_eq!(reason_of("gap-high-risk"), "risk_exceeds_budget");
    assert_eq!(reason_of("gap-low-value"), "budget_exhausted");
}

#[test]
fn asda9_curriculum_enforces_cost_budget_and_global_pause() {
    let candidates = vec![
        make_candidate(
            "gap-expensive-top",
            "heavy_parser_skill",
            Some("goal-10"),
            30,
            10,
            25_000,
            25_000,
            10,
            true,
            true,
        ),
        make_candidate(
            "gap-too-costly-second",
            "second_heavy_skill",
            Some("goal-11"),
            20,
            6,
            10_000,
            20_000,
            10,
            true,
            true,
        ),
        make_candidate(
            "gap-cheap-third",
            "lightweight_formatter",
            Some("goal-12"),
            5,
            2,
            2_000,
            4_000,
            5,
            true,
            true,
        ),
    ];

    // Confirm priority score penalizes cost/risk monotonically.
    assert!(
        compute_curriculum_priority_score(&candidates[0])
            > compute_curriculum_priority_score(&candidates[1])
    );

    // Budget allows up to 5 items, but only 30_000 ms total cost:
    // selects gap-expensive-top (25_000), skips gap-too-costly-second (25k+20k > 30k),
    // and fits gap-cheap-third (25k+4k = 29k <= 30k).
    let cost_budget = CurriculumBudget {
        max_items: 5,
        max_total_cost_ms: 30_000,
        max_risk_score: 50,
        require_linked_goal: true,
    };
    let cost_plan = plan_self_education_curriculum(&candidates, &cost_budget, false);
    assert_eq!(cost_plan.selected.len(), 2);
    assert_eq!(cost_plan.selected[0].gap_id, "gap-expensive-top");
    assert_eq!(cost_plan.selected[1].gap_id, "gap-cheap-third");
    assert_eq!(cost_plan.total_budgeted_cost_ms, 29_000);
    assert_eq!(cost_plan.deferred_or_rejected.len(), 1);
    assert_eq!(cost_plan.deferred_or_rejected[0].gap_id, "gap-too-costly-second");
    assert_eq!(cost_plan.deferred_or_rejected[0].reason, "budget_exhausted");

    // Global pause active: 0 items selected, every candidate marked "global_pause_active".
    let paused_plan = plan_self_education_curriculum(&candidates, &cost_budget, true);
    assert!(paused_plan.selected.is_empty());
    assert_eq!(paused_plan.total_budgeted_cost_ms, 0);
    assert_eq!(paused_plan.deferred_or_rejected.len(), candidates.len());
    assert!(paused_plan
        .deferred_or_rejected
        .iter()
        .all(|d| !d.selected && d.reason == "global_pause_active"));
}

fn build_and_locate_cogctl() -> PathBuf {
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--offline",
            "--quiet",
            "-p",
            "cognitive-cli",
            "--bin",
            "cogctl",
        ])
        .status()
        .expect("invoke cargo build for cogctl");
    assert!(
        status.success(),
        "cargo build --offline -p cognitive-cli --bin cogctl failed"
    );

    let exe = std::env::current_exe().expect("current_exe");
    let target_debug_dir = exe
        .parent()
        .and_then(|p| p.parent())
        .expect("target/debug directory");
    let bin_name = format!("cogctl{}", std::env::consts::EXE_SUFFIX);
    let cogctl_path = target_debug_dir.join(bin_name);
    assert!(
        cogctl_path.exists(),
        "expected compiled cogctl binary at {}",
        cogctl_path.display()
    );
    cogctl_path
}

#[test]
fn asda9_cogctl_obsidian_export_populates_skills_models_and_preserves_owner_edits() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("asda9.db");
    let vault_dir = dir.path().join("obsidian-vault");

    // Seed SQLite with a goal and an evolution skill candidate.
    let (goal_id, candidate_id) = {
        let mut store = DurableStore::open(&db_path).expect("open sqlite store");
        let goal = store
            .submit_goal(
                &SubmitGoalRequest {
                    request_id: "req-asda9-goal-1".into(),
                    owner: "owner".into(),
                    scope: "personal".into(),
                    goal_kind: "note_classification".into(),
                    input_ref: "notes/asda9.md".into(),
                    input_bytes: b"Bounded curriculum review note.".to_vec(),
                    priority: 5,
                },
                1_700_000_000_000,
            )
            .expect("submit goal");

        let cand = store
            .register_evolution_candidate(
                &CandidateInput {
                    parent_digest: "baseline-digest-v0".into(),
                    kind: "skill".into(),
                    scope: "personal".into(),
                    name: "structured_note_triage".into(),
                    version: 1,
                    content_json: serde_json::json!({
                        "steps": ["classify_note", "format_markdown"],
                        "max_loop_iterations": 2
                    })
                    .to_string(),
                    allowed_tools: vec!["classify_note".into(), "format_markdown".into()],
                },
                1_700_000_001_000,
            )
            .expect("register evolution candidate");

        (goal.goal_id, cand.candidate_id)
    };

    let cogctl = build_and_locate_cogctl();

    // 1. Run `cogctl obsidian export`.
    let out1 = Command::new(&cogctl)
        .args([
            "obsidian",
            "export",
            "--db",
            db_path.to_str().unwrap(),
            "--vault",
            vault_dir.to_str().unwrap(),
            "--scope",
            "personal",
        ])
        .output()
        .expect("run cogctl obsidian export #1");
    assert!(
        out1.status.success(),
        "cogctl obsidian export #1 failed: stderr={}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let json1: serde_json::Value =
        serde_json::from_slice(&out1.stdout).expect("parse export #1 JSON");
    assert_eq!(json1["sqlite_authoritative"], serde_json::json!(true));
    assert!(
        json1["exported_count"].as_u64().unwrap_or(0) >= 3,
        "expected >= 3 exported notes (goal + skill + model-capability-profiles), got: {json1}"
    );

    for folder in DEFAULT_VAULT_DIRS {
        assert!(
            vault_dir.join(folder).is_dir(),
            "missing expected vault folder {folder}"
        );
    }

    let goal_md_path = vault_dir.join("02-Goals").join(format!("{goal_id}.md"));
    let skill_md_path = vault_dir.join("08-Skills").join(format!("{candidate_id}.md"));
    let models_md_path = vault_dir
        .join("14-Models")
        .join("model-capability-profiles.md");

    assert!(goal_md_path.exists(), "missing 02-Goals export");
    assert!(skill_md_path.exists(), "missing 08-Skills export");
    assert!(models_md_path.exists(), "missing 14-Models export");

    let skill_md = fs::read_to_string(&skill_md_path).expect("read skill markdown");
    assert!(skill_md.contains(&format!("record_id: \"{candidate_id}\"")));
    assert!(skill_md.contains("structured_note_triage"));
    assert!(skill_md.contains("origin: \"sqlite.evolution_candidates\""));

    let models_md = fs::read_to_string(&models_md_path).expect("read models markdown");
    assert!(models_md.contains("record_id: \"model-capability-profiles\""));
    assert!(models_md.contains("NaiveBayes"));
    assert!(models_md.contains("4B"));
    assert!(models_md.contains("9B"));
    assert!(models_md.contains("SQLite remains 100% authoritative"));

    // 2. Owner edits the exported skill file locally (body diverges from frontmatter digest).
    let owner_marker = "\n<!-- Owner manual annotation: keep this note! -->\n";
    let mut edited_skill = skill_md.clone();
    edited_skill.push_str(owner_marker);
    fs::write(&skill_md_path, &edited_skill).expect("write owner-edited skill note");

    // 3. Re-run `cogctl obsidian export` and verify conflict is skipped, NOT overwritten!
    let out2 = Command::new(&cogctl)
        .args([
            "obsidian",
            "export",
            "--db",
            db_path.to_str().unwrap(),
            "--vault",
            vault_dir.to_str().unwrap(),
            "--scope",
            "personal",
        ])
        .output()
        .expect("run cogctl obsidian export #2");
    assert!(
        out2.status.success(),
        "cogctl obsidian export #2 failed: stderr={}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let json2: serde_json::Value =
        serde_json::from_slice(&out2.stdout).expect("parse export #2 JSON");

    let skipped = json2["conflict_skipped_ids"]
        .as_array()
        .expect("conflict_skipped_ids array");
    assert!(
        skipped.iter().any(|v| v.as_str() == Some(candidate_id.as_str())),
        "expected owner-edited candidate {candidate_id} in conflict_skipped_ids, got: {json2}"
    );
    assert!(
        json2["unchanged_count"].as_u64().unwrap_or(0) >= 1,
        "expected unmodified notes to be counted as unchanged, got: {json2}"
    );

    let skill_md_after = fs::read_to_string(&skill_md_path).expect("re-read skill markdown");
    assert!(
        skill_md_after.contains(owner_marker),
        "owner edit must be preserved and never overwritten"
    );
}
